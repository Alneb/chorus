#!/usr/bin/env python3
"""Tests for catalogue-prepare.py (DISCOVERY.md §17, "Catalogue").

1. The Python name-key port gives the keys in the shared fixture that the Rust test
   (crates/chorus-domain/tests/name_key_fixture.rs) checks.
2. On a generated 3-part miniature of the dataset (same layout and manifest shape as the Hugging
   Face mirror), the script gives exactly the expected catalogue.db: rows, keys, credit order,
   genres, FTS, meta. The expectation is computed here from the generator's plain Python data,
   independently of the script's DuckDB queries.
3. Resume: a run stopped after a few parts, then rerun, gives the same file.
4. A staging file prepared with another --parts limit is refused (a tier's staging file is its own,
   `stage-pop<N>.duckdb`, so two tiers can share one work dir).

Run: `python3 docs/scripts/test_catalogue_prepare.py` (needs duckdb, pyarrow, regex).
"""

from __future__ import annotations

import importlib.util
import json
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import pyarrow as pa
import pyarrow.parquet as pq

HERE = Path(__file__).resolve().parent
SCRIPT = HERE / "catalogue-prepare.py"
FIXTURE = HERE.parent.parent / "crates/chorus-domain/tests/fixtures/name-keys.jsonl"


def load_script():
    spec = importlib.util.spec_from_file_location("catalogue_prepare", SCRIPT)
    mod = importlib.util.module_from_spec(spec)
    sys.modules["catalogue_prepare"] = mod  # dataclasses look their module up by name
    spec.loader.exec_module(mod)
    return mod


cp = load_script()

# ── the miniature dataset ───────────────────────────────────────────────────────────────────────
# 12 artists, 9 albums, 30 tracks; every table split into (up to) 3 parts like the real mirror.

ARTISTS = [
    # rowid, id, name, followers, popularity
    (i + 1, f"ar{i + 1:020d}", name, 1000 * (i + 1), 10 + i)
    for i, name in enumerate(
        ["The Beatles", "Sigur Rós", "R.E.M.", "King Gizzard & The Lizard Wizard", "米津玄師", "Beatles, The",
         "AC/DC", "Guns N' Roses", "Mötley Crüe", "Unused Artist", "ΣΊΣΥΦΟΣ", "t.A.T.u."]
    )
]
ALBUMS = [
    # rowid, id, name, album_type, upc, label, popularity, release_date, precision, total_tracks
    (i + 1, f"al{i + 1:020d}", f"Album № {i + 1} (Deluxe)", "album", f"00{i + 1:010d}", f"Label {i % 2}", 20 + i, f"20{10 + i}-01-02", "day", 4)
    for i in range(9)
]
# rowid, id, name, album_rowid, track_number, isrc, popularity(tracks table), disc, duration, explicit
TRACKS = []
for i in range(30):
    rowid = i + 1
    isrc = None if rowid == 7 else (f"usabc{rowid:07d}" if rowid % 3 == 0 else f"GBXYZ{rowid:07d}")
    TRACKS.append((rowid, f"tr{rowid:020d}", f"Song {rowid}: Don’t Stop", 1 + i % 9, 1 + i % 4, isrc, (rowid * 7) % 40, 1, 180_000 + rowid, rowid % 2))
# tracks_ranking popularity: equal to the tracks table's except one disagreement (track 5: the
# ranking says 8, the tracks table says 35) to exercise the diagnostics.
RANK_POP = {t[0]: (8 if t[0] == 5 else t[6]) for t in TRACKS}
# track_artists rows in source order (NOT grouped by track): position = order of appearance.
TRACK_ARTISTS = []
for t in TRACKS:
    TRACK_ARTISTS.append((t[0], 1 + t[0] % 9))
for t in TRACKS:
    if t[0] % 4 == 0:
        TRACK_ARTISTS.append((t[0], 11 + t[0] % 2))  # a featured artist, listed later in the source
GENRES = [(1, "rock"), (1, "british invasion"), (2, "post-rock"), (3, "alternative rock"), (10, "never used"), (5, "j-pop")]
MIN_POP = 10


def write_dataset(root: Path) -> None:
    """Parquet parts + manifest.json in the mirror's layout."""
    manifest = {"status": "complete", "databases": {}}

    def table(db: str, name: str, columns: dict[str, pa.DataType], rows: list[tuple], parts: int = 3) -> None:
        folder = root / db.removesuffix(".sqlite3") / name
        folder.mkdir(parents=True)
        entries = []
        size = -(-len(rows) // parts)
        first = 1
        for index in range(parts):
            chunk = rows[index * size:(index + 1) * size]
            if not chunk:
                break
            cols = {"__sqlite_rowid": pa.array(range(first, first + len(chunk)), pa.int64())}
            for j, (col, typ) in enumerate(columns.items()):
                cols[col] = pa.array([r[j] for r in chunk], typ)
            fname = f"part-{index:06d}.parquet"
            pq.write_table(pa.table(cols), folder / fname, compression="zstd")
            entries.append({"part": fname, "index": index, "rows": len(chunk), "first_sqlite_rowid": first,
                            "last_sqlite_rowid": first + len(chunk) - 1, "bytes": (folder / fname).stat().st_size})
            first += len(chunk)
        manifest["databases"].setdefault(db, {"tables": {}})["tables"][name] = {"parts": entries}

    i64, s = pa.int64(), pa.string()
    clean = "spotify_clean.sqlite3"
    table(clean, "artists", {"rowid": i64, "id": s, "name": s, "followers_total": i64, "popularity": i64}, ARTISTS)
    table(clean, "albums", {"rowid": i64, "id": s, "name": s, "album_type": s, "external_id_upc": s, "label": s,
                            "popularity": i64, "release_date": s, "release_date_precision": s, "total_tracks": i64}, ALBUMS)
    table(clean, "tracks", {"rowid": i64, "id": s, "name": s, "album_rowid": i64, "track_number": i64, "external_id_isrc": s,
                            "popularity": i64, "disc_number": i64, "duration_ms": i64, "explicit": i64, "fetched_at": i64},
          [t + (1_750_000_000_000 + t[0],) for t in TRACKS])
    table(clean, "track_artists", {"track_rowid": i64, "artist_rowid": i64}, TRACK_ARTISTS)
    table(clean, "artist_genres", {"artist_rowid": i64, "genre": s}, GENRES, parts=2)
    ranking = sorted(TRACKS, key=lambda t: (-RANK_POP[t[0]], t[0]))
    table("spotify_tracks_ranking.sqlite3", "tracks_ranking", {"track_rowid": i64, "track_name": s, "tracks_popularity": i64},
          [(t[0], t[2], RANK_POP[t[0]]) for t in ranking])
    (root / "manifest.json").write_text(json.dumps(manifest))


def expected() -> dict[str, list[tuple]]:
    """The catalogue the script must write, from the plain data above."""
    tier = sorted(t for t in TRACKS if RANK_POP[t[0]] >= MIN_POP)
    tier_ids = {t[0] for t in tier}
    credits: dict[int, list[int]] = {}
    for track, artist in TRACK_ARTISTS:
        if track in tier_ids:
            credits.setdefault(track, []).append(artist)
    used_artists = {a for v in credits.values() for a in v}
    used_albums = {t[3] for t in tier}
    tk, ak = cp.text_key, cp.artist_key
    return {
        "track": [(t[0], t[1], t[5].upper() if t[5] else None, t[2], tk(t[2]), t[8], t[3], t[7], t[4], RANK_POP[t[0]], t[9]) for t in tier],
        "album": [(a[0], a[1], a[4], a[2], tk(a[2]), a[3], a[7], a[8], a[9], a[5], a[6]) for a in ALBUMS if a[0] in used_albums],
        "artist": [(a[0], a[1], a[2], ak(a[2]), a[4], a[3]) for a in ARTISTS if a[0] in used_artists],
        "track_artist": sorted((t, a, pos) for t, v in credits.items() for pos, a in enumerate(v)),
        "artist_genre": sorted(g for g in GENRES if g[0] in used_artists),
    }


COLUMNS = {
    "track": "rowid, sp_id, isrc, name, name_key, duration_ms, album, disc, number, popularity, explicit",
    "album": "rowid, sp_id, upc, name, name_key, type, release_date, date_precision, total_tracks, label, popularity",
    "artist": "rowid, sp_id, name, name_key, popularity, followers",
    "track_artist": "track, artist, position",
    "artist_genre": "artist, genre",
}


def run(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run([sys.executable, "-I", str(SCRIPT), *args], capture_output=True, text=True, timeout=300)


class NameKeyFixture(unittest.TestCase):
    def test_python_port_matches_the_rust_fixture(self):
        cases, _ = cp.check_key_fixture(FIXTURE)
        self.assertGreaterEqual(cases, 200)

    def test_a_wrong_key_fails_loudly(self):
        with tempfile.TemporaryDirectory() as d:
            bad = Path(d) / "bad.jsonl"
            bad.write_text(json.dumps({"input": "R.E.M.", "text": "r e m", "artist": "rem"}) + "\n")
            with self.assertRaises(SystemExit):
                cp.check_key_fixture(bad)


class Miniature(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.data = self.root / "dataset"
        write_dataset(self.data)

    def tearDown(self):
        self.tmp.cleanup()

    def prepare(self, work: str, *extra: str) -> subprocess.CompletedProcess:
        return run("--min-popularity", str(MIN_POP), "--base", str(self.data), "--work", str(self.root / work),
                   "--out", str(self.root / work / "catalogue.db"), "--workers", "2", "--min-free-gb", "0", *extra)

    def check_catalogue(self, db_path: Path) -> None:
        db = sqlite3.connect(db_path)
        want = expected()
        for table, cols in COLUMNS.items():
            got = db.execute(f"SELECT {cols} FROM {table} ORDER BY 1, 2").fetchall()
            self.assertEqual(got, sorted(want[table], key=lambda r: (r[0], r[1])), table)
        meta = dict(db.execute("SELECT key, value FROM meta"))
        self.assertEqual(meta["schema_version"], "1")
        self.assertEqual(meta["tier_min_popularity"], str(MIN_POP))
        self.assertEqual(int(meta["count_track"]), len(want["track"]))
        self.assertEqual(meta["check_tracks_popular_not_ranked"], "1")  # track 5
        self.assertEqual(meta["check_tracks_without_artist"], "0")
        # FTS: the main artist's key finds its tracks; the featured artist is not the main one.
        beatles = {r[0] for r in db.execute("SELECT rowid FROM track_fts WHERE track_fts MATCH 'artist:beatles'")}
        self.assertEqual(beatles, {t for t, a, pos in want["track_artist"] if a in (1, 6) and pos == 0})
        self.assertEqual(db.execute("PRAGMA integrity_check").fetchone()[0], "ok")
        db.close()

    def test_full_run_gives_the_expected_catalogue(self):
        res = self.prepare("w")
        self.assertEqual(res.returncode, 0, res.stderr)
        for stage in ("fixture", "manifest", "ranking", "tracks", "albums", "credits", "artists", "genres", "build"):
            self.assertIn(f"stage={stage}", res.stderr)  # every stage narrates itself
        self.check_catalogue(self.root / "w" / "catalogue.db")

    def test_resume_after_a_stop(self):
        first = self.prepare("r", "--stop-after-parts", "4")
        self.assertEqual(first.returncode, 3, first.stderr)  # a clean stop, not a crash
        self.assertFalse((self.root / "r" / "catalogue.db").exists())
        second = self.prepare("r")
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertIn("already done", second.stderr)
        self.check_catalogue(self.root / "r" / "catalogue.db")

    def test_a_staging_file_from_another_run_shape_is_refused(self):
        self.assertEqual(self.prepare("t", "--stop-after-parts", "1").returncode, 3)
        res = self.prepare("t", "--parts", "1")
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("was staged with", res.stderr)

    def test_coverage_counts_isrcs_case_insensitively(self):
        self.assertEqual(self.prepare("c").returncode, 0)
        lst = self.root / "isrcs.txt"
        tier = [t for t in TRACKS if RANK_POP[t[0]] >= MIN_POP and t[5]]
        lst.write_text(f"{tier[0][5].lower()}\n{tier[1][5]}\nNOPE00000001\n")
        res = cp.coverage(self.root / "c" / "catalogue.db", lst)
        self.assertEqual((res["isrcs"], res["covered"]), (3, 2))


if __name__ == "__main__":
    unittest.main(verbosity=2)
