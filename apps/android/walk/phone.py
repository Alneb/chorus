"""One Android device over adb: read what is on the screen, press it, photograph it."""

from __future__ import annotations

import re
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path
from xml.etree import ElementTree

APP = "org.chorus.android.debug"


class Missing(AssertionError):
    """Something should be on the screen and isn't, or the other way round."""


@dataclass(frozen=True)
class Node:
    says: str
    x: int
    y: int


class Phone:
    def __init__(self, shots: Path) -> None:
        self.shots = shots
        shots.mkdir(parents=True, exist_ok=True)

    def adb(self, *args: str, wait: float = 60) -> str:
        done = subprocess.run(["adb", *args], capture_output=True, timeout=wait, check=False)
        return done.stdout.decode(errors="replace")

    def shell(self, command: str, wait: float = 60) -> str:
        return self.adb("shell", command, wait=wait)

    def nodes(self) -> list[Node]:
        """Everything on the screen that says something, from the top."""
        for _ in range(4):
            xml = self.adb("exec-out", "uiautomator dump /dev/tty")
            if (end := xml.rfind("</hierarchy>")) > 0:
                root = ElementTree.fromstring(xml[xml.find("<") : end + len("</hierarchy>")])
                return [n for e in root.iter("node") if (n := _node(e))]
            time.sleep(1)
        return []

    def find(self, label: str, last: bool = False) -> Node | None:
        """The one that says exactly this, else one that has it."""
        nodes = self.nodes()
        hits = [n for n in nodes if n.says == label] or [n for n in nodes if label in n.says]
        return (hits[-1] if last else hits[0]) if hits else None

    def see(self, label: str, wait: float = 12, last: bool = False) -> Node:
        until = time.monotonic() + wait
        while True:
            if found := self.find(label, last):
                return found
            if time.monotonic() > until:
                raise Missing(f"“{label}” isn't on the screen")

    def button(self, says: str, wait: float = 12) -> None:
        """Wait until something says exactly this."""
        until = time.monotonic() + wait
        while not any(n.says == says for n in self.nodes()):
            if time.monotonic() > until:
                raise Missing(f"no “{says}” button")

    def gone(self, label: str, wait: float = 12) -> None:
        until = time.monotonic() + wait
        while self.find(label):
            if time.monotonic() > until:
                raise Missing(f"“{label}” is still on the screen")

    def tap(self, label: str, wait: float = 12, last: bool = False) -> None:
        node = self.see(label, wait, last)
        self.shell(f"input tap {node.x} {node.y}")
        time.sleep(0.7)

    def reach(self, label: str, swipes: int = 8) -> Node:
        """Scroll down until it shows."""
        for _ in range(swipes):
            # Not under the player or the tabs.
            if (n := self.find(label)) and n.y < 1950:
                return n
            self.shell("input swipe 540 1700 540 900 400")
            time.sleep(0.5)
        return self.see(label, 1)

    def scroll_tap(self, label: str) -> None:
        node = self.reach(label)
        self.shell(f"input tap {node.x} {node.y}")
        time.sleep(0.7)

    def type(self, label: str, text: str, last: bool = False) -> None:
        self.tap(label, last=last)
        self.shell(f"input text '{text}'")
        time.sleep(0.5)

    def back(self) -> None:
        self.shell("input keyevent 4")
        time.sleep(0.7)

    def swipe(self, x0: int, y0: int, x1: int, y1: int, ms: int = 600) -> None:
        self.shell(f"input swipe {x0} {y0} {x1} {y1} {ms}")
        time.sleep(0.5)

    def settled(self, wait: float = 12) -> list[Node]:
        """What is on the screen once nothing on it moves."""
        until = time.monotonic() + wait
        seen = self.nodes()
        while (now := self.nodes()) != seen or not now:
            if time.monotonic() > until:
                raise Missing("the screen doesn't come to rest")
            seen = now
        return seen

    def shot(self, name: str) -> None:
        with (self.shots / f"{name}.png").open("wb") as out:
            subprocess.run(["adb", "exec-out", "screencap -p"], stdout=out, timeout=60, check=False)

    def write(self, name: str) -> None:
        """What the screen says, beside its picture."""
        text = "\n".join(f"{n.x:5} {n.y:5}  {n.says}" for n in self.nodes())
        (self.shots / f"{name}.txt").write_text(text + "\n")

    def start(self) -> None:
        self.shell(f"am start -n {APP}/org.chorus.android.MainActivity")

    def stop(self) -> None:
        self.shell(f"am force-stop {APP}")

    def playing_at(self) -> int | None:
        """Where the song is, in milliseconds, as Android's media controls are told; None when nothing plays."""
        m = re.search(r"state=PlaybackState \{state=(?:PLAYING\()?3\)?, position=(\d+)", self._session())
        return int(m.group(1)) if m else None

    def paused_at(self) -> int | None:
        """The same of a song that is paused, where the number is exact; None when it isn't."""
        m = re.search(r"state=PlaybackState \{state=(?:PAUSED\()?2\)?, position=(\d+)", self._session())
        return int(m.group(1)) if m else None

    def song(self) -> str:
        """What the media controls name: "title, artist, album"."""
        m = re.search(r"metadata: ?size=\d+, description=([^\n]*)", self._session())
        return m.group(1).strip() if m else ""

    def _session(self) -> str:
        told = self.shell("dumpsys media_session")
        return told[max(told.find(APP), 0) :]

    def crash(self) -> str:
        """What the app died of since the last look."""
        said = self.adb("logcat", "-d", "-b", "crash")
        self.adb("logcat", "-b", "crash", "-c")
        return said if APP in said else ""


def _node(e: ElementTree.Element) -> Node | None:
    says = e.get("text") or e.get("content-desc") or ""
    box = re.fullmatch(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]", e.get("bounds", ""))
    if not says or not box:
        return None
    x0, y0, x1, y1 = map(int, box.groups())
    return Node(says, (x0 + x1) // 2, (y0 + y1) // 2)
