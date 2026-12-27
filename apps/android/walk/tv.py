#!/usr/bin/env python3
"""tv.py: use the Kotlin app from a sofa: on a screen as large as a television's, with a remote's buttons only.

    tv.py SERVER_URL SHOTS_DIR

A name is reached by steering towards it, as a person does by looking. What can't be reached, or a frame that is nowhere,
fails the step; the next one goes on. Every page's picture is kept in SHOTS_DIR.
"""

from __future__ import annotations

import re
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from xml.etree import ElementTree

from phone import Missing, Phone
from walk import look, playing, told_what_chorus_is

UP, DOWN, LEFT, RIGHT, OK, BACK, PAUSE, NEXT, PREVIOUS = 19, 20, 21, 22, 23, 4, 85, 87, 88


@dataclass(frozen=True)
class Box:
    x0: int
    y0: int
    x1: int
    y1: int

    def holds(self, o: Box) -> bool:
        return self.x0 <= (o.x0 + o.x1) // 2 <= self.x1 and self.y0 <= (o.y0 + o.y1) // 2 <= self.y1


class Remote:
    def __init__(self, phone: Phone) -> None:
        self.phone = phone

    def press(self, *keys: int, rest: float = 0.35) -> None:
        for key in keys:
            self.phone.shell(f"input keyevent {key}")
            time.sleep(rest)

    def hold(self, key: int) -> None:
        self.phone.shell(f"input keyevent --longpress {key}")
        time.sleep(1)

    def screen(self) -> tuple[Box | None, list[tuple[str, Box]]]:
        """Where the frame is, and everything that says something."""
        for _ in range(5):
            xml = self.phone.adb("exec-out", "uiautomator dump /dev/tty")
            if (end := xml.rfind("</hierarchy>")) > 0:
                break
            time.sleep(0.5)
        else:
            raise Missing("the screen can't be read")
        framed, says = [], []
        for e in ElementTree.fromstring(xml[xml.find("<") : end + len("</hierarchy>")]).iter("node"):
            m = re.fullmatch(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]", e.get("bounds", ""))
            if not m:
                continue
            box = Box(*map(int, m.groups()))
            if e.get("focused") == "true":
                framed.append(box)
            if text := e.get("text") or e.get("content-desc"):
                says.append((text, box))
        smallest = min(framed, key=lambda b: (b.x1 - b.x0) * (b.y1 - b.y0), default=None)
        # The whole window has the focus when nothing in it does.
        return (smallest if smallest and (smallest.x1 - smallest.x0) < 1800 else None), says

    def on(self) -> str:
        """What the frame is around, in its words."""
        frame, says = self.screen()
        return " | ".join(t for t, b in says if frame and frame.holds(b))

    def framed(self, wait: float = 6) -> str:
        until = time.monotonic() + wait
        while time.monotonic() < until:
            if said := self.on():
                return said
            time.sleep(0.4)
        raise Missing("the frame is nowhere")

    def to(self, label: str, presses: int = 30) -> None:
        """Steer to it."""
        been: list[tuple[Box, int]] = []
        for _ in range(presses):
            frame, says = self.screen()
            hits = [b for t, b in says if t == label] or [b for t, b in says if label in t]
            if frame is None:
                self.press(DOWN)
                continue
            if any(frame.holds(b) for b in hits):
                return
            if not hits:
                # Further down the page.
                self.press(DOWN)
                continue
            fx, fy = (frame.x0 + frame.x1) // 2, (frame.y0 + frame.y1) // 2
            b = min(hits, key=lambda h: abs((h.x0 + h.x1) // 2 - fx) + abs((h.y0 + h.y1) // 2 - fy))
            dx, dy = (b.x0 + b.x1) // 2 - fx, (b.y0 + b.y1) // 2 - fy
            along, across = (RIGHT if dx > 0 else LEFT), (DOWN if dy > 0 else UP)
            ways = [across, along] if not frame.y0 <= (b.y0 + b.y1) // 2 <= frame.y1 else [along, across]
            way = next((w for w in ways if (frame, w) not in been), ways[0])
            been.append((frame, way))
            self.press(way)
        raise Missing(f"“{label}” can't be reached; the frame is around “{self.on()}”")

    def open(self, label: str) -> None:
        self.to(label)
        self.press(OK, rest=1.2)

    def side(self, part: str) -> None:
        """A part at the left, from anywhere."""
        for _ in range(12):
            frame, _ = self.screen()
            if frame and frame.x1 < 320:
                break
            self.press(LEFT)
        self.open(part)


def sign_in(r: Remote, url: str) -> None:
    """The server and the password are typed by taps here, as walk.py proves them; the rest is the remote's."""
    p = r.phone
    p.start()
    p.type("Server address", url)
    p.tap("Continue")
    until = time.monotonic() + 60
    while not p.find("Name and password") and time.monotonic() < until:
        if p.find("Nothing answers"):
            p.tap("Continue")
        time.sleep(1)
    p.tap("Name and password", 40)
    p.type("User name", "owner")
    p.type("Password", "demo-password", last=True)
    look(p, "tv-sign-in")
    # After a finger, Android frames nothing until a button is pressed; a television has no fingers.
    r.press(DOWN)
    r.open("Sign in")
    p.see("Welcome to chorus", 40)
    p.see("Start listening")
    if "Start listening" not in (said := r.framed()):
        raise Missing(f"the welcome begins at “{said}”")
    look(p, "tv-welcome")
    r.press(OK, rest=1.5)
    p.gone("Welcome to chorus")
    p.see("Newly added", 40)


def by_taps(p: Phone) -> bool:
    """Get in all the same, so that the other pages are still seen."""
    try:
        if p.find("Password"):
            p.tap("Sign in", last=True)
            time.sleep(4)
        try:
            told_what_chorus_is(p, "owner", "Newly added")
        except Missing:
            Remote(p).press(BACK, rest=2)
        p.see("Newly added", 20)
    except (Missing, TimeoutError, subprocess.SubprocessError):
        return False
    return True


def start_page(r: Remote) -> None:
    r.framed()
    look(r.phone, "tv-home")
    r.press(RIGHT)
    r.framed()
    r.press(DOWN, DOWN, DOWN)
    r.framed()
    look(r.phone, "tv-home-further")


def long_road(r: Remote) -> None:
    """The album's page, from wherever one is."""
    if not r.phone.find("More about Long Road"):
        r.side("Library")
        r.open("Albums")
        r.open("Long Road")
        r.phone.see("More about Long Road")
        r.framed()


def sounding(r: Remote) -> None:
    if r.phone.playing_at() is None:
        long_road(r)
        r.open("Harbour")
        playing(r.phone)


def albums(r: Remote) -> None:
    r.side("Library")
    look(r.phone, "tv-library")
    r.open("Albums")
    look(r.phone, "tv-albums")
    r.open("Long Road")
    r.phone.see("More about Long Road")
    if "Play" not in (said := r.framed()):
        raise Missing(f"an album begins at “{said}”, not at Play")
    look(r.phone, "tv-album")
    r.press(BACK, rest=1.5)
    if "Long Road" not in (said := r.framed()):
        raise Missing(f"Back leads to “{said}”, not to the album one was on")
    look(r.phone, "tv-albums-after-back")


def plays(r: Remote) -> None:
    long_road(r)
    r.open("Harbour")
    playing(r.phone)
    look(r.phone, "tv-playing-small")
    r.press(NEXT, rest=2)
    r.phone.see("Signal")


def menu(r: Remote) -> None:
    long_road(r)
    r.to("Lantern")
    r.hold(OK)
    r.phone.see("Play next")
    r.press(DOWN)
    r.framed()
    look(r.phone, "tv-menu")
    r.press(BACK, rest=1)
    if (said := r.framed()).startswith("More about") or "Lantern" not in said:
        raise Missing(f"after its menu the frame is around “{said}”, not the song")


def player(r: Remote) -> None:
    sounding(r)
    for _ in range(25):
        frame, _ = r.screen()
        # The small player as a whole, not one of its buttons.
        if frame and frame.x1 - frame.x0 > 1000 and "Choose a device" in r.on():
            break
        r.press(DOWN)
    look(r.phone, "tv-small-player")
    r.press(OK, rest=1.5)
    r.phone.see("Close the player")
    if (said := r.framed()) not in ("Pause", "Play"):
        raise Missing(f"the player begins at “{said}”, not at Pause")
    look(r.phone, "tv-player")
    # The song begins again: there is room to go on in it.
    time.sleep(3)
    r.press(PREVIOUS, rest=2)
    playing(r.phone)
    r.press(PAUSE, rest=1.5)
    before = r.phone.paused_at()
    r.press(UP)
    look(r.phone, "tv-player-position")
    r.press(RIGHT, RIGHT, rest=1)
    after = r.phone.paused_at()
    if before is None or after is None or not 15_000 < after - before < 25_000:
        raise Missing(f"twice to the right goes twenty seconds on, not from {before} to {after}")
    r.open("Queue")
    r.framed()
    look(r.phone, "tv-queue")
    r.press(BACK, rest=1)
    r.phone.see("Close the player")
    r.framed()
    r.open("Lyrics")
    look(r.phone, "tv-lyrics")
    r.press(BACK, BACK, rest=1)
    r.phone.gone("Close the player")
    r.framed()


def search(r: Remote) -> None:
    r.side("Search")
    look(r.phone, "tv-search")
    r.press(RIGHT)
    r.framed()
    r.press(OK)
    r.phone.shell("input text 'rust'")
    time.sleep(2)
    look(r.phone, "tv-search-found")
    r.open("Tin Orchard")
    r.framed()
    look(r.phone, "tv-found")


def others(r: Remote) -> None:
    for part in ("History", "Settings"):
        r.side(part)
        look(r.phone, f"tv-{part.lower()}")
        r.press(RIGHT, DOWN, DOWN)
        r.framed()
        look(r.phone, f"tv-{part.lower()}-further")


def again(p: Phone) -> None:
    """The next step begins at the start page, not where this one broke off."""
    try:
        p.stop()
        p.start()
        p.see("Newly added", 40)
    except (Missing, OSError, subprocess.SubprocessError):
        pass


def main() -> int:
    url, shots = sys.argv[1], Path(sys.argv[2])
    p = Phone(shots)
    p.crash()
    p.log()
    failed = 0
    steps = [("sign in", lambda r: sign_in(r, url))]
    steps += [(f.__name__, f) for f in (start_page, albums, plays, menu, player, search, others)]
    for name, f in steps:
        why = ""
        try:
            f(Remote(p))
        except (Missing, TimeoutError, OSError, ValueError, subprocess.SubprocessError) as e:
            why = str(e) or type(e).__name__
            look(p, f"FAILED-{name}")
            try:
                r = Remote(p)
                first = r.on()
                r.press(DOWN)
                why += f" (the frame was around “{first}”, after a press down around “{r.on()}”)"
                look(p, f"FAILED-{name}-then-down")
            except (Missing, OSError, subprocess.SubprocessError):
                pass
        if crash := p.crash():
            (shots / f"CRASH-{name}.txt").write_text(crash)
            why = f"{why}; the app crashed: " + " | ".join(crash.strip().splitlines()[2:6])
        print(f"{'FAILED' if why else 'ok':6} {name}{': ' + why if why else ''}", flush=True)
        if why:
            print(f"::error title=TV walk::{name}: {why[:300]}", flush=True)
            failed += 1
            if name == "sign in" and not by_taps(p):
                break
            again(p)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
