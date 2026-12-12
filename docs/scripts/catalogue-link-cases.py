#!/usr/bin/env python3
"""Collect the catalogue's text-fallback candidates for library songs whose ISRC it lacks.

The catalogue links library recordings by ISRC first (DISCOVERY.md §8). A song whose ISRC is not
in the catalogue can still be there under another ISRC: King Crimson's 1999 remasters
(GBCTX99…) against Spotify's 2014 remix (GBCTX14…), a Jethro Tull compilation. The fallback looks
the song up by artist name key, then keeps the artist's tracks within 5 s of its length; whether
a candidate is the same recording is decided by `chorus_domain::identity::best_match` (the
owner's rule: different ISRCs merge on name + length only with a remaster word in a song or album
title, otherwise review).

This script only gathers the facts; the Rust test `catalogue_link_cases` judges them. Its output
is the regression fixture crates/chorus-domain/tests/fixtures/catalogue-link-cases.jsonl:

    python3 catalogue-link-cases.py --catalogue catalogue-…-pop1.db --library library-facts.jsonl > cases.jsonl

`--library` is JSON lines {"isrc", "duration_ms", "title", "artists": [...], "albums": [...]}, one
per library recording with an ISRC (exported read-only from chorus.db). Reads the catalogue
read-only; works on schema 1 (text ids) and schema 2 (encoded ids).
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import sqlite3
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent

# The same window as chorus_domain::identity::REVIEW_LENGTH_MS: further apart is never one song.
WINDOW_MS = 5_000


def load_prepare():
    """catalogue-prepare.py's name keys and encodings (its module name has a dash)."""
    spec = importlib.util.spec_from_file_location("catalogue_prepare", HERE / "catalogue-prepare.py")
    mod = importlib.util.module_from_spec(spec)
    sys.modules["catalogue_prepare"] = mod
    spec.loader.exec_module(mod)
    return mod


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--catalogue", type=Path, required=True)
    ap.add_argument("--library", type=Path, required=True)
    a = ap.parse_args()
    cp = load_prepare()
    db = sqlite3.connect(f"file:{a.catalogue}?mode=ro", uri=True)
    schema = int(dict(db.execute("SELECT key, value FROM meta"))["schema_version"])
    enc = cp.isrc_encode if schema >= 2 else (lambda s: s.upper())
    dec = cp.isrc_decode if schema >= 2 else (lambda v: v)
    songs = [json.loads(line) for line in a.library.read_text().splitlines() if line.strip()]
    missing = [s for s in songs if not db.execute("SELECT 1 FROM track WHERE isrc = ?", [enc(s["isrc"])]).fetchone()]
    print(f"{len(songs)} library ISRCs, {len(missing)} not in {a.catalogue.name}", file=sys.stderr)
    for song in missing:
        keys = sorted({cp.artist_key(n) for n in song["artists"]})
        artists = [r[0] for r in db.execute(
            f"SELECT rowid FROM artist WHERE name_key IN ({','.join('?' * len(keys))})", keys)]
        cands = []
        if artists and song.get("duration_ms"):
            rows = db.execute(
                f"""SELECT DISTINCT t.rowid, t.name, al.name, t.isrc, t.duration_ms, t.popularity
                    FROM track_artist ta JOIN track t ON t.rowid = ta.track JOIN album al ON al.rowid = t.album
                    WHERE ta.artist IN ({','.join('?' * len(artists))}) AND t.duration_ms BETWEEN ? AND ?
                    ORDER BY t.popularity DESC, t.rowid""",
                [*artists, song["duration_ms"] - WINDOW_MS, song["duration_ms"] + WINDOW_MS],
            ).fetchall()
            for rowid, name, album, isrc, ms, pop in rows:
                credited = [r[0] for r in db.execute(
                    "SELECT a.name FROM track_artist ta JOIN artist a ON a.rowid = ta.artist WHERE ta.track = ? ORDER BY ta.position", [rowid])]
                cands.append({"title": name, "artists": credited, "albums": [album], "isrc": dec(isrc) if isrc is not None else None,
                              "duration_ms": ms, "popularity": pop})
        print(json.dumps({"library": song, "candidates": cands}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
