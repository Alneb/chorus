#!/usr/bin/env python3
"""Lookup latency of a prepared catalogue (schema 2), read-only: the numbers behind research/17 §3.

    python3 catalogue-bench.py --catalogue catalogue-…-pop1.db --queries lib-queries.json [--passes 2]

`--queries` is a JSON list of {"title", "artist", "isrc"} (the library's own recordings: what the
linking pass and a scrobble lookup ask). Measured:

- **seeks:** by ISRC, Spotify id, UPC + the album's track list;
- **text strategies** for (title, artist), each a way to get candidate tracks that a ranker
  (chorus-search, later the general metadata API) then scores. For each: p50 / p95 / max latency,
  candidates returned, and recall = how often the recording's own track (same ISRC) is among them.
  - `fts_rank`: FTS5 `title AND artist`, `ORDER BY rank` (bm25), ≤ 200 — the design's first idea;
  - `fts_plain`: the same match without `ORDER BY rank` (FTS order = rowid), ≤ 200;
  - `artist_first`: the artist's name key → its rowids (index) → their tracks (index) whose title
    key contains every title word; no FTS at all;
  - `combined`: `artist_first` when the artist is known and not huge, else `fts_plain`.

Each pass runs every query once; pass 1 is cold-ish (whatever the page cache holds), later passes
warm. Nothing is written.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import sqlite3
import statistics
import sys
import time
from pathlib import Path
from typing import Callable

HERE = Path(__file__).resolve().parent
LIMIT = 200  # candidates handed to the ranker
# An artist with more credited tracks than this goes to FTS instead (a scan of its tracks would
# cost more than the FTS intersection). Measured: research/17 §3.
ARTIST_SCAN_MAX = 20_000


def load_prepare():
    spec = importlib.util.spec_from_file_location("catalogue_prepare", HERE / "catalogue-prepare.py")
    mod = importlib.util.module_from_spec(spec)
    sys.modules["catalogue_prepare"] = mod
    spec.loader.exec_module(mod)
    return mod


cp = load_prepare()


def fts_terms(key: str) -> str:
    return " ".join('"' + w.replace('"', "") + '"' for w in key.split() if w)


def fts_match(title: str, artist: str) -> str | None:
    tk, ak = cp.text_key(title), cp.artist_key(artist)
    if not tk or not ak:
        return None
    return f"title: ({fts_terms(tk)}) AND artist: ({fts_terms(ak)})"


class Strategies:
    def __init__(self, db: sqlite3.Connection):
        self.db = db

    def fts_rank(self, title: str, artist: str) -> list[int]:
        m = fts_match(title, artist)
        return [] if m is None else [r[0] for r in self.db.execute(
            "SELECT rowid FROM track_fts WHERE track_fts MATCH ? ORDER BY rank LIMIT ?", [m, LIMIT])]

    def fts_plain(self, title: str, artist: str) -> list[int]:
        m = fts_match(title, artist)
        return [] if m is None else [r[0] for r in self.db.execute(
            "SELECT rowid FROM track_fts WHERE track_fts MATCH ? LIMIT ?", [m, LIMIT])]

    def artist_tracks(self, artist: str) -> tuple[list[int], int]:
        """The artist rowids for a name key, and how many tracks credit them."""
        ids = [r[0] for r in self.db.execute("SELECT rowid FROM artist WHERE name_key = ?", [cp.artist_key(artist)])]
        if not ids:
            return [], 0
        n = self.db.execute(
            f"SELECT count(*) FROM track_artist WHERE artist IN ({','.join('?' * len(ids))})", ids).fetchone()[0]
        return ids, n

    def artist_first(self, title: str, artist: str, ids: list[int] | None = None) -> list[int]:
        if ids is None:
            ids, _ = self.artist_tracks(artist)
        words = (cp.text_key(title) or "").split()
        if not ids or not words:
            return []
        # Every title word as a whole word of the track's key (instr on space-padded keys).
        cond = " AND ".join("instr(' ' || t.name_key || ' ', ?) > 0" for _ in words)
        rows = self.db.execute(
            f"""SELECT DISTINCT t.rowid FROM track_artist ta JOIN track t ON t.rowid = ta.track
                WHERE ta.artist IN ({','.join('?' * len(ids))}) AND {cond}
                ORDER BY t.popularity DESC LIMIT ?""",
            [*ids, *(f" {w} " for w in words), LIMIT])
        return [r[0] for r in rows]

    def combined(self, title: str, artist: str) -> list[int]:
        ids, n = self.artist_tracks(artist)
        if ids and n <= ARTIST_SCAN_MAX:
            return self.artist_first(title, artist, ids)
        return self.fts_plain(title, artist)


def pct(xs: list[float]) -> str:
    xs = sorted(xs)
    return f"p50 {statistics.median(xs) * 1e3:.2f} ms, p95 {xs[int(len(xs) * .95)] * 1e3:.2f} ms, max {xs[-1] * 1e3:.1f} ms"


def timed(fn: Callable, *args) -> tuple[float, object]:
    t = time.perf_counter()
    out = fn(*args)
    return time.perf_counter() - t, out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--catalogue", type=Path, required=True)
    ap.add_argument("--queries", type=Path, required=True)
    ap.add_argument("--passes", type=int, default=2)
    ap.add_argument("--only", help="comma-separated strategy names")
    a = ap.parse_args()
    db = sqlite3.connect(f"file:{a.catalogue}?mode=ro", uri=True)
    meta = dict(db.execute("SELECT key, value FROM meta"))
    if meta.get("schema_version") != "2":
        raise SystemExit(f"{a.catalogue.name}: schema {meta.get('schema_version')}, this bench reads schema 2")
    qs = json.loads(a.queries.read_text())
    st = Strategies(db)
    names = a.only.split(",") if a.only else ["fts_rank", "fts_plain", "artist_first", "combined"]
    print(f"{a.catalogue.name}: {meta.get('count_track')} tracks, {len(qs)} queries")
    for p in range(1, a.passes + 1):
        isrcs = [q["isrc"] for q in qs if q["isrc"]]
        res = [timed(lambda i: db.execute("SELECT rowid, sp_id, album FROM track WHERE isrc = ?", [cp.isrc_encode(i)]).fetchall(), i) for i in isrcs]
        print(f"pass {p} isrc: {len(isrcs)} lookups, {sum(bool(r) for _, r in res)} hit; {pct([t for t, _ in res])}")
        if p == 1:
            ids = [r[0] for r in db.execute("SELECT sp_id FROM track WHERE rowid IN (SELECT rowid FROM track ORDER BY random() LIMIT 300)")]
            upcs = [r[0] for r in db.execute("SELECT upc FROM album WHERE rowid IN (SELECT rowid FROM album ORDER BY random() LIMIT 300) AND upc IS NOT NULL")]
        print(f"pass {p} sp_id:", pct([timed(lambda x: db.execute("SELECT rowid FROM track WHERE sp_id = ?", [x]).fetchall(), x)[0] for x in ids]))
        print(f"pass {p} upc + track list:", pct([timed(lambda x: db.execute(
            "SELECT t.rowid, t.number FROM album a JOIN track t ON t.album = a.rowid WHERE a.upc = ?", [x]).fetchall(), x)[0] for x in upcs]))
        own = {q["isrc"]: {r[0] for r in db.execute("SELECT rowid FROM track WHERE isrc = ?", [cp.isrc_encode(q["isrc"])])}
               for q in qs if q["isrc"]}
        for name in names:
            fn = getattr(st, name)
            ts, counts, found, asked = [], [], 0, 0
            for q in qs:
                dt_, rows = timed(fn, q["title"], q["artist"])
                ts.append(dt_)
                counts.append(len(rows))
                if q["isrc"] and own.get(q["isrc"]):
                    asked += 1
                    found += bool(own[q["isrc"]] & set(rows))
            print(f"pass {p} {name}: {pct(ts)}; median candidates {statistics.median(counts)}, "
                  f"none for {sum(c == 0 for c in counts)}; own track found {found}/{asked}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
