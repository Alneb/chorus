#!/usr/bin/env python3
"""walk.py: use the Kotlin app as a person would, on an emulator, against a real chorusd (run.sh starts both).

    walk.py SERVER_URL SHOTS_DIR [STEP...]

Each step begins at Home and says what it does and what must then be there. A step that fails is photographed,
the app is started again and the next one goes on. Every screen's picture and words are kept in SHOTS_DIR.
Exit 1 when a step failed, the app crashed, or it asked the server for something that isn't there.
"""

from __future__ import annotations

import ast
import json
import os
import re
import subprocess
import sys
import time
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from datetime import UTC, date, datetime, timedelta
from functools import cache
from pathlib import Path
from urllib.parse import urlsplit

from found import ALBUM as FOUND_ALBUM
from found import found
from gate import Gate
from phone import APP, Missing, Phone
from server import Admin

Step = Callable[[Phone], None]
STEPS: list[tuple[str, Step]] = []


def step(f: Step) -> Step:
    STEPS.append((f.__name__, f))
    return f


def home(p: Phone) -> None:
    for _ in range(6):
        said = {n.says for n in p.nodes()}
        if "Shuffle everything" in said:
            return
        if "Home" in said:
            p.tap("Home", last=True)
        else:
            p.back()
    p.stop()
    p.start()
    p.see("Shuffle everything", 30)


def look(p: Phone, name: str) -> None:
    p.shot(name)
    p.write(name)


def library(p: Phone) -> None:
    """The library's first page: its tab opens the page left open there, and pressed again the first one."""
    p.tap("Library", last=True)
    if p.find("Your library") is None:
        p.tap("Library", last=True)
    # Its tabs may be scrolled to the last ones, and one drag doesn't always bring back the first.
    for _ in range(3):
        if p.find("Albums") is not None:
            break
        slide_tabs(p, 200, 1000)


def slide_tabs(p: Phone, start: int, end: int) -> None:
    """Drag the library's or the history's tabs sideways, wherever the row is: it moves down with the status bar."""
    shown = (p.find(t) for t in ("Statistics", "Albums", "Artists", "Playlists", "Songs", "Genres", "Composers", "Decades"))
    row = next((n.y for n in shown if n is not None), 283)
    p.shell(f"input swipe {start} {row} {end} {row} 300")
    time.sleep(0.5)


def library_tab(p: Phone, tab: str) -> None:
    """One of the library's lists, or a page of the history; the tabs that don't fit are past the right edge."""
    for _ in range(3):
        if p.find(tab) is not None:
            break
        slide_tabs(p, 900, 200)
    p.tap(tab)


def open_player(p: Phone, song: str) -> None:
    """By the small player over the tabs, the last to name the song."""
    p.tap(song, last=True)
    p.see("Close the player")


def album(p: Phone, title: str) -> None:
    library(p)
    p.tap("Albums")
    p.scroll_tap(title)
    p.see(f"More about {title}")


def playing(p: Phone) -> None:
    """Sound goes on: the place in the song moves."""
    for _ in range(15):
        first = p.playing_at()
        time.sleep(1)
        if first is not None and p.playing_at() is not None:
            return
    raise Missing("nothing plays")


def play_album(p: Phone, title: str, song: str) -> None:
    album(p, title)
    p.scroll_tap(song)
    playing(p)


def paused(p: Phone, wait: float = 12) -> int:
    """Where the song stands, once it does."""
    until = time.monotonic() + wait
    while (at := p.paused_at()) is None:
        if time.monotonic() > until:
            raise Missing("it isn't paused")
        time.sleep(0.5)
    return at


def rows(p: Phone) -> dict[str, int]:
    """How high each thing in the middle of the screen stands that is there once, when nothing moves any more."""
    seen = [n for n in p.settled() if 400 < n.y < 1850]
    return {n.says: n.y for n in seen if sum(m.says == n.says for m in seen) == 1}


def opens_and_comes_back(p: Phone, album: str, last: bool = False) -> None:
    """From a list scrolled a little to an album in it, and back: the list stands where it was."""
    top = rows(p)
    p.swipe(540, 1300, 540, 1000)
    left = rows(p)
    moved = lambda: any(left[k] != y for k, y in top.items() if k in left)
    if not moved():
        # It may stand at its end already.
        p.swipe(540, 1000, 540, 1300)
        left = rows(p)
    if not moved():
        raise Missing("the list doesn't scroll, so it can't show where it comes back to")
    p.tap(album, last=last)
    p.see("Love this album")
    p.back()
    p.gone("Love this album")
    until = time.monotonic() + 12
    while True:
        now = rows(p)
        both = [k for k in left if k in now]
        # Some of a page comes from the server: it may lack a row for a moment.
        if len(both) > 2 and len(both) * 2 > len(left) and all(abs(left[k] - now[k]) < 9 for k in both):
            return
        if time.monotonic() > until:
            raise Missing(f"the list stands elsewhere: it was {left}, it is {now}")


@contextmanager
def no_network(p: Phone) -> Iterator[None]:
    p.shell("svc wifi disable; svc data disable")
    try:
        yield
    finally:
        p.shell("svc wifi enable; svc data enable")


@contextmanager
def no_server() -> Iterator[None]:
    """Stopped as for an update, and started again (run.sh says how)."""
    server = os.environ["WALK_SERVER"].split()
    subprocess.run([server[0], "stop", "-t", "10", server[1]], check=True, capture_output=True, timeout=60)
    try:
        yield
    finally:
        subprocess.run([server[0], "start", server[1]], check=True, capture_output=True, timeout=60)


@step
def nothing_on_the_phone_yet(p: Phone) -> None:
    """The first of all: whatever plays leaves songs on the phone."""
    library(p)
    p.tap("Which music")
    p.tap("On this phone")
    p.see("Nothing is on this phone yet")
    look(p, "library-nothing-here")
    p.tap("Which music")
    p.tap("Everything")
    p.gone("Nothing is on this phone yet")
    p.tap("Downloads")
    p.see("Nothing you chose yet")
    look(p, "downloads-none")


@step
def plays_an_album(p: Phone) -> None:
    album(p, "First Light")
    look(p, "album")
    p.tap("Play")
    playing(p)
    look(p, "album-playing")


@step
def the_player(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    open_player(p, "Morning")
    p.see("Playing from First Light")
    look(p, "player")
    p.tap("Pause")
    p.button("Play")
    p.tap("Play")
    p.tap("Next")
    p.see("Harbour")
    p.tap("Love")
    p.see("No longer loved")
    p.tap("No longer loved")
    p.tap("This phone")
    p.see("Open chorus on another phone")
    look(p, "devices")
    p.see("This phone")
    p.back()


@step
def the_sleep_timer(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    open_player(p, "Morning")
    p.tap("Sleep timer")
    p.tap("In 30 minutes")
    p.see("Sleep timer: 30 min")
    look(p, "sleep-timer")
    p.tap("Sleep timer: 30 min")
    p.tap("When this song ends")
    # A minute of song.
    p.button("Play", 75)
    if p.playing_at() is not None:
        raise Missing("the timer didn't pause it")


@step
def the_queue(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    open_player(p, "Morning")
    p.tap("Queue")
    p.see("Next from")
    look(p, "queue")
    p.tap("Close the queue")


@step
def what_came_before_lies_over_the_queue(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    open_player(p, "Morning")
    p.tap("Next")
    p.see("Harbour")
    p.tap("Queue")
    # Only what this queue played.
    p.tap("Show 1 previous song")
    p.see("Hide previous songs")
    p.see("Morning")
    look(p, "queue-before")
    p.tap("Hide previous songs")
    p.gone("Hide previous songs")
    # Tapped, the queue goes back to it, and what followed it comes again.
    p.tap("Show 1 previous song")
    p.tap("Morning")
    p.gone("previous song")
    if (first := to_come(p)[0][0]) != "Harbour":
        raise Missing(f"Harbour next again: {first}")
    p.tap("Close the queue")


def to_come(p: Phone) -> list[tuple[str, int]]:
    """The songs under the queue's "Next from", or a radio's bar, each with how high it stands."""
    seen = p.settled()
    under = next((n.y for n in seen if n.says.startswith(("Next from", "Radio · "))), None)
    if under is None:
        raise Missing("no heading over what comes next")
    more = "More about "
    return sorted(((n.says.removeprefix(more), n.y) for n in seen if n.says.startswith(more) and n.y > under), key=lambda s: s[1])


@step
def a_song_is_dragged_in_the_queue(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    open_player(p, "Morning")
    p.tap("Queue")
    p.see("Next from")
    before = to_come(p)
    if len(before) < 2:
        raise Missing(f"two songs to come: {before}")
    (first, y0), (second, y1) = before[:2]
    # By the handle, at the row's right end.
    p.swipe(1006, y0, 1006, y1 + (y1 - y0) // 4, 900)
    # The core's word on it comes a moment after the finger is gone.
    time.sleep(2)
    after = [title for title, _ in to_come(p)]
    if after[:2] != [second, first]:
        raise Missing(f"“{first}” was dragged under “{second}”, and the queue is {after}")
    look(p, "queue-dragged")
    p.tap("Close the queue")


@step
def synced_words(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    open_player(p, "Morning")
    p.tap("Lyrics")
    p.see("Line number")
    look(p, "lyrics")
    # The timing of the lines is out of sight until it is asked for.
    p.tap("More about the lyrics")
    p.tap("Timing…")
    p.see("The lines come later")
    look(p, "lyrics-timing")
    p.tap("Close the timing")
    p.gone("The lines come later")
    p.tap("Close the lyrics")


@step
def words_in_another_script(p: Phone) -> None:
    play_album(p, "夜の電車", "星の道")
    open_player(p, "星の道")
    look(p, "player-japanese")
    p.tap("Lyrics")
    p.see("Plain words here")
    look(p, "lyrics-japanese")


@step
def a_swipe_over_the_words_keeps_the_place(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    open_player(p, "Morning")
    # Paused, the song stands still: any other place is a jump. In its middle, for with the words at their top a pull
    # down closes them.
    p.tap("Pause")
    paused(p)
    p.tap("Position")
    until = time.monotonic() + 12
    while (at := paused(p)) < 20_000:
        if time.monotonic() > until:
            raise Missing(f"a tap on the middle of the song went to {at} ms")
        time.sleep(0.5)
    p.tap("Lyrics")
    p.see("Line number")
    # The list moves, a short touch goes a finger's width, a quick one flings.
    for y0, y1, ms in ((1500, 1000, 500), (1000, 1200, 500), (1300, 1240, 150), (1500, 900, 120), (1150, 1000, 80)):
        p.swipe(540, y0, 540, y1, ms)
        p.settled()
        if abs((now := paused(p)) - at) > 300:
            raise Missing(f"a swipe from {y0} to {y1} moved the song from {at} to {now} ms")
    p.see("Close the lyrics")
    # And a tap does go to its line.
    # The words may have gone back to the line that is sung: the farthest from it, so that a jump is told from none.
    far = [(abs(1000 * int(n.says.split()[2]) - at), n) for n in p.settled() if 700 < n.y < 1500 and n.says.startswith("Line number")]
    away, line = max(far, key=lambda f: f[0], default=(0, None))
    if line is None or away < 2000:
        raise Missing("no line to tap")
    p.shell(f"input tap {line.x} {line.y}")
    want = 1000 * int(line.says.split()[2])
    until = time.monotonic() + 12
    while abs(paused(p) - want) > 1500:
        if time.monotonic() > until:
            raise Missing(f"a tap on “{line.says}” went to {paused(p)} ms")
        time.sleep(0.5)
    look(p, "lyrics-tapped")


@step
def a_short_pull_closes_words_and_queue(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    open_player(p, "Morning")
    for opens, there in (("Lyrics", "Line number"), ("Queue", "Next from")):
        p.tap(opens)
        p.see(there)
        close = f"Close the {opens.lower()}"
        # From the title, beside the button that closes it.
        p.see(close)
        time.sleep(1)
        # Once the page stands still, and never from the phone's top edge: that pulls Android's notices down.
        y = max(p.see(close).y, 200)
        p.flick(540, y, y + 350, 200)
        p.gone(close)
        p.see("Close the player")


@step
def marks_on_a_song(p: Phone) -> None:
    album(p, "Rust")
    p.reach("Disc 2")
    look(p, "discs")
    p.tap("More about Signal")
    look(p, "song-menu")
    p.tap("4 stars")
    p.tap("More about Lantern")
    p.scroll_tap("More…")
    look(p, "song-menu-more")
    p.gone("Hate this song")
    # Out of the part, then out of the menu.
    p.back()
    p.back()
    p.tap("More about Lantern")
    p.tap("1 star")
    # Hated by that, which its menu takes back.
    p.tap("More about Lantern")
    p.scroll_tap("More…")
    p.see("No longer hated")
    p.back()
    p.back()
    look(p, "album-marked")
    home(p)
    p.tap("Settings")
    p.scroll_tap("Loved and rated")
    p.see("Signal")
    p.see("Lantern")
    look(p, "marked")


@step
def several_songs(p: Phone) -> None:
    album(p, "First Light")
    p.tap("More about Harbour")
    further(p, "Pick several")
    p.see("1 song picked")
    # The bar for the picked songs takes the lower rows' place.
    p.scroll_tap("Lantern")
    p.see("2 songs picked")
    look(p, "picked")
    p.tap("More about what is picked")
    p.tap("Love every song")
    p.gone("2 songs picked")
    p.see("Loved 2 songs")
    p.see("Undo")
    p.gone("Loved 2 songs")
    p.see("Loved")
    p.tap("More about Harbour")
    further(p, "Pick several")
    p.back()
    p.gone("1 song picked")


def further(p: Phone, choice: str) -> None:
    """One of the less used choices of an open menu: behind "More…" where there are three of them."""
    for _ in range(4):
        if p.find(choice):
            break
        if p.find("More…"):
            p.tap("More…")
            break
        p.shell("input swipe 540 1700 540 900 400")
    p.scroll_tap(choice)


@step
def about_a_song(p: Phone) -> None:
    album(p, "First Light")
    p.tap("More about Morning")
    further(p, "About this song")
    p.see("Copies")
    p.see("Correct it")
    look(p, "about-song")
    # Who wrote it leads to what else they wrote.
    p.tap("Ada Moor")
    p.see("Shuffle")
    p.reach("Songs")
    look(p, "composer")


@step
def an_albums_menu(p: Phone) -> None:
    album(p, "First Light")
    p.tap("More about First Light")
    look(p, "album-menu")
    p.scroll_tap("More…")
    p.scroll_tap("Which files play")
    p.see("As for everything")
    look(p, "copy-rules")


@step
def an_album_is_corrected_and_put_back(p: Phone) -> None:
    """Who may correct the library changes a name for everybody, and undoes it."""
    album(p, "Long Road")
    p.tap("More about Long Road")
    p.scroll_tap("More…")
    p.scroll_tap("Correct it")
    p.see("The Quiet Mile", 30)
    p.see("Choose a cover")
    look(p, "correct-album")
    p.tap("Title")
    # The name there is stands selected: typing replaces it.
    p.shell("input text 'Longer%sRoad'")
    p.tap("Save")
    p.see("Changed: title")
    p.tap("Undo")
    p.gone("Longer Road", 30)
    p.see("Long Road")
    p.back()
    p.see("More about Long Road", 30)


@step
def a_cover_is_chosen_and_put_back(p: Phone) -> None:
    """A photo of the phone's own becomes an album's cover, through Android's picker, and goes again."""
    p.shell("mkdir -p /sdcard/Pictures; screencap -p /sdcard/Pictures/cover.png")
    p.shell("content call --uri content://media --method scan_volume --arg external_primary")
    album(p, "Bone Dry")
    p.tap("More about Bone Dry")
    p.scroll_tap("More…")
    p.scroll_tap("Correct it")
    p.see("Choose a cover", 30)
    p.gone("Take it back")
    p.tap("Choose a cover")
    # The picker's own words for a picture, whatever it is of.
    p.see("taken on", 30)
    look(p, "pick-cover")
    p.tap("taken on")
    p.see("The cover is changed", 30)
    p.see("chose this cover")
    look(p, "cover-chosen")
    # Undo is gone after a few seconds; this stays.
    p.tap("Take it back")
    p.see("The cover of before is shown", 30)
    p.gone("Take it back", 30)
    p.back()
    p.see("More about Bone Dry", 30)
    p.shell("rm /sdcard/Pictures/cover.png")


@step
def one_download_button(p: Phone) -> None:
    album(p, "Long Road")
    p.button("Download")
    buttons = [n.says for n in p.settled() if n.says.startswith(("Download", "Kept on this phone"))]
    if buttons != ["Download"]:
        raise Missing(f"not one download button but {buttons}")
    p.tap("Download")
    # It asks where to, and nothing is fetched before that is said.
    p.see("To this phone: 5 songs")
    p.see("All of it is on the server")
    look(p, "download-where")
    p.back()
    p.gone("To this phone: 5 songs")
    p.button("Download")


@step
def a_playlist(p: Phone) -> None:
    for song in ("Morning", "Signal"):
        album(p, "First Light")
        p.tap(f"More about {song}")
        p.scroll_tap("Add to a playlist")
        if song == "Morning":
            look(p, "add-to-playlist")
            p.tap("New playlist")
            p.type("Name", "Walked")
            # Each half said by itself: the name came into its field, and the question went.
            p.see("Walked")
            p.tap("Make it")
            p.gone("Make it")
            look(p, "playlist-made")
        else:
            p.tap("Walked")
        home(p)
    library(p)
    p.tap("Playlists")
    look(p, "playlists")
    p.tap("Walked")
    p.see("Signal")
    look(p, "playlist")
    p.tap("More about Walked")
    p.scroll_tap("Pin to the top")
    p.gone("Pin to the top")
    # An open menu says what was so when it was opened: before the server's answer, still the old.
    for _ in range(5):
        p.tap("More about Walked")
        p.see("Change the order")
        if p.find("Unpin"):
            break
        p.back()
        time.sleep(2)
    p.see("Unpin")
    look(p, "playlist-menu")
    p.scroll_tap("Change the order")
    p.see("Drag to move Morning")
    look(p, "playlist-order")


@step
def a_playlist_at_listenbrainz(p: Phone) -> None:
    library(p)
    p.tap("Playlists")
    p.tap("Walked")
    p.tap("More about Walked")
    p.scroll_tap("More…")
    p.tap("Keep on ListenBrainz")
    p.see("Put it there")
    look(p, "playlist-listenbrainz")
    home(p)
    library(p)
    p.tap("Playlists")
    p.tap("New")
    p.tap("Follow a ListenBrainz playlist")
    p.see("Address of a public playlist")
    look(p, "playlist-follow")


@step
def a_playlist_with_a_song_nobody_could_tell(p: Phone) -> None:
    library(p)
    p.tap("Playlists")
    p.tap("From elsewhere")
    p.see("Slow Tide")
    look(p, "playlist-gap")
    p.tap("More about Slow Tide")
    p.see("Find it and play")
    look(p, "playlist-gap-menu")


@step
def a_best_guess_is_said_to_be_right(p: Phone) -> None:
    library(p)
    p.tap("Playlists")
    p.tap("From elsewhere")
    p.see("Best guess")
    look(p, "playlist-guess")
    p.tap("More about From elsewhere")
    # Slow Tide isn't one: nobody looked for it yet.
    p.scroll_tap("Songs to check (1)")
    p.see("Best guesses (1)")
    look(p, "songs-to-check")
    p.tap("Lantern is the best guess")
    p.see("The playlist says Low Water by Glass Ferry")
    look(p, "playlist-guess-menu")
    p.tap("Another song…")
    p.see("Which song is it?")
    p.tap("Clear")
    p.type("Find a song", "Harbour")
    p.see("Marrow")
    look(p, "playlist-guess-other")
    p.back()
    if p.find("Which song is it?"):
        # The first one only closed the keyboard.
        p.back()
    p.gone("Which song is it?")
    p.tap("Lantern is the best guess")
    p.tap("Yes, it’s Lantern")
    p.gone("Best guesses")
    p.see("Nothing to check")


@step
def a_smart_playlist(p: Phone) -> None:
    library(p)
    p.tap("Playlists")
    p.tap("New")
    p.tap("New smart playlist, filled by rules")
    p.type("Name", "By year")
    p.tap("Make it")
    p.see("Love: loved")
    p.tap("Add a rule")
    p.scroll_tap("Year")
    p.type("From", "1900")
    look(p, "rule")
    p.tap("Done")
    p.see("Year: 1900 or more")
    p.tap("any of these")
    look(p, "rules")
    p.tap("Save")
    p.see("More about By year")
    p.reach("Morning")
    look(p, "smart-playlist")


@step
def what_can_be_brought_from_elsewhere(p: Phone) -> None:
    """The way to it and what it asks for; the files are chosen in Android's own window, and no service is asked here."""
    library(p)
    p.tap("Playlists")
    p.tap("New")
    p.scroll_tap("Import playlists from Spotify, YouTube…")
    p.see("Choose the file")
    look(p, "import-playlists")
    p.back()
    p.tap("Home", last=True)
    p.tap("Settings")
    p.scroll_tap("Bandcamp")
    p.see("Bandcamp isn’t connected")
    p.see("Sign in at Bandcamp")
    look(p, "bandcamp")
    p.back()
    p.back()


@step
def a_folder(p: Phone) -> None:
    library(p)
    p.tap("Playlists")
    p.tap("Walked")
    p.tap("More about Walked")
    p.scroll_tap("More…")
    p.scroll_tap("Put in a folder")
    p.tap("New folder")
    p.type("Name", "Walks", last=True)
    p.tap("Make it")
    home(p)
    library(p)
    p.tap("Playlists")
    # They are one list until folders are asked for.
    p.tap("Folders")
    p.see("Walks")
    look(p, "playlist-folder")
    # One an import would have made for nothing.
    p.tap("New")
    p.tap("New folder")
    p.type("Name", "Imports", last=True)
    p.tap("Make it")
    p.tap("Tidy folders")
    p.see("No playlist is lost.")
    p.tap("Tidy", last=True)
    p.gone("Imports")
    p.see("Walks")
    p.tap("Walks")
    p.tap("New")
    p.tap("New playlist")
    p.type("Name", "Morning walk")
    p.tap("Make it")
    p.see("More about Morning walk")
    # Made empty first, then filled from a song's own menu.
    album(p, "First Light")
    p.tap("More about Signal")
    p.scroll_tap("Add to a playlist")
    p.tap("Morning walk")
    p.see("Added to Morning walk")
    home(p)
    library(p)
    # Wherever its songs are, it stays in the list: with its first song it had left it.
    p.tap("Albums")
    p.tap("Which music")
    p.tap("On this phone")
    p.tap("Playlists")
    # Another tab was open in between, so it begins at the top again.
    p.tap("Walks")
    p.tap("Morning walk")
    p.see("More about Signal")
    look(p, "playlist-filled")
    library(p)
    p.tap("Albums")
    p.tap("Which music")
    p.tap("Everything")


@step
def the_library(p: Phone) -> None:
    library(p)
    for tab, there in (("Artists", "Tin Orchard"), ("Songs", "Drift"), ("Genres", "Ambient"), ("Composers", "Ada Moor"), ("Decades", "1990s")):
        library_tab(p, tab)
        p.reach(there)
        look(p, f"library-{tab.lower()}")


@step
def how_a_list_is_looked_at(p: Phone) -> None:
    library(p)
    p.tap("Albums")
    p.tap("Date added, newest first")
    p.see("Tap the one in use again to turn it round.")
    look(p, "sort")
    p.tap("Title, A–Z")
    p.tap("Show lines")
    p.see("Show covers")
    look(p, "library-lines")
    p.tap("Title, A–Z")
    p.see("Tap the one in use again to turn it round.")
    p.tap("Title, A–Z", last=True)
    p.see("Title, Z–A")
    p.tap("Show covers")
    library_tab(p, "Songs")
    p.see("Letters")
    look(p, "library-letters")
    p.tap("Only what you love")
    look(p, "library-loved")
    p.tap("Only what you love")
    p.see("Letters")
    library_tab(p, "Genres")
    p.tap("Name, A–Z")
    p.tap("Number of songs, most first")
    p.see("Number of songs, most first")
    look(p, "library-genres-most")


@step
def an_artist(p: Phone) -> None:
    library(p)
    p.tap("Artists")
    p.scroll_tap("Harbour Lights")
    p.see("layed")  # "Not played yet", or how often
    # One list of songs at a time; the walk's server has no streaming service to say what they are best known for.
    p.tap("Popular")
    p.see("best known for", 20)
    p.tap("In your library")
    p.see("Morning")
    look(p, "artist")
    their_albums(p)
    look(p, "artist-albums")
    p.tap("Year, newest first")
    p.see("Tap the one in use again to turn it round.")
    p.back()
    p.tap("Only yours")
    p.see("Second Wind")
    p.tap("Only yours")


@step
def a_link_to_an_artists_page(p: Phone) -> None:
    library(p)
    p.tap("Artists")
    # An earlier step left this page far down: opened again it begins at its top.
    p.scroll_tap("Harbour Lights")
    p.tap("More about Harbour Lights")
    look(p, "artist-menu")
    p.scroll_tap("More…")
    p.scroll_tap("Copy link")
    p.gone("Pick several")
    p.see("In your library")
    look(p, "link-copied")


def their_albums(p: Phone) -> None:
    """From the top of an artist's page to their albums: a song's line names its album too."""
    p.reach("Discography")
    p.swipe(540, 1500, 540, 900)


def look_for(p: Phone, words: str) -> None:
    """Type into the search box: it is as an earlier step left it."""
    if p.find("Clear"):
        p.tap("Clear")
    p.type("Songs, albums, artists, or a link", words)


@step
def back_to_where_a_list_stood(p: Phone) -> None:
    library(p)
    p.tap("Artists")
    p.scroll_tap("Harbour Lights")
    their_albums(p)
    opens_and_comes_back(p, "Second Wind", last=True)
    home(p)
    p.tap("Search", last=True)
    look_for(p, "Harbour")
    p.see("Second Wind", 20)
    # Moving the list by hand sends the keyboard away.
    p.swipe(540, 1100, 540, 1050, 300)
    opens_and_comes_back(p, "Second Wind")


@step
def lists_with_nothing_in_them(p: Phone) -> None:
    library(p)
    p.tap("Artists")
    p.tap("Only what you love")
    p.see("Nothing here has a heart yet")
    look(p, "nothing-loved")
    p.tap("Show everything")
    p.see("Tin Orchard")
    p.tap("Search", last=True)
    look_for(p, "zzxqzzxq")
    p.see("Nothing here by that name.", 20)
    look(p, "nothing-found")
    p.tap("Playlists")
    p.see("No playlists here by that name.")
    p.tap("Search everything")
    p.see("Nothing here by that name.")
    home(p)
    play_album(p, "First Light", "Drift")
    open_player(p, "Drift")
    p.tap("Queue")
    p.see("Nothing is queued after this song.")
    look(p, "queue-end")


@step
def wanted_says_how_it_works(p: Phone) -> None:
    library(p)
    p.tap("Wanted")
    p.see("ticked off by itself")
    look(p, "wanted")


@step
def a_link_shared_from_another_app(p: Phone) -> None:
    """It opens the search and plays nothing. The server refuses this address by itself: nobody outside is asked."""
    text = "Listen: https://example.org/song"
    p.shell(f"am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT '{text}' -n {APP}/org.chorus.android.MainActivity")
    p.see("https://example.org/song", 20)
    # The server's reason alone, and no use in asking again.
    said = p.see("Chorus can’t read this link", 20).says
    if not said.startswith("Chorus can’t"):
        raise Missing(f"the reason alone, not “{said}”")
    p.gone("Try again")
    look(p, "link-shared")
    p.tap("Clear")
    home(p)


@step
def the_shortcuts_of_the_icon(p: Phone) -> None:
    """Search opens with the keyboard; the other plays the library shuffled."""
    def take(name: str) -> None:
        p.shell(f"am start -a org.chorus.android.{name} -n {APP}/org.chorus.android.MainActivity")

    take("SEARCH")
    p.see("Songs, albums, artists, or a link", 20)
    time.sleep(1)
    if "mInputShown=true" not in p.shell("dumpsys input_method"):
        raise Missing("the search has no keyboard")
    look(p, "shortcut-search")
    home(p)
    take("SHUFFLE")
    playing(p)


@step
def a_song_asked_for_by_voice(p: Phone) -> None:
    """As the assistant hands it over, with the "by" that is in no song."""
    p.shell(f"am start -a android.media.action.MEDIA_PLAY_FROM_SEARCH --es query 'Lantern by Harbour Lights' -n {APP}/org.chorus.android.MainActivity")
    until = time.monotonic() + 25
    # Two of their albums have it.
    while not p.song().startswith("Lantern, Harbour Lights"):
        if time.monotonic() > until:
            raise Missing(f"“Lantern by Harbour Lights” doesn’t play: it is “{p.song()}”")
        time.sleep(0.5)
    playing(p)


@step
def search(p: Phone) -> None:
    p.tap("Search", last=True)
    look_for(p, "Lantern")
    p.see("Marrow", 20)
    p.tap("Albums")
    p.see("No albums here by that name.")
    p.tap("All")
    look(p, "search")
    # Mistyped: what comes close is said to be only that.
    look_for(p, "Lantren")
    p.see("This comes close.", 20)
    p.see("Marrow")
    look(p, "search-close")
    look_for(p, "Lantern")
    p.see("Marrow", 20)
    # What a search led to makes it worth offering again.
    # Moving the list by hand sends the keyboard away.
    p.shell("input swipe 540 1200 540 1000 300")
    time.sleep(1)
    if "mInputShown=true" in p.shell("dumpsys input_method"):
        raise Missing("the keyboard stays over what was found")
    p.tap("Marrow")
    p.tap("Clear")
    p.see("Searched lately")
    look(p, "searched")
    look_for(p, "number%s12%sof%sthe%smorning")
    p.see("In the lyrics", 20)
    look(p, "search-lyrics")


def which_song_it_was(p: Phone) -> None:
    """A listen of a song that isn't here is said to be one that is, and taken back."""
    p.tap("More about Hollow Bell")
    p.scroll_tap("Choose the song…")
    p.see("You played Hollow Bell by Wren & Salt")
    p.tap("Clear")
    p.type("Find a song", "Harbour")
    look(p, "history-which-song")
    p.tap("Marrow")
    p.see("“Harbour” it is")
    p.tap("Undo")
    p.tap("More about Hollow Bell")
    p.see("Choose the song…")
    p.back()
    p.gone("Choose the song…")


@step
def history_and_statistics(p: Phone) -> None:
    p.tap("History", last=True)
    p.see("Statistics")
    look(p, "history")
    # When was that heard? Without its accent, and with the words of both names.
    p.type("Find in your history", "cafe%snorthern")
    p.gone("Hollow Bell")
    p.see("Northern Tram")
    look(p, "history-found")
    p.tap("Clear")
    p.see("Hollow Bell")
    which_song_it_was(p)
    p.tap("Statistics")
    p.see("Week")
    look(p, "statistics")
    # The demo's plays may be older than a month.
    p.tap("All time")
    p.see("Time of day")
    p.scroll_tap("Bands with the same members together")
    look(p, "statistics-families")
    p.tap("Your map")
    time.sleep(3)
    p.gone("There is no map yet")
    look(p, "your-map")
    library_tab(p, "Loved and rated")
    time.sleep(3)
    look(p, "loved-and-rated")


@step
def suggestions(p: Phone) -> None:
    """Before anything is typed, the search page offers something."""
    p.tap("Search", last=True)
    time.sleep(5)
    look(p, "suggestions")


@step
def settings(p: Phone) -> None:
    p.tap("Settings")
    look(p, "settings")
    p.scroll_tap("Sound")
    p.tap("Songs run into each other")
    look(p, "settings-choice")
    p.tap("6 seconds")
    p.see("6 seconds")
    p.tap("Equalizer")
    p.tap("More bass")
    p.see("More bass")
    look(p, "settings-sound")
    p.back()
    p.scroll_tap("Local files")
    p.see("Pick a folder with your own music")
    p.see("Pick a folder…")
    look(p, "settings-local-files")
    p.back()
    p.reach("Streaming quality")
    look(p, "settings-streaming")
    p.scroll_tap("Scrobbling")
    p.see("Link ListenBrainz")
    look(p, "scrobbling")
    p.back()
    p.scroll_tap("Bring in your listens")
    p.see("Choose the files")
    look(p, "imports")
    p.back()
    # Android asks where to, and the file is there afterwards, whole.
    p.scroll_tap("Download your data")
    p.see("chorus-data.zip", 30)
    look(p, "save-data")
    # Written in capitals on some versions of Android.
    p.tap(next(n.says for n in p.settled() if n.says.lower() == "save"))
    p.see("Your data is saved", 60)
    held = p.shell("unzip -l /sdcard/Download/chorus-data.zip")
    if "README.txt" not in held or "listens/" not in held:
        raise Missing(f"the file of one's data holds:\n{held}")
    p.shell("rm /sdcard/Download/chorus-data.zip")
    p.reach("Your devices")
    look(p, "settings-your")
    p.scroll_tap("More settings")
    p.see("Show what I hid")
    p.reach("When a song has several files")
    look(p, "settings-more")
    p.reach("Your library in numbers")
    look(p, "settings-library")


@step
def a_car_looks_through_the_library(p: Phone) -> None:
    """Over Android's media browser, as Android Auto does."""
    p.shell(f"am start -n {APP}/org.chorus.android.CarActivity")
    p.see("Playlists", 20)
    p.tap("Home")
    p.see("Shuffle everything")
    look(p, "car")
    p.back()
    p.shell(f"am start -n {APP}/org.chorus.android.CarActivity")
    p.tap("Albums", 20)
    p.scroll_tap("Bone Dry")
    playing(p)
    p.back()


@step
def play_on_a_headset_after_the_app_is_gone(p: Phone) -> None:
    play_album(p, "First Light", "Morning")
    p.shell("input keyevent 3")
    # Gone at once, as when Android takes the memory back.
    p.shell(f"run-as {APP} sh -c 'kill -9 $(pidof {APP})'")
    time.sleep(3)
    if p.playing_at() is not None:
        raise Missing("the app wasn't gone")
    p.shell("cmd statusbar expand-settings")
    time.sleep(3)
    look(p, "lock-screen-resume")
    p.shell("cmd statusbar collapse")
    p.shell("input keyevent 126")
    playing(p)
    p.start()
    home(p)


def only_what_is_here(p: Phone) -> None:
    """Every album listed has songs on the phone: the kept one, and any the radio fetched ahead."""
    artists = ("Harbour Lights", "The Quiet Mile", "東京カーブ", "Marrow", "Tin Orchard")
    until = time.monotonic() + 12
    while True:
        nodes = p.settled()
        # A whole one has the mark beside its artist; of another it says how much is here. Under 2000 is the player.
        marks = [n.y for n in nodes if n.says == "On this phone"]
        lines = [n for n in nodes if n.y < 2000 and (n.says in artists or n.says.startswith(tuple(f"{a} · " for a in artists)))]
        elsewhere = [n.says for n in lines if not n.says.endswith(" here") and not any(abs(n.y - y) < 20 for y in marks)]
        if lines and not elsewhere:
            return
        if time.monotonic() > until:
            raise Missing(f"listed without a song on the phone: {elsewhere}" if lines else "no album is listed")


@step
def kept_songs_play_offline(p: Phone) -> None:
    album(p, "Bone Dry")
    p.tap("Download")
    p.see("To this phone")
    look(p, "download-choice")
    p.tap("To this phone")
    # The press is answered at once; with songs this short the word that they arrived may be there already.
    look(p, "download-taken")
    p.see("Kept on this phone", 60)
    look(p, "kept")
    home(p)
    library(p)
    p.tap("Downloads")
    p.button("This phone")
    p.see("Bone Dry")
    look(p, "downloads")
    p.tap("The server")
    p.tap("Missing songs")
    p.gone("Asking the server")
    look(p, "missing-songs")
    p.back()
    p.back()
    p.tap("Which music")
    p.tap("On this phone")
    p.see("Bone Dry")
    only_what_is_here(p)
    look(p, "library-here")
    # Everything is shuffled of the part that is listed.
    p.tap("Home", last=True)
    p.see("Shuffle what is here")
    library(p)
    p.tap("Which music")
    p.tap("Everything")
    p.see("Long Road")
    home(p)
    # While it is open: the phone says at once that its network is gone.
    with no_network(p):
        p.see("No network", 6)
        look(p, "no-network")
    p.gone("No network", 30)
    # And started without one.
    p.stop()
    with no_network(p):
        p.start()
        p.see("Shuffle what is here", 30)
        # The library lists by itself what can be heard.
        p.see("Bone Dry")
        look(p, "home-offline")
        library(p)
        only_what_is_here(p)
        # A playlist made without the server is there at once.
        p.tap("Playlists")
        p.tap("New")
        p.tap("New playlist")
        p.type("Name", "Tunnel")
        p.tap("Make it")
        p.see("More about Tunnel")
        look(p, "playlist-made-offline")
        library(p)
        p.tap("Albums")
        look(p, "library-offline")
        play_album(p, "Bone Dry", "Drift")
        look(p, "offline")
    p.gone("No network", 40)


@step
def pages_that_need_the_server(p: Phone) -> None:
    """Without a network each says so in words, and asked again with one it is there."""
    p.stop()
    with no_network(p):
        p.start()
        p.see("Shuffle what is here", 30)
        p.see("No network. Songs on this phone play")
        p.tap("Search", last=True)
        p.see("Suggestions come back with the connection.", 20)
        look(p, "suggestions-offline")
        look_for(p, "zzxqzzxq")
        p.see("Nothing here by that name.", 20)
        p.see("Offline: only your library was searched.")
        look(p, "search-offline")
        # The keyboard has the tabs' place.
        p.back()
        p.tap("History", last=True)
        p.tap("Statistics")
        p.see("The statistics aren’t here", 20)
        p.button("Try again")
        look(p, "statistics-offline")
    p.gone("No network", 40)
    if p.find("The statistics aren’t here"):
        p.tap("Try again")
    p.gone("The statistics aren’t here", 20)


@step
def an_artist_turned_away_comes_back(p: Phone) -> None:
    """From the page of what was learned, in the history."""
    library(p)
    library_tab(p, "Artists")
    # An earlier step left this page far down: opened again it begins at its top.
    p.scroll_tap("Harbour Lights")
    p.tap("More about Harbour Lights")
    p.scroll_tap("Never play Harbour Lights again")
    p.see("Harbour Lights won’t play again unless you pick them.")
    home(p)
    p.tap("Settings")
    p.scroll_tap("Never played again")
    look(p, "learned")
    p.see("Harbour Lights")
    p.tap("Play again")
    p.gone("Never played again")
    # Refused and brought back: one line each, though the server keeps two changes of both.
    library_tab(p, "Loved and rated")
    p.see("Never again: Harbour Lights")
    p.see("Playing again: Harbour Lights")


@step
def a_songs_menu_turns_its_artist_away(p: Phone) -> None:
    """And says how to take that back in the same place; the song itself is a line of its own."""
    album(p, "First Light")
    p.tap("More about Morning")
    p.reach("Never play this song again")
    look(p, "song-menu-never")
    p.scroll_tap("Never play Harbour Lights again")
    p.tap("Undo")
    p.tap("More about Morning")
    p.scroll_tap("Never play Harbour Lights again")
    p.tap("More about Morning")
    p.scroll_tap("Play Harbour Lights again")
    p.see("Harbour Lights can play again.")


@step
def a_songs_radio_begins_with_it(p: Phone) -> None:
    """Also while shuffle is on; two songs, as chance could begin with one. Near the end, for it leaves shuffle on."""
    album(p, "First Light")
    p.tap("Shuffle")
    playing(p)
    for song in ("Lantern", "Drift"):
        home(p)
        album(p, "First Light")
        p.reach(f"More about {song}")
        p.tap(f"More about {song}")
        p.scroll_tap("Start radio")
        until = time.monotonic() + 20
        while p.song() != f"{song}, Harbour Lights, First Light":
            if time.monotonic() > until:
                raise Missing(f"a radio around {song} began with “{p.song()}”")
            time.sleep(0.5)
        playing(p)
    open_player(p, "Drift")
    p.see("Radio · Drift")
    look(p, "radio")
    # Its controls are over what comes next, and so is its end.
    p.tap("Queue")
    p.see("Radio · Drift")
    before = to_come(p)
    if len(before) < 2:
        raise Missing(f"two songs of the radio to come: {before}")
    (first, y0), (second, y1) = before[:2]
    p.swipe(1006, y0, 1006, y1 + (y1 - y0) // 4, 900)
    # Longer than the server takes to look at the radio after a move.
    time.sleep(5)
    after = [title for title, _ in to_come(p)]
    if after[:2] != [second, first]:
        raise Missing(f"“{first}” was dragged under “{second}” in a radio, and the queue is {after}")
    p.tap("Radio controls")
    p.see("Stays close")
    look(p, "radio-controls")
    p.tap("Stop the radio")
    p.gone("Radio · Drift")


def on(p: Phone, title: str, wait: float) -> int:
    """Wait until this song sounds; where it is."""
    until = time.monotonic() + wait
    while True:
        at = p.playing_at()
        if at is not None and p.song().startswith(title):
            return at
        if time.monotonic() > until:
            raise Missing(f"“{title}” doesn’t play: it is “{p.song()}”, {'paused' if p.paused_at() is not None else 'playing' if at else 'stopped'}")
        time.sleep(1)


@step
def offline_mode(p: Phone) -> None:
    """Turned on in the settings: what is here plays, a restart doesn't end it, and one tap does."""
    p.tap("Home", last=True)
    p.tap("Settings")
    p.scroll_tap("Offline mode")
    p.see("Offline mode. Songs on this phone play")
    look(p, "offline-mode")
    p.stop()
    p.start()
    p.see("Offline mode. Songs on this phone play", 30)
    library(p)
    only_what_is_here(p)
    p.tap("Offline mode. Songs on this phone play; changes are sent later. Tap to go online.")
    p.gone("Offline mode. Songs on this phone play", 40)
    home(p)


@step
def the_network_goes_while_a_song_plays(p: Phone) -> None:
    """A tunnel: what is here plays, a song that isn't is waited for, and it goes on by itself when the network is back."""
    play_album(p, "Second Wind", "Morning")
    on(p, "Morning", 12)
    with no_network(p):
        time.sleep(8)
        look(p, "tunnel")
        on(p, "Morning", 3)
        p.shell("input keyevent 87")
        time.sleep(15)
        look(p, "tunnel-next")
        if p.paused_at() is not None:
            raise Missing(f"without a network it stands paused at “{p.song()}”")
        asked = p.song()
    p.gone("No network", 40)
    on(p, asked, 30)


def another(p: Phone, than: str, wait: float) -> str:
    """Wait until a song other than this one sounds; which it is."""
    until = time.monotonic() + wait
    while (now := p.song()) == than or p.playing_at() is None:
        if time.monotonic() > until:
            raise Missing(f"nothing follows “{than}”: it is “{now}”, {'paused' if p.paused_at() is not None else 'not paused'}")
        time.sleep(2)
    return now


@step
def it_plays_on_with_the_screen_off(p: Phone) -> None:
    """In a pocket, while Android saves what it can: one song after another, and none waits for the screen."""
    play_album(p, "Long Road", "Morning")
    song = p.song()
    p.shell("dumpsys battery unplug; input keyevent 223")
    try:
        said = p.shell("dumpsys deviceidle force-idle")
        if "idle mode" not in said or "Unable" in said:
            raise Missing(f"the phone doesn't doze: {said.strip()}")
        for _ in range(2):
            # A song is a minute long.
            song = another(p, song, 80)
    finally:
        p.shell("dumpsys deviceidle unforce; dumpsys battery reset; input keyevent 224; wm dismiss-keyguard")
    time.sleep(2)
    look(p, "after-the-pocket")
    on(p, song, 5)


@step
def the_server_is_updated_while_a_song_plays(p: Phone) -> None:
    """It is gone for a while. What is on the phone plays on, also the next songs, and the app finds the server again by
    itself. (The songs of the album are fetched ahead: waiting for one that isn't here is not seen in this.)"""
    play_album(p, "Bone Dry", "Morning")
    with no_server():
        time.sleep(5)
        on(p, "Morning", 3)
        p.shell("input keyevent 87")
        time.sleep(1)
        p.shell("input keyevent 87")
        time.sleep(12)
        look(p, "server-gone")
        if p.paused_at() is not None:
            raise Missing(f"without the server it stands paused at “{p.song()}”")
    # It is asked for again every 30 s at the latest, and the server needs a moment to start.
    p.gone("Your server doesn’t answer", 60)
    look(p, "server-back")
    playing(p)


def keep_what_plays(p: Phone, on_it: bool) -> None:
    """The switch in Downloads; what was kept by itself goes when it is turned off."""
    library(p)
    p.tap("Downloads")
    p.button("This phone")
    p.settled()  # what is downloaded comes in above it
    p.scroll_tap("Keep what plays")
    if on_it:
        p.reach("Room for them")
        p.scroll_tap("Empty the cache")
        p.see("What you downloaded stays")
    else:
        p.gone("Room for them")
    look(p, f"keep-what-plays-{'on' if on_it else 'off'}")
    home(p)


@step
def a_song_that_is_not_here_waits_for_the_server(p: Phone) -> None:
    """Nothing is fetched ahead, and the server goes: the next song is waited for, and sounds by itself."""
    keep_what_plays(p, on_it=False)
    try:
        play_album(p, "Rust", "Morning")
        first = p.song()
        with no_server():
            # The one after this may be in the player already: further on than that.
            for _ in range(3):
                p.shell("input keyevent 87")
                time.sleep(1)
            time.sleep(12)
            look(p, "waits-for-the-server")
            asked = p.song()
            if asked == first:
                raise Missing("“Next” does nothing without the server")
            if p.playing_at() is not None:
                raise Missing(f"“{asked}” sounds without the server: this step shows nothing")
        # The server starts, and is asked for every 30 s at the latest.
        on(p, asked, 75)
        playing(p)
        look(p, "waited-for")
    finally:
        home(p)
        keep_what_plays(p, on_it=True)


@step
def the_app_dies_in_the_middle_of_a_song(p: Phone) -> None:
    """Android takes the memory back: opened again, the same song stands where it was."""
    play_album(p, "Second Wind", "Signal")
    time.sleep(20)
    at = on(p, "Signal", 12)
    p.shell(f"run-as {APP} sh -c 'kill -9 $(pidof {APP})'")
    time.sleep(3)
    p.start()
    p.see("Shuffle everything", 40)
    p.see("Signal")
    look(p, "after-the-kill")
    p.button("Play")
    p.tap("Play", last=True)
    now = on(p, "Signal", 20)
    if now < at - 12_000:
        raise Missing(f"it was at {at} ms, and began again at {now} ms")


@step
def a_download_asked_for_without_a_network(p: Phone) -> None:
    """It waits, and comes by itself."""
    album(p, "Rust")
    p.button("Download")
    with no_network(p):
        p.see("No network", 10)
        p.tap("Download")
        p.see("To this phone")
        p.tap("To this phone")
        time.sleep(4)
        look(p, "download-waits")
    p.gone("No network", 40)
    p.see("Kept on this phone", 90)
    look(p, "download-came")


def upload_the_music_folder(p: Phone) -> None:
    """In Android's own page of files, which opens where it was last."""
    p.tap("Upload a folder")
    until = time.monotonic() + 30
    while True:
        said = {n.says for n in p.nodes()}
        use = next((s for s in said if s.lower() == "use this folder"), None)
        if use and "Paper Birds" in said:
            break
        if time.monotonic() > until:
            look(p, "upload-folder-FAILED")
            raise Missing("the phone's Music folder doesn't open")
        if use and "Music" in said:
            p.tap("Music")
        time.sleep(1)
    look(p, "upload-folder")
    p.tap(use)
    # The button; the question above it begins with the same word.
    p.tap("ALLOW" if any(n.says == "ALLOW" for n in p.settled()) else "Allow")


@step
def ones_own_music_goes_into_the_library(p: Phone) -> None:
    """A folder of this phone; and once more without a network, where it waits and goes on by itself."""
    p.shell("mkdir -p /sdcard/Music && cp -r '/data/local/tmp/Paper Birds' /sdcard/Music/")
    library(p)
    p.tap("Downloads")
    p.tap("The server")
    p.see("Upload a folder", 30)
    look(p, "upload")
    upload_the_music_folder(p)
    p.see("2 songs added", 90)
    look(p, "upload-done")
    p.shell("cp -r /data/local/tmp/Kites /sdcard/Music/")
    with no_network(p):
        upload_the_music_folder(p)
        p.see("Waiting for the server", 150)
        look(p, "upload-waits")
    p.see("1 song added", 200)
    look(p, "upload-came")
    album(p, "Paper Birds")
    p.see("Crease")
    look(p, "upload-album")


@step
def the_server_and_a_scan(p: Phone) -> None:
    home(p)
    p.tap("Settings")
    p.scroll_tap("What needs looking at")
    p.see("New music", 20)
    look(p, "server")
    p.tap("Scan now")
    # It may be over before it was seen to run.
    p.see("Last scan", 60)
    p.see("Scan now")
    p.back()
    home(p)


def sign_out(p: Phone) -> None:
    # The page of a playlist or an album has no way to the settings.
    if not p.find("Settings"):
        p.tap("Home", last=True)
    p.tap("Settings", last=True)
    p.scroll_tap("Sign out")
    p.tap("Sign out", last=True)
    p.see("Server address")


def no_way_to_the_server(p: Phone) -> None:
    """Its entry would stand right over “More settings”."""
    p.reach("More settings")
    p.gone("What needs looking at")


def not_told_of(p: Phone, *names: str) -> None:
    said = [n.says for n in p.settled()]
    if seen := [s for s in said if any(name in s for name in names)]:
        raise Missing(f"another library's music is on the screen: {seen}")


@cache
def two_libraries() -> None:
    """From here on the server has Ben's too, the folder of own.sh: "Paper Birds" and "Kites", which the owner may have uploaded as well."""
    admin = Admin(urlsplit(sys.argv[1]).port or 80)
    admin.library("Ben's", "/own", admin.person("ben"))


@cache
def found_songs() -> list[str]:
    """What a guest found at a streaming service (found.py)."""
    server = os.environ["WALK_SERVER"].split()
    # A server started again made its database's other files anew, which only it may write.
    subprocess.run([server[0], "exec", "--user", "0", server[1], "chmod", "-R", "a+rwX", "/data"], check=True, capture_output=True, timeout=60)
    return found(os.environ["WALK_DB"])


def the_owner_again(p: Phone) -> None:
    sign_out(p)
    # With songs played, what is new begins below the screen.
    sign_in(p, sys.argv[1], then="Shuffle everything")
    album(p, "Bone Dry")


def a_guest_hears_what_they_found(p: Phone) -> None:
    """A playlist of theirs plays, from files of a library that isn't theirs, and nothing says so [G-442]."""
    songs = found_songs()
    Admin(urlsplit(sys.argv[1]).port or 80, "gina").playlist("Found", songs)
    p.tap("Playlists")
    p.tap("Found", 40)
    p.see("Drift")
    look(p, "guest-playlist")
    p.tap("Signal")
    on(p, "Signal", 40)
    time.sleep(33)  # more than half of its minute, so it is in their history
    p.shell("input keyevent KEYCODE_MEDIA_NEXT")
    on(p, "Drift", 40)
    look(p, "guest-playing")
    p.shell("input keyevent KEYCODE_MEDIA_PAUSE")


# What only a member is shown, being about files on the server (web/e2e/standing.test.ts has the web's).
# A guest saves no files on the server.
ONLY_A_MEMBER = {"Download to the server", "On the server", "Downloads", "The server", "Upload", "Upload a folder", "Shuffle what is on the server"}


def everything_shown(p: Phone, name: str) -> dict[str, set[str]]:
    """What the pages say to somebody, their name and every number left out."""
    seen: dict[str, set[str]] = {}

    def note(at: str) -> None:
        says = (re.sub(r"\d+", "#", n.says.replace(name, "(name)")) for n in p.settled())
        seen[at] = seen.get(at, set()) | set(says)

    p.tap("Home", last=True)
    note("Home")
    library(p)
    for tab in ("Albums", "Artists", "Songs", "Playlists"):
        library_tab(p, tab)
        note(tab)
        if tab == "Songs":
            p.tap("Which music")
            note("the parts of the library")
            p.back()
    p.tap("More about The same")
    note("the menu of a playlist")
    p.back()
    p.tap("Home", last=True)
    p.tap("Settings")
    for _ in range(8):  # to its end
        note("Settings")
        p.shell("input swipe 500 1500 500 700 400")
    p.back()
    return seen


@step
def a_guest_is_shown_what_a_member_is(p: Phone) -> None:
    """A guest and a member whose library is empty do the same, and are then shown the same (owner, 2026-12-26)."""
    url = sys.argv[1]
    port = urlsplit(url).port or 80
    two_libraries()
    song = found_songs()[0]
    owner = Admin(port)
    owner.person("mia")
    owner.person("gus", guest=True)
    album = next(a["id"] for a in owner.ask("GET", "library/albums?limit=50")["items"] if a["name"] == FOUND_ALBUM)
    seen = {}
    for name in ("mia", "gus"):
        them = Admin(port, name)
        # The list first: nobody is told of a song, or its album, before it is on something of theirs.
        them.playlist("The same", [song])
        them.ask("PUT", f"likes/{song}", {"feeling": "love"})
        them.ask("PUT", f"stars/release/{album}")
        sign_out(p)
        sign_in(p, url, name, "Home")
        library(p)
        library_tab(p, "Albums")
        p.see(FOUND_ALBUM, 40)
        look(p, f"beside-{name}")
        seen[name] = everything_shown(p, name)
    faults = []
    for at, member in seen["mia"].items():
        guest = seen["gus"][at]
        faults += [f"{at}: only the member is shown “{s}”" for s in sorted(member - guest - ONLY_A_MEMBER)]
        faults += [f"{at}: only the guest is shown “{s}”" for s in sorted(guest - member)]
    if faults:
        raise Missing("a guest and a member differ:\n  " + "\n  ".join(faults))
    the_owner_again(p)


@step
def a_guest_finds_and_hears(p: Phone) -> None:
    """A guest's library is empty, and no list has another's music: only a search finds it."""
    url = sys.argv[1]
    two_libraries()
    Admin(urlsplit(url).port or 80).person("gina", guest=True)
    sign_out(p)
    sign_in(p, url, "gina", "Your library is empty")
    look(p, "guest")
    p.tap("Search", last=True)
    look_for(p, "Harbour")
    p.see("Second Wind", 20)  # a search finds what plays, whoever has it
    look(p, "guest-search")
    if "mInputShown=true" in p.shell("dumpsys input_method"):
        p.back()  # the keyboard, which is over the tabs
    p.tap("Library", last=True)
    p.see("Your library is empty")
    look(p, "guest-library")
    a_guest_hears_what_they_found(p)
    # Nor is a part of the library offered that is always empty for them.
    library(p)
    library_tab(p, "Songs")
    p.tap("Which music")
    p.see("On this phone")
    p.gone("On the server")
    look(p, "guest-parts")
    p.back()
    p.tap("Home", last=True)
    p.see("Play something new")
    # "The Quiet Mile" is what they just played, and stands in the player.
    not_told_of(p, "Harbour Lights", "Marrow", "Tin Orchard")
    look(p, "guest-home")
    # Which song a listen was is theirs to say, as for everybody.
    p.tap("History", last=True)
    p.see("More about Signal", 40)
    p.tap("More about Signal")
    p.scroll_tap("It was another song…")
    p.see("You played Signal")
    p.tap("Clear")
    p.type("Find a song", "Harbour")
    p.see("Harbour Lights", 20)
    look(p, "guest-which-song")
    p.back()
    if p.find("Which song is it?"):
        p.back()
    p.gone("Which song is it?")
    # Nor may they correct what everybody sees, so the song's page doesn't offer it.
    p.tap("More about Signal")
    further(p, "About this song")
    p.see("On the album", 30)
    p.gone("Correct it")
    look(p, "guest-about-song")
    p.back()
    p.tap("Home", last=True)
    p.tap("Settings")
    p.see("Downloads")
    look(p, "guest-settings")
    no_way_to_the_server(p)
    the_owner_again(p)


@step
def a_member_has_a_library_of_their_own(p: Phone) -> None:
    """Its lists have nothing of the other's."""
    url = sys.argv[1]
    two_libraries()
    sign_out(p)
    sign_in(p, url, "ben", "Shuffle everything")
    album(p, "Kites")
    look(p, "own-album")
    p.tap("String")
    playing(p)
    library(p)
    p.tap("Albums")
    p.see("Paper Birds")
    not_told_of(p, "Bone Dry", "First Light", "Rust")
    look(p, "own-library")
    # What the server would refuse them isn't offered: they don't correct the library.
    library_tab(p, "Artists")
    p.tap("Paper Sailors")
    p.tap("More about Paper Sailors")
    p.scroll_tap("More…")
    p.see("Copy link")
    p.gone("Correct it")
    look(p, "own-artist-menu")
    p.back()
    p.back()  # out of “More…”, then out of the menu
    p.tap("Search", last=True)
    look_for(p, "Lantern")
    p.see("Harbour Lights", 20)  # whose song it is: it plays, and isn't Ben's
    look(p, "own-search")
    home(p)
    p.tap("Settings")
    no_way_to_the_server(p)
    p.back()
    home(p)
    the_owner_again(p)


SONGS_OF_THE_YEAR = ("Morning", "Harbour", "Signal", "Lantern", "Drift")


def a_year_of_plays(year: int) -> None:
    """Every third day some songs, one artist more than the others, until the story's last day. And what the rarer screens
    tell of: days full of songs, nights with somebody who then wasn't heard again, and two years before."""
    artists = [("Harbour Lights", "First Light"), ("Marrow", "Bone Dry"), ("Harbour Lights", "Second Wind"), ("Tin Orchard", "Rust"), ("The Quiet Mile", "Long Road")]
    plays = []
    for day in range(0, 315, 3):
        begins = datetime(year, 1, 2, 8 + day % 13, 5, tzinfo=UTC) + timedelta(days=day)
        for i in range(2 + day % 5):
            artist, album = artists[(day // 3 + i) % (2 + day // 80)]
            plays.append((int(begins.timestamp()) + i * 70, artist, SONGS_OF_THE_YEAR[(day + i * i) % 5], album))

    def many(on: datetime, songs: int, *whose: tuple[str, str]) -> None:
        for i in range(songs):
            artist, album = whose[i % len(whose)]
            first = "星の道" if artist == "東京カーブ" else "Morning"
            plays.append((int(on.timestamp()) + i * 70, artist, (first, *SONGS_OF_THE_YEAR[1:])[i % 5], album))

    harbour, marrow, _, tin, mile = artists
    tokyo = ("東京カーブ", "夜の電車")
    many(datetime(year, 3, 10, 18, tzinfo=UTC), 24, marrow)
    many(datetime(year, 4, 11, 18, tzinfo=UTC), 18, harbour, marrow)
    for day in (5, 12, 19):
        many(datetime(year, 2, day, 1, tzinfo=UTC), 18, tokyo)
    many(datetime(year - 1, 5, 1, 12, tzinfo=UTC), 60, mile)
    many(datetime(year - 3, 5, 1, 12, tzinfo=UTC), 60, tin)
    Admin(urlsplit(sys.argv[1]).port or 80).played(plays)


@step
def the_year_as_a_story(p: Phone) -> None:
    """Wrapped: every screen of it, the guess, the age beside the real one, and the playlist at its end."""
    today = date.today()
    year = today.year if today.month == 12 else today.year - 1
    a_year_of_plays(year)
    owner = Admin(urlsplit(sys.argv[1]).port or 80)
    until = time.monotonic() + 60
    while not owner.ask("GET", f"wrapped?year={year}"):
        if time.monotonic() > until:
            raise Missing(f"the server tells no story of {year}")
        time.sleep(2)
    p.tap("History", last=True)
    library_tab(p, "Your year")
    p.tap(f"Your {year} Wrapped")
    p.see("Share", 30)
    seen = []
    for at in range(1, 21):
        time.sleep(1)
        look(p, f"wrapped-{at:02}")
        says = {n.says for n in p.nodes()}
        seen.append(says)
        if any("Playlist of your top" in s for s in says):
            break
        if "Share" not in says:  # the guess, which can't be shared
            p.tap(next(t for t in SONGS_OF_THE_YEAR if t in says))
            look(p, f"wrapped-{at:02}-guessed")
        if "Compare with my age" in says:
            p.tap("Compare with my age")
            p.type("Year", "1990", last=True)
            p.tap("Compare", last=True)
            p.see("You turned")
            look(p, f"wrapped-{at:02}-beside")
        # The card's edge: in its middle there may be something to press.
        p.shell("input tap 1030 1200")
    else:
        raise Missing("the story has no end")
    if len(seen) < 14:
        raise Missing(f"the story has only {len(seen)} screens")
    p.tap("Share")
    time.sleep(3)
    look(p, "wrapped-shared")
    p.back()
    p.tap("Playlist of your top")
    p.gone("Playlist of your top", 20)
    p.see(str(year), 20)
    if not any(p.find(song) for song in SONGS_OF_THE_YEAR):
        raise Missing("the playlist of the year has none of its songs")
    look(p, "wrapped-playlist")


@step
def a_login_page_in_front_of_the_server(p: Phone) -> None:
    """Signed in at it inside the app, without any header typed; and again, from the line over the pages, once it forgot
    this phone. The very last step: it signs out and in to an address that is gone afterwards."""
    with Gate(urlsplit(sys.argv[1]).port or 80) as gate:
        p.tap("Settings")
        p.scroll_tap("Sign out")
        p.tap("Sign out", last=True)
        p.type("Server address", f"http://10.0.2.2:{gate.port}")
        p.tap("Continue")
        p.see("A web page answers here", 20)
        look(p, "gate-found")
        p.tap("Open the login page")
        p.tap("Open the gate", 40)
        with_password(p)
        gate.forgets()
        p.stop()
        p.start()
        p.see("A login page is in the way", 40)
        look(p, "gate-in-the-way")
        p.tap("A login page is in the way")
        p.see("Sign in to reach it")
        p.gone("A login page is in the way")
        look(p, "gate-settings")
        p.tap("Sign in")
        p.tap("Open the gate", 40)
        # Home again.
        p.see("Settings", 40)
        p.gone("A login page is in the way", 30)
        look(p, "gate-passed")
        # The same at an Authelia, whose login the app does itself.
        gate.authelia = True
        gate.forgets()
        p.stop()
        p.start()
        p.see("A login page is in the way", 40)
        p.tap("A login page is in the way")
        p.tap("Sign in")
        p.see("Stay signed in", 40)
        look(p, "authelia")
        p.type("User name", "owner")
        p.type("Password", "wrong")
        p.tap("Sign in", last=True)
        p.see("Wrong name or password", 20)
        look(p, "authelia-wrong")
        # To its end, and all of it away; the words go with it.
        p.tap("Password")
        time.sleep(1)  # the tap places the cursor, wherever it lands: away on both sides of it
        p.shell("input keyevent" + " 67" * 6 + " 112" * 6)
        p.gone("Wrong name or password")
        p.shell("input text gate-password")
        p.tap("Sign in", last=True)
        p.type("One-time code", "123456")
        look(p, "authelia-code")
        p.tap("Send the code")
        # Home again.
        p.see("Settings", 40)
        p.gone("A login page is in the way", 30)


@step
def taps_all_over(p: Phone) -> None:
    """Fingers that know nothing of the app: it neither dies nor hangs. The last step: they may well sign it out."""
    for seed in (11, 22, 33):
        p.stop()
        p.start()
        time.sleep(4)  # whatever is there now
        said = p.shell(f"monkey -p {APP} -s {seed} --throttle 90 --pct-syskeys 0 --pct-anyevent 0 -v 600", wait=300)
        (p.shots / f"taps-{seed}.log").write_text(said)
        look(p, f"taps-{seed}")
        for trouble in ("// CRASH", "// NOT RESPONDING"):
            if (at := said.find(trouble)) >= 0:
                raise Missing(f"series {seed}: " + " | ".join(said[at:].splitlines()[:6]))


def sign_in(p: Phone, url: str, name: str = "owner", then: str = "Newly added") -> None:
    """`then`: what the first page says."""
    p.start()
    p.type("Server address", url)
    p.tap("Continue")
    until = time.monotonic() + 60
    while not p.find("Name and password") and time.monotonic() < until:
        # An emulator that has just started may have no network yet.
        if p.find("Nothing answers"):
            p.tap("Continue")
        time.sleep(1)
    with_password(p, name, then)
    look(p, "home" if name == "owner" else f"home-{name}")


def told_what_chorus_is(p: Phone, name: str, then: str) -> None:
    """The window of a phone that is new to chorus; on one that isn't, the first page comes without it."""
    until = time.monotonic() + 40
    while time.monotonic() < until:
        if p.find("Welcome to chorus"):
            p.see("A radio you can correct")
            look(p, f"welcome-{name}")
            p.tap("Start listening")
            p.gone("Welcome to chorus")
            return
        if p.find(then):
            time.sleep(3)  # the server's word on who this is comes a moment after the page
            if not p.find("Welcome to chorus"):
                return
        time.sleep(1)


def with_password(p: Phone, name: str = "owner", then: str = "Shuffle everything") -> None:
    p.tap("Name and password", 40)  # the app's first question to the server, on an emulator that has just started
    p.type("User name", name)
    look(p, "sign-in")
    p.type("Password", "demo-password" if name == "owner" else f"{name}-password", last=True)
    p.tap("Sign in", last=True)
    told_what_chorus_is(p, name, then)
    p.see(then, 40)


# How long the longer steps take on GitHub's emulators, in seconds; the others about a minute (2026-12-29).
SECONDS = {
    "the_year_as_a_story": 170,
    "a_guest_finds_and_hears": 350,
    "a_guest_is_shown_what_a_member_is": 450,
    "a_member_has_a_library_of_their_own": 250,
    "kept_songs_play_offline": 205,
    "a_folder": 194,
    "ones_own_music_goes_into_the_library": 177,
    "a_login_page_in_front_of_the_server": 169,
    "it_plays_on_with_the_screen_off": 154,
    "a_songs_menu_turns_its_artist_away": 149,
    "marks_on_a_song": 143,
    "a_songs_radio_begins_with_it": 141,
    "a_song_that_is_not_here_waits_for_the_server": 133,
    "history_and_statistics": 130,
    "settings": 126,
    "several_songs": 124,
    "a_playlist": 123,
    "how_a_list_is_looked_at": 108,
    "a_cover_is_chosen_and_put_back": 107,
    "an_album_is_corrected_and_put_back": 103,
}
# These use the playlist that "a_playlist" makes.
OF_THE_PLAYLIST = {"a_playlist_at_listenbrainz", "a_folder"}
# Emulators at once for the whole walk.
PARTS = 12
# Of so many changed steps or fewer, one emulator walks only those.
FEW = 8


def with_the_playlist(names: list[str]) -> list[str]:
    return ["a_playlist", *names] if OF_THE_PLAYLIST & set(names) and "a_playlist" not in names else names


def shared_out(limit: int) -> list[list[str]]:
    """The steps in turn, neighbours together, no emulator longer at it than `limit`."""
    out: list[list[str]] = [[]]
    for name, _ in STEPS:
        longer = with_the_playlist([*out[-1], name])
        if out[-1] and sum(SECONDS.get(n, 60) for n in longer) > limit:
            out.append(with_the_playlist([name]))
        else:
            out[-1] = longer
    return out


def part(which: int, of: int) -> list[str]:
    """The steps of one emulator of several, all of them done at about the same time."""
    limit = max(SECONDS.values())
    while len(shares := shared_out(limit)) > of:
        limit += 10
    # Never none, which would be all of them.
    return shares[which - 1] if which <= len(shares) else ["sign_in"]


def every_part() -> list[str]:
    return [f"{n}/{PARTS}" for n in range(1, PARTS + 1)]


def parts(before: str, now: str) -> list[str]:
    """What to walk after a change of this file from `before` to `now`: the steps that changed, else all of it."""

    def functions(source: str) -> tuple[dict[str, str], str]:
        steps, rest = {}, []
        for node in ast.parse(source).body:
            is_step = isinstance(node, ast.FunctionDef) and any(isinstance(d, ast.Name) and d.id == "step" for d in node.decorator_list)
            if is_step:
                steps[node.name] = ast.dump(node)
            else:
                rest.append(ast.dump(node))
        return steps, "".join(rest)

    (old, old_rest), (new, new_rest) = functions(before), functions(now)
    changed = [name for name, body in new.items() if old.get(name) != body]
    if old_rest != new_rest or not changed or len(changed) > FEW:
        return every_part()
    return [",".join(with_the_playlist(changed))]


def main() -> int:
    if sys.argv[1] == "parts":
        print(json.dumps(parts(sys.stdin.read(), Path(__file__).read_text())))
        return 0
    if sys.argv[1] == "all":
        print(json.dumps([*every_part(), "tv"]))
        return 0
    url, shots, wanted = sys.argv[1], Path(sys.argv[2]), sys.argv[3:]
    if len(wanted) == 1:
        wanted = part(*map(int, wanted[0].split("/"))) if "/" in wanted[0] else wanted[0].split(",")
    p = Phone(shots)
    p.crash()
    p.log()
    failed: list[str] = []
    for name, f in [("sign_in", lambda q: sign_in(q, url)), *STEPS]:
        if wanted and name != "sign_in" and name not in wanted:
            continue
        began = time.monotonic()
        why = ""
        try:
            # The fingers start wherever the app is: the address the step before them signed in to is gone by then.
            if name not in ("sign_in", "taps_all_over"):
                home(p)
            f(p)
        except (Missing, TimeoutError, OSError, ValueError, subprocess.SubprocessError) as e:
            why = str(e) or type(e).__name__
            look(p, f"FAILED-{name}")
        if crash := p.crash():
            (shots / f"CRASH-{name}.txt").write_text(crash)
            why = f"{why}; the app crashed: " + " | ".join(crash.strip().splitlines()[2:6])
        if asked := p.unknown():
            why = f"{why}; the app asked for what isn't there: {asked}"
        print(f"{'FAILED' if why else 'ok':6} {time.monotonic() - began:5.0f} s  {name.replace('_', ' ')}{': ' + why if why else ''}", flush=True)
        if why:
            print(f"::error title=Android walk::{name.replace('_', ' ')}: {why[:300]}", flush=True)
            failed.append(name)
            p.stop()
            p.start()
            if name == "sign_in":
                break
    print(f"{len(failed)} failed" if failed else "every step went well")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
