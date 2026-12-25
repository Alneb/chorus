"""One Android device over adb: read what is on the screen, press it, photograph it."""

from __future__ import annotations

import atexit
import re
import socket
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
        self._read = 0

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

    def flick(self, x: int, y0: int, y1: int, ms: int) -> None:
        """A quick finger, by the emulator itself. `input swipe` waits for the app between two touches: over 40 ms
        apart they are a finger that rests, which no screen says of one that moves."""
        port = int(self.adb("get-serialno").strip().rsplit("-", 1)[-1])
        with socket.create_connection(("127.0.0.1", port), 10) as console:
            console.recv(4096)

            def say(what: str) -> None:
                console.sendall(f"{what}\n".encode())

            say(f"auth {(Path.home() / '.emulator_console_auth_token').read_text().strip()}")
            time.sleep(0.3)
            began = time.monotonic()
            steps = max(2, ms // 12)
            say(f"event mouse {x} {y0} 0 1")
            for i in range(1, steps + 1):
                time.sleep(max(0.0, began + ms * i / steps / 1000 - time.monotonic()))
                say(f"event mouse {x} {y0 + (y1 - y0) * i // steps} 0 1")
            say(f"event mouse {x} {y1} 0 0")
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

    def log(self) -> None:
        """What the app says of itself from now on, beside the pictures: with how long each start took, by Android's
        count until its first picture and by the app's until the library was there."""
        self.adb("logcat", "-c")
        with (self.shots / "app.log").open("wb") as out:
            said = ["adb", "logcat", "-v", "time", "-s", "chorus:I", "ActivityTaskManager:I", "Choreographer:I"]
            reader = subprocess.Popen(said, stdout=out, stderr=subprocess.DEVNULL)
        # Left behind, it would keep the job on GitHub from ending.
        atexit.register(reader.kill)

    def crash(self) -> str:
        """What the app died of since the last look."""
        said = self.adb("logcat", "-d", "-b", "crash")
        self.adb("logcat", "-b", "crash", "-c")
        return said if APP in said else ""

    def unknown(self) -> str:
        """What the app asked for since the last look that the server has never heard of. A page leaves such an answer
        out without a word, so a wrong id shows nowhere else."""
        said = (self.shots / "app.log").read_text(errors="replace").splitlines()
        new, self._read = said[self._read :], len(said)
        return " | ".join(line.partition("not told: ")[2] for line in new if "not told: " in line and "not found" in line)


def _node(e: ElementTree.Element) -> Node | None:
    says = e.get("text") or e.get("content-desc") or ""
    box = re.fullmatch(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]", e.get("bounds", ""))
    if not says or not box:
        return None
    x0, y0, x1, y1 = map(int, box.groups())
    return Node(says, (x0 + x1) // 2, (y0 + y1) // 2)
