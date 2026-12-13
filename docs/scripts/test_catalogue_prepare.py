#!/usr/bin/env python3
"""Tests for catalogue-prepare.py (DISCOVERY.md §17, "Catalogue").

1. The Python name-key port gives the keys in the shared fixture that the Rust test
   (crates/chorus-domain/tests/it/name_key_fixture.rs) checks.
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
# 13 artists, 12 albums, 34 tracks; every table split into (up to) 3 parts like the real mirror.
# Tracks 31–34 have popularity 0 (the rescue's material, see RESCUE below).

ARTISTS = [
    # rowid, id, name, followers, popularity
    (i + 1, f"{i + 1:022d}" if i != 3 else "not-a-spotify-id", name, 1000 * (i + 1), 10 + i)
    for i, name in enumerate(
        ["The Beatles", "Sigur Rós", "R.E.M.", "King Gizzard & The Lizard Wizard", "米津玄師", "Beatles, The",
         "AC/DC", "Guns N' Roses", "Mötley Crüe", "Unused Artist", "ΣΊΣΥΦΟΣ", "t.A.T.u.", "Nova (UK), Live"]
    )
]
ALBUMS = [
    # rowid, id, name, album_type, upc, label, popularity, release_date, precision, total_tracks
    (i + 1, f"6rqhFgbbKwnb9MLmUQDhG{i + 1}", f"Album № {i + 1} (Deluxe)", "single" if i % 3 == 0 else "album",
     f"00{i + 1:010d}" if i != 4 else "N/A-UPC", f"Label {i % 2}", 20 + i,
     ("2010", "2011-03", f"20{10 + i}-01-02")[i % 3], ("year", "month", "day")[i % 3], 4)
    for i in range(9)
] + [
    # the rescue's albums: inside the window, inside it at month precision, just before it
    (10, "6rqhFgbbKwnb9MLmUQDh10", "Fresh Album", "album", "000000000010", "Label 0", 0, "2025-04-02", "day", 2),
    (11, "6rqhFgbbKwnb9MLmUQDh11", "Old Album", "album", "000000000011", "Label 1", 0, "2025-02-27", "day", 1),
    (12, "6rqhFgbbKwnb9MLmUQDh12", "Fresh Single", "single", "000000000012", "Label 1", 0, "2025-05", "month", 1),
]
# rowid, id, name, album_rowid, track_number, isrc, popularity(tracks table), disc, duration, explicit
TRACKS = []
for i in range(30):
    rowid = i + 1
    isrc = None if rowid == 7 else (f"usabc{rowid:07d}" if rowid % 3 == 0 else f"GBXYZ{rowid:07d}")
    TRACKS.append((rowid, f"7zzzzzzzzzzzzzzzzzzz{rowid:02d}"[-22:] if rowid != 3 else "0" * 21 + "1", f"Song {rowid}: Don’t Stop", 1 + i % 9, 1 + i % 4, isrc, (rowid * 7) % 40, 1, 180_000 + rowid, rowid % 2))
# Popularity 0: (rowid, album, credited artists in order). Artist popularity is 10 + (rowid - 1).
NEW = [
    (31, 10, [11]),  # artist 11 has popularity 20, album in the window: rescued
    (32, 10, [10]),  # artist 10 has popularity 19: not rescued
    (33, 11, [12]),  # artist 12 (21) but released before the window: not rescued
    (34, 12, [1, 13]),  # a new artist (13, popularity 22, a comma and brackets in its name) as the featured one: rescued
]
for rowid, album, _ in NEW:
    TRACKS.append((rowid, f"7zzzzzzzzzzzzzzzzzzz{rowid:02d}"[-22:], f"New {rowid}", album, 1, f"GBNEW{rowid:07d}", 0, 1, 200_000 + rowid, 0))
RESCUED = {31, 34}
RESCUE_SINCE = "2025-03"  # the miniature's fetched_at starts 2025-03-03
# tracks_ranking popularity: equal to the tracks table's except one disagreement (track 5: the
# ranking says 8, the tracks table says 35) to exercise the diagnostics.
RANK_POP = {t[0]: (8 if t[0] == 5 else t[6]) for t in TRACKS}
# track_artists rows in source order (NOT grouped by track): position = order of appearance.
TRACK_ARTISTS = []
for t in TRACKS[:30]:
    TRACK_ARTISTS.append((t[0], 1 + t[0] % 9))
for t in TRACKS[:30]:
    if t[0] % 4 == 0:
        TRACK_ARTISTS.append((t[0], 11 + t[0] % 2))  # a featured artist, listed later in the source
TRACK_ARTISTS += [(rowid, a) for rowid, _, artists in NEW for a in artists]
GENRES = [(1, "rock"), (1, "british invasion"), (2, "post-rock"), (3, "alternative rock"), (10, "never used"), (5, "j-pop"), (13, "nu-gaze")]
MIN_POP = 10

# ── extras ──
# Audio features for every track but 3 (and one null_response row), keyed by the Spotify id, in
# the audio_features table's own rowid order. Values with 3 significant digits, as Spotify's are.
FEATURES = [
    # track_id, null_response, danceability, energy, speechiness, acousticness, instrumentalness,
    # liveness, valence, loudness, tempo, key, mode, time_signature
    (t[1], int(t[0] == 4), 0.735, 0.00643, 0.0312, 0.992, round(1.23e-05 * t[0], 9), 0.349, 0.231, round(-15.858 + t[0], 3), round(88.325 + t[0], 3), t[0] % 12, t[0] % 2, 4)
    for t in reversed(TRACKS) if t[0] not in (2, 9, 17)
]
# track_files: languages, lyrics, titles, artist roles (one id unknown to the catalogue).
TRACK_FILES = [
    (t[1], '["en"]' if t[0] % 3 else ('[]' if t[0] % 2 else '["ja","en"]'), t[0] % 2, f"Song {t[0]}", "Remastered" if t[0] % 5 == 0 else "",
     json.dumps([{"id": ARTISTS[(t[0] % 9)][1], "name": "x", "role": "main_artist"}]
                + ([{"id": "unknown0000000000000x", "name": "y", "role": "featured_artist"}] if t[0] % 4 == 0 else [])))
    for t in TRACKS if t[0] != 11
]
# artist_albums: every album's own artist, an appears-on artist, and one duplicate pair.
ARTIST_ALBUMS = [(1 + a[0] % 12, a[0], 0, 0, 0) for a in ALBUMS] + [(12, a[0], 1, 1, None) for a in ALBUMS] + [(1 + ALBUMS[0][0] % 12, ALBUMS[0][0], 1, 0, 3)]
HEADS = {"ab67616d0000b273": 640, "ab67616d00001e02": 300, "ab67616d00004851": 64}
ALBUM_IMAGES = [(a[0], w, w, f"https://i.scdn.co/image/{h}{a[0]:024x}") for a in ALBUMS for h, w in HEADS.items()]
ALBUM_IMAGES += [(ALBUMS[1][0], 500, 500, "https://i.scdn.co/image/" + "e" * 40), (ALBUMS[2][0], 10, 10, "https://example.org/cover.jpg")]
ARTIST_IMAGES = [(a[0], 640, 640, f"https://i.scdn.co/image/{a[0]:040x}") for a in ARTISTS]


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
          [t + (1_741_000_000_000 + t[0],) for t in TRACKS])  # fetched 2025-03-03
    table(clean, "track_artists", {"track_rowid": i64, "artist_rowid": i64}, TRACK_ARTISTS)
    table(clean, "artist_genres", {"artist_rowid": i64, "genre": s}, GENRES, parts=2)
    f64 = pa.float64()
    table("spotify_clean_audio_features.sqlite3", "track_audio_features",
          {"track_id": s, "null_response": i64, "danceability": f64, "energy": f64, "speechiness": f64, "acousticness": f64,
           "instrumentalness": f64, "liveness": f64, "valence": f64, "loudness": f64, "tempo": f64, "key": i64, "mode": i64,
           "time_signature": i64}, FEATURES)
    table("spotify_clean_track_files.sqlite3", "track_files",
          {"track_id": s, "language_of_performance": s, "has_lyrics": i64, "original_title": s, "version_title": s, "artist_roles": s},
          TRACK_FILES)
    table(clean, "artist_albums", {"artist_rowid": i64, "album_rowid": i64, "is_appears_on": i64, "is_implicit_appears_on": i64,
                                   "index_in_album": i64}, ARTIST_ALBUMS)
    table(clean, "album_images", {"album_rowid": i64, "width": i64, "height": i64, "url": s}, ALBUM_IMAGES)
    table(clean, "artist_images", {"artist_rowid": i64, "width": i64, "height": i64, "url": s}, ARTIST_IMAGES, parts=1)
    # The real ranking's extra columns: the credited artists as "Name (popularity),…" and the
    # album's release date (what the rescue reads).
    ranking = sorted(TRACKS, key=lambda t: (-RANK_POP[t[0]], t[0]))
    album_date = {a[0]: a[7] for a in ALBUMS}
    pop_of = {a[0]: a[4] for a in ARTISTS}
    name_of = {a[0]: a[2] for a in ARTISTS}

    def credited(track: int) -> str:
        return ",".join(f"{name_of[a]} ({pop_of[a]})" for t, a in TRACK_ARTISTS if t == track)

    table("spotify_tracks_ranking.sqlite3", "tracks_ranking",
          {"track_rowid": i64, "track_name": s, "tracks_popularity": i64, "artists": s, "album_release_date": s},
          [(t[0], t[2], RANK_POP[t[0]], credited(t[0]), album_date[t[3]]) for t in ranking])
    (root / "manifest.json").write_text(json.dumps(manifest))


def expected(rescued: frozenset[int] = frozenset()) -> dict[str, list[tuple]]:
    """The catalogue the script must write, from the plain data above (plus `rescued` tracks)."""
    tier = sorted(t for t in TRACKS if RANK_POP[t[0]] >= MIN_POP or t[0] in rescued)
    tier_ids = {t[0] for t in tier}
    credits: dict[int, list[int]] = {}
    for track, artist in TRACK_ARTISTS:
        if track in tier_ids:
            credits.setdefault(track, []).append(artist)
    used_artists = {a for v in credits.values() for a in v}
    used_albums = {t[3] for t in tier}
    tk, ak = cp.text_key, cp.artist_key
    return {  # decoded values (the file stores schema 2's compact encodings; `decoded` undoes them)
        "track": [(t[0], t[1], t[5].upper() if t[5] else None, t[2], tk(t[2]), t[8], t[3], t[7], t[4], RANK_POP[t[0]], t[9]) for t in tier],
        "album": [(a[0], a[1], a[4], a[2], tk(a[2]), a[3], a[7], a[8], a[9], a[5], a[6]) for a in ALBUMS if a[0] in used_albums],
        "artist": [(a[0], a[1], a[2], ak(a[2]), a[4], a[3]) for a in ARTISTS if a[0] in used_artists],
        "track_artist": sorted((t, a, pos) for t, v in credits.items() for pos, a in enumerate(v)),
        "artist_genre": sorted(g for g in GENRES if g[0] in used_artists),
    }


PRECISION = {0: "year", 1: "month", 2: "day"}


def decoded(db: sqlite3.Connection, table: str) -> list[tuple]:
    """A catalogue table read back with schema 2's encodings undone (the inverse functions chorus
    will port to Rust in G-173)."""
    if table == "track":
        return [(r[0], cp.sp_id_decode(r[1]), cp.isrc_decode(r[2]), *r[3:]) for r in db.execute(
            "SELECT rowid, sp_id, isrc, name, name_key, duration_ms, album, disc, number, popularity, explicit FROM track ORDER BY 1")]
    if table == "album":
        def date(v, p):
            if not isinstance(v, int):
                return v
            y, m, d = v // 10000, v // 100 % 100, v % 100
            return f"{y:04d}" + (f"-{m:02d}" if p >= 1 else "") + (f"-{d:02d}" if p >= 2 else "")
        return [(r[0], cp.sp_id_decode(r[1]), cp.upc_decode(r[2]), r[3], r[4], r[5], date(r[6], r[7]), PRECISION[r[7]], r[8], r[9], r[10])
                for r in db.execute("""SELECT a.rowid, a.sp_id, a.upc, a.name, a.name_key, t.name, a.release_date, a.date_precision,
                                              a.total_tracks, l.name, a.popularity
                                       FROM album a JOIN album_type t ON t.code = a.type LEFT JOIN label l ON l.code = a.label ORDER BY 1""")]
    if table == "artist":
        return [(r[0], cp.sp_id_decode(r[1]), *r[2:]) for r in db.execute(
            "SELECT rowid, sp_id, name, name_key, popularity, followers FROM artist ORDER BY 1")]
    if table == "artist_genre":
        return db.execute("SELECT g.artist, n.name FROM artist_genre g JOIN genre n ON n.code = g.genre ORDER BY 1, 2").fetchall()
    return db.execute("SELECT track, artist, position FROM track_artist ORDER BY 1, 2").fetchall()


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

    def check_catalogue(self, db_path: Path, rescued: frozenset[int] = frozenset()) -> None:
        db = sqlite3.connect(db_path)
        want = expected(rescued)
        for table in COLUMNS:
            self.assertEqual(decoded(db, table), sorted(want[table], key=lambda r: (r[0], r[1])), table)
        # the encodings are really used, and odd shapes are kept verbatim and counted
        self.assertEqual(db.execute("SELECT typeof(sp_id) FROM track ORDER BY rowid LIMIT 1").fetchone()[0], "blob")
        self.assertEqual(db.execute("SELECT count(*) FROM track WHERE typeof(isrc) = 'integer'").fetchone()[0],
                         sum(1 for t in want["track"] if t[2]))
        meta = dict(db.execute("SELECT key, value FROM meta"))
        self.assertEqual(meta["schema_version"], "2")
        self.assertEqual(meta["check_verbatim_artist_sp_id"], str(sum(1 for a in want["artist"] if a[1] == "not-a-spotify-id")))
        self.assertEqual(meta["check_verbatim_album_upc"], str(sum(1 for a in want["album"] if a[2] == "N/A-UPC")))
        self.assertEqual(meta["tier_min_popularity"], str(MIN_POP))
        self.assertEqual(int(meta["count_track"]), len(want["track"]))
        self.assertEqual(meta["check_tracks_popular_not_ranked"], "1")  # track 5
        self.assertEqual(meta["count_rescued"], str(len(rescued)))
        self.assertEqual(meta["rescue_rule"], f"popularity 0, released >= {RESCUE_SINCE}, an artist with popularity >= 20" if rescued else "off")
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

    def test_extras_are_exact_and_cut_per_tier(self):
        res = self.prepare("x", "--extras", "--extras-tiers", f"{MIN_POP},30", "--image-head-min", "3", "--separate-extras")
        self.assertEqual(res.returncode, 0, res.stderr)
        want = expected()
        for tier in (MIN_POP, 30):
            tracks = {t[0] for t in TRACKS if RANK_POP[t[0]] >= tier}
            albums = {t[3] for t in TRACKS if t[0] in tracks}
            artists = {a for t, a in TRACK_ARTISTS if t in tracks}
            by_id = {t[1]: t[0] for t in TRACKS}
            stem = self.root / "x" / f"catalogue-pop{tier}"
            # features: exact integers, the null response and missing tracks absent
            db = sqlite3.connect(f"{stem}-features.db")
            got = {r[0]: r[1:] for r in db.execute("SELECT * FROM feature")}
            want_f = {by_id[f[0]]: f for f in FEATURES if f[1] == 0 and by_id[f[0]] in tracks}
            self.assertEqual(set(got), set(want_f))
            for track, f in want_f.items():
                self.assertEqual([v / 1e9 for v in got[track][:7]], list(f[2:9]))
                self.assertEqual((got[track][7] / 1e6, got[track][8] / 1e6), (f[9], f[10]))
                self.assertEqual(got[track][9:], f[11:])
            self.assertEqual(dict(db.execute("SELECT key, value FROM meta"))["inexact_values"], "0")
            # track info + roles (artist rowid when known, else the Spotify id)
            db = sqlite3.connect(f"{stem}-trackinfo.db")
            info = {r[0]: r[1:] for r in db.execute("SELECT * FROM track_info")}
            self.assertEqual(set(info), {by_id[f[0]] for f in TRACK_FILES} & tracks)
            for f in TRACK_FILES:
                t = by_id[f[0]]
                if t in tracks:
                    self.assertEqual(info[t], (",".join(json.loads(f[1])), f[2], f[3], f[4] or None))
            roles = db.execute("SELECT r.track, r.position, r.artist, r.sp_id, n.name FROM track_role r JOIN role n ON n.code = r.role").fetchall()
            for track, pos, artist, sp_id, role in roles:
                self.assertIn(track, tracks)
                if pos == 0:
                    self.assertEqual((role, sp_id), ("main_artist", None))
                    self.assertIsNotNone(artist)
                else:
                    self.assertEqual((role, artist, sp_id), ("featured_artist", None, "unknown0000000000000x"))
            # artist–album edges of the tier's albums, duplicates merged
            db = sqlite3.connect(f"{stem}-artist-albums.db")
            edges = {(r[0], r[1]) for r in db.execute("SELECT album, artist FROM artist_album")}
            self.assertEqual(edges, {(al, ar) for ar, al, *_ in ARTIST_ALBUMS if al in albums})
            # images: every source URL rebuilt exactly from the compact form
            db = sqlite3.connect(f"{stem}-images.db")
            rebuilt = set(db.execute(
                """SELECT i.kind, i.owner, 'https://i.scdn.co/image/' || h.head || lower(hex(i.id)), h.width
                   FROM image i JOIN image_head h ON (i.heads >> h.code) & 1
                   UNION ALL SELECT kind, owner, 'https://i.scdn.co/image/' || lower(hex(hash)), width FROM image_raw
                   UNION ALL SELECT kind, owner, url, width FROM image_url"""))
            source = {(0, a, u, w) for a, w, _, u in ALBUM_IMAGES if a in albums} | {(1, a, u, w) for a, w, _, u in ARTIST_IMAGES if a in artists}
            self.assertEqual(rebuilt, source)
            self.assertGreater(db.execute("SELECT count(*) FROM image").fetchone()[0], 0)  # the dictionary was used
            db.close()
        self.assertLess(len({t for t in TRACKS if RANK_POP[t[0]] >= 30}), len(want["track"]))  # the cut is a real subset

    def test_extras_merge_into_the_catalogue(self):
        # default output names (no --out) so each tier's catalogue is found next to the extras
        args = ("--min-popularity", str(MIN_POP), "--base", str(self.data), "--work", str(self.root / "m"),
                "--workers", "2", "--min-free-gb", "0", "--image-head-min", "3")
        self.assertEqual(run(*args).returncode, 0)
        res = run(*args, "--extras")
        self.assertEqual(res.returncode, 0, res.stderr)
        (cat,) = (self.root / "m").glob("catalogue-*-pop10.db")
        self.assertEqual(sorted(p.name for p in (self.root / "m").glob("*.db")), [cat.name])  # extras files gone
        db = sqlite3.connect(cat)
        names = {r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}
        self.assertTrue({"track", "feature", "track_info", "track_role", "artist_album", "image", "image_head"} <= names)
        meta = dict(db.execute("SELECT key, value FROM meta"))
        self.assertEqual(meta["extras"], "features,trackinfo,artist-albums,images")
        self.assertEqual(meta["features.inexact_values"], "0")
        self.assertEqual(db.execute("PRAGMA integrity_check").fetchone()[0], "ok")
        db.close()
        again = run(*args, "--extras")  # a rerun neither re-merges nor fails
        self.assertEqual(again.returncode, 0, again.stderr)
        self.assertIn("already holds the extras", again.stderr)

    def test_encodings_round_trip(self):
        for sp in ("6rqhFgbbKwnb9MLmUQDhG6", "0000000000000000000000", "7zzzzzzzzzzzzzzzzzzzzz"[:22]):
            enc = cp.sp_id_encode(sp)
            self.assertEqual((type(enc), len(enc), cp.sp_id_decode(enc)), (bytes, 16, sp))
        self.assertEqual(cp.sp_id_encode("zzzzzzzzzzzzzzzzzzzzzz"), "zzzzzzzzzzzzzzzzzzzzzz")  # ≥ 2^128: verbatim
        for isrc in ("USRC17607839", "GBAYK1200121", "000000000000", "ZZZZZZZZZZZZ"):
            self.assertEqual(cp.isrc_decode(cp.isrc_encode(isrc.lower())), isrc)
        self.assertEqual(cp.isrc_encode("US-RC1-76-07839"), "US-RC1-76-07839")
        self.assertLess(cp.isrc_encode("ZZZZZZZZZZZZ"), 1 << 63)  # fits SQLite's 64-bit integers
        for upc in ("0094638246824", "5", "00000000000000000"):
            self.assertEqual(cp.upc_decode(cp.upc_encode(upc)), upc)
        self.assertEqual((cp.date_encode("1969-10-10"), cp.date_encode("1978"), cp.date_encode("0000"), cp.date_encode("n/a")),
                         (19691010, 19780000, 0, "n/a"))

    def test_extras_below_the_staged_tier_are_refused(self):
        res = self.prepare("y", "--extras", "--extras-tiers", "5")
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("never downloaded", res.stderr)

    def rescue_run(self, work: str, *extra: str) -> subprocess.CompletedProcess:
        # default output names (no --out) so the extras merge into the catalogue
        return run("--min-popularity", str(MIN_POP), "--base", str(self.data), "--work", str(self.root / work),
                   "--workers", "2", "--min-free-gb", "0", "--image-head-min", "3", *extra)

    def merged_summary(self, work: str) -> dict:
        """What a rescued catalogue holds: the tier check, then the extras' owners."""
        (cat,) = (self.root / work).glob("catalogue-*-pop10.db")
        self.check_catalogue(cat, frozenset(RESCUED))
        db = sqlite3.connect(cat)
        out = {
            "feature": {r[0] for r in db.execute("SELECT track FROM feature")},
            "track_info": {r[0] for r in db.execute("SELECT track FROM track_info")},
            "artist_album": {r[0] for r in db.execute("SELECT album FROM artist_album")},
            "album_images": {r[0] for r in db.execute("SELECT owner FROM image WHERE kind = 0 UNION SELECT owner FROM image_raw WHERE kind = 0")},
            "artist_images": {r[0] for r in db.execute("SELECT owner FROM image WHERE kind = 1 UNION SELECT owner FROM image_raw WHERE kind = 1")},
        }
        db.close()
        return out

    def test_rescue_keeps_new_releases_by_known_artists(self):
        res = self.rescue_run("q", "--rescue", "--extras")
        self.assertEqual(res.returncode, 0, res.stderr)
        # the footer statistics skip the ranking parts that can't hold popularity-0 rows
        self.assertRegex(res.stderr, r"stage=rescue rule: popularity 0, released ≥ 2025-03, an artist with popularity ≥ 20; 1 of \d+ ranking parts")
        self.assertIn("stage=rescue 2 tracks rescued", res.stderr)
        got = self.merged_summary("q")
        self.assertTrue(RESCUED <= got["feature"] and RESCUED <= got["track_info"], "the rescued tracks have their extras")
        self.assertTrue({10, 12} <= got["artist_album"] and {10, 12} <= got["album_images"])
        self.assertIn(13, got["artist_images"])
        self.assertIn("stage=rescue_extras 0 tracks, 0 albums, 0 artists", res.stderr)  # a fresh run covers them in one round

    def test_rescue_on_a_staging_that_predates_it(self):
        """The home server's path: tier and extras staged without the rescue, the catalogue moved
        aside, then a rerun with the rescue fetches only what is new and gives the fresh result."""
        self.assertEqual(self.rescue_run("o", "--no-rescue", "--extras").returncode, 0)
        for cat in (self.root / "o").glob("catalogue-*.db"):
            cat.unlink()
        res = self.rescue_run("o", "--rescue", "--extras")
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn("stage=rescue_extras 2 tracks, 2 albums, 1 artists to cover", res.stderr)
        self.assertIn("stage=rescue_features", res.stderr)
        self.assertEqual(self.rescue_run("f", "--rescue", "--extras").returncode, 0)
        self.assertEqual(self.merged_summary("o"), self.merged_summary("f"))

    def test_a_rescued_staging_cant_change_its_rule(self):
        self.assertEqual(self.prepare("z", "--rescue").returncode, 0)
        for args, msg in ((("--rescue", "--rescue-since", "2025-01"), "was rescued with"), (("--no-rescue",), "holds rescued rows")):
            (self.root / "z" / "catalogue.db").unlink(missing_ok=True)
            res = self.prepare("z", *args)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn(msg, res.stderr)

    def test_coverage_counts_isrcs_case_insensitively(self):
        self.assertEqual(self.prepare("c").returncode, 0)
        lst = self.root / "isrcs.txt"
        tier = [t for t in TRACKS if RANK_POP[t[0]] >= MIN_POP and t[5]]
        lst.write_text(f"{tier[0][5].lower()}\n{tier[1][5]}\nNOPE00000001\n")
        res = cp.coverage(self.root / "c" / "catalogue.db", lst)
        self.assertEqual((res["isrcs"], res["covered"]), (3, 2))


if __name__ == "__main__":
    unittest.main(verbosity=2)
