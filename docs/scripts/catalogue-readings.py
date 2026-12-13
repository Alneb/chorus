#!/usr/bin/env python3
"""The catalogue's reading of each song in a list, for the stream evaluation's `--readings`.

`search_eval --readings` (crates/chorus-providers/examples/search_eval.rs) gives the matcher another
reading of each wanted song: the catalogue's exact title, credit, album and length, keyed by ISRC.
The evaluation sample names its songs by artist, title and length only, so this finds each one the
way the catalogue source does in chorus (`catalogue.rs`, `by_text`): tracks credited to an artist
with that name key, whose name key holds every word of the title's core, within 3 s of the length;
the most popular first. It reads the catalogue only and prints JSON:

    {"readings": {"<isrc>": [{"title", "artist", "album", "duration_ms"}]}, "isrc": {"<n>": "<isrc>"}}

Run where the catalogue is: `python3 catalogue-readings.py --catalogue FILE --songs SAMPLE.jsonl`
(`--songs -` reads stdin). Reuses catalogue-prepare.py's name keys (tested against the Rust ones).
"""
from __future__ import annotations

import argparse
import json
import re
import runpy
import sqlite3
import sys
import types
from pathlib import Path

HERE = Path(__file__).resolve().parent
# The streaming tolerance's floor (stream_match: max(6 s, 2.5 %)) is wider; 3 s is the catalogue
# measurement's window (research note of 2026-12-13), so a reading is the song, not a neighbour.
WINDOW_MS = 3_000
# `Title::parse(..).core()` in short: bracketed parts and a " - …" tail are decoration.
DECORATION = re.compile(r"\s*[(\[][^)\]]*[)\]]|\s+-\s+.*$")


def load_prepare():
    """catalogue-prepare.py's name keys and encodings, as attributes."""
    return types.SimpleNamespace(**runpy.run_path(str(HERE / "catalogue-prepare.py"), run_name="catalogue_prepare"))


def reading(db, cp, dec, song: dict):
    """(isrc, reading) of the catalogue's likeliest track for this song, or None."""
    core = DECORATION.sub("", song["title"]).strip() or song["title"]
    words = [w for w in re.split(r"\W+", cp.text_key(core)) if w]
    ms = song.get("duration_ms") or (song["duration_s"] * 1000 if song.get("duration_s") else None)
    if not words or ms is None:
        return None
    artists = [r[0] for r in db.execute("SELECT rowid FROM artist WHERE name_key = ?", [cp.artist_key(song["artist"])])]
    if not artists:
        return None
    marks = ",".join("?" * len(artists))
    rows = db.execute(
        f"""SELECT t.rowid, t.name, t.name_key, b.name, t.isrc, t.duration_ms
            FROM track_artist x JOIN track t ON t.rowid = x.track JOIN album b ON b.rowid = t.album
            WHERE x.artist IN ({marks}) AND t.duration_ms BETWEEN ? AND ? AND t.isrc IS NOT NULL
            ORDER BY t.popularity DESC, t.rowid""",
        [*artists, ms - WINDOW_MS, ms + WINDOW_MS],
    )
    for rowid, name, key, album, isrc, length in rows:
        if all(w in key for w in words):
            credit = [r[0] for r in db.execute(
                "SELECT a.name FROM track_artist x JOIN artist a ON a.rowid = x.artist WHERE x.track = ? ORDER BY x.position",
                [rowid])]
            return dec(isrc), {"title": name, "artist": ", ".join(credit), "album": album, "duration_ms": length}
    return None


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--catalogue", type=Path, required=True)
    ap.add_argument("--songs", required=True, help="JSONL with n, artist, title, duration_s or duration_ms; - for stdin")
    a = ap.parse_args()
    cp = load_prepare()
    db = sqlite3.connect(f"file:{a.catalogue}?mode=ro", uri=True)
    schema = int(dict(db.execute("SELECT key, value FROM meta"))["schema_version"])
    dec = cp.isrc_decode if schema >= 2 else (lambda v: v)
    lines = (sys.stdin if a.songs == "-" else open(a.songs, encoding="utf-8")).read().splitlines()
    songs = [json.loads(line) for line in lines if line.strip()]
    readings, isrcs = {}, {}
    for song in songs:
        found = reading(db, cp, dec, song)
        if found:
            isrc, r = found
            readings.setdefault(isrc, []).append(r)
            isrcs[str(song["n"])] = isrc
    print(f"{len(songs)} songs, {len(isrcs)} read in {a.catalogue.name}", file=sys.stderr)
    json.dump({"readings": readings, "isrc": isrcs}, sys.stdout, ensure_ascii=False)
    return 0


if __name__ == "__main__":
    sys.exit(main())
