#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["duckdb>=1.1", "pyarrow>=18", "regex"]
# ///
"""Prepare chorus's catalogue.db from the Spotify metadata Parquet mirror (G-172, B6 first half).

A one-off, admin-run script (docs/design/DISCOVERY.md §8). It reads the Hugging Face mirror
`alpha31476/spotify-metadata-parquet` **column by column over HTTP range requests**
(DuckDB httpfs), keeps only the rows of one popularity tier, and writes ONE SQLite file with
chorus's catalogue schema (version 1), name keys computed exactly like `chorus_domain::key`, and
its indexes built. chorus then imports that file as-is (`chorusd catalogue import`); this script
never touches chorus.db.

Why range reads and not whole-part downloads: the Parquet parts have one row group each and no
page index, so a reader can't skip rows, but it CAN skip columns. The tracks table's biggest
column (`preview_url`) is useless to chorus, so reading only the needed column chunks halves the
download (≈ 6.5 GB instead of ≈ 14 GB of tracks parts for the popularity ≥ 1 tier) and nothing
large ever sits on disk: each part's chunks are filtered in memory and only the kept rows are
appended to a local staging DuckDB file.

Stages (each logs a named line; each part is one transaction, so a crash or Ctrl-C loses at most
the parts in flight and a rerun with the same --work resumes where it stopped):

  fixture   check the Python name-key port against the fixture the Rust tests check
  manifest  fetch manifest.json (row ranges per part) at a pinned dataset revision
  ranking   tracks_ranking is sorted by popularity (descending): read parts from 0 until the first
            row below the tier; their track rowids + names define the tier
  tracks    every tracks part, 9 small columns; keep the tier's rows
  albums    the albums the kept tracks point at (parts chosen by their rowid ranges)
  credits   every track_artists part; keep the tier's tracks' rows (artist order = source order)
  artists   the credited artists (parts chosen by rowid range)
  genres    those artists' genres
  rescue    (tier 1 by default) the popularity-0 tracks released inside the scrape window by an
            artist with popularity ≥ 20 (the owner, 2026-12-11): Spotify's popularity lags, so a
            new album by a known artist still reads 0 when it was scraped. The ranking parts that
            can hold such rows are picked from their Parquet footer statistics (popularity min,
            release-date max), then the same tracks → albums → credits → artists → genres chain
            runs for the rescued rows only (stage names prefixed `rescue_`)
  build     the SQLite file: rows + name keys (multiprocess) + FTS5 + indexes + meta, written to
            <out>.partial and renamed only when complete
  coverage  optional (--isrc-list): how many of a library's ISRCs the file covers

Requirements: Python ≥ 3.11, `pip install duckdb pyarrow regex` (no system installs needed).
`regex` gives the Unicode properties the Rust key uses (Alphabetic, N, M), which `re` lacks.
"""

from __future__ import annotations

import argparse
import bisect
import collections
import dataclasses
import datetime as dt
import enum
import hashlib
import json
import logging
import multiprocessing
import os
import shutil
import signal
import sqlite3
import sys
import threading
import time
import unicodedata
import urllib.request
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from pathlib import Path
from typing import Callable, Iterable, Iterator, Sequence

import regex  # third-party: Unicode property classes (\p{Alphabetic}); `re` has none

SCRIPT_VERSION = "2.1.0"  # 2.1: the rescue of new popularity-0 releases
SCHEMA_VERSION = 2  # 2: compact encodings (see ENCODINGS); 1: plain text ids
DATASET = "alpha31476/spotify-metadata-parquet"
# The dataset revision that was measured. A new
# revision may re-part the tables; pinning keeps reruns and resumes consistent (--revision main to
# follow the head).
DEFAULT_REVISION = "4c86e30f0be01ded0983887a883dd585df671152"

log = logging.getLogger("catalogue")


# ─────────────────────────────────────────────────────────────────────────────────────────────────
# Name keys: an exact port of crates/chorus-domain/src/key.rs. Keep the two in lockstep: the
# fixture crates/chorus-domain/tests/fixtures/name-keys.jsonl is checked by a Rust test and by
# this script at start-up (stage `fixture`), so a drift fails loudly instead of silently producing
# keys chorus can't match.
# ─────────────────────────────────────────────────────────────────────────────────────────────────


class KeyKind(enum.Enum):
    ARTIST = "artist"  # also drops a leading "the" / trailing ", The"
    TEXT = "text"  # titles, albums, labels, free text


# key.rs `is_apostrophe`: deleted wherever they appear (they neither join nor split words and never
# touch the "after a dot" state), so removing them up front is equivalent to the Rust loop.
_APOSTROPHES = dict.fromkeys(map(ord, "'‘’ʼ´`"))

# One token of the Rust char loop, after apostrophes are gone:
#   word  — Rust's `is_alphanumeric` (= \p{Alphabetic} or \p{N}, checked BEFORE marks, so an
#           alphabetic mark such as a Devanagari vowel sign can start a word) then any run of
#           alphanumerics or combining marks (\p{M}, unicode-normalization's `is_combining_mark`);
#   amp   — "&", its own word "and";
#   sep   — anything else, including orphan marks (a mark with no word before it is dropped and
#           does not end the separator run). A "." inside it marks the next word as after a dot.
_TOKEN = regex.compile(r"([\p{Alphabetic}\p{N}][\p{Alphabetic}\p{N}\p{M}]*)|(&)|([^\p{Alphabetic}\p{N}&]+)")
_MARK = regex.compile(r"\p{M}")


def _fold(s: str) -> str:
    """NFKC, full case fold, NFKC (key.rs step 1, the NFKC_Casefold recipe)."""
    return unicodedata.normalize("NFKC", unicodedata.normalize("NFKC", s).casefold())


def _words(s: str) -> list[str]:
    folded = _fold(s).translate(_APOSTROPHES)
    # (text, after_dot) pairs, then key.rs `merge_initials`.
    words: list[tuple[str, bool]] = []
    gap_has_dot = False
    for word, amp, sep in _TOKEN.findall(folded):
        if word:
            words.append((word, gap_has_dot))
            gap_has_dot = False
        elif amp:
            words.append(("and", False))  # Rust leaves the dot state untouched here
        elif "." in sep:
            gap_has_dot = True
    out: list[str] = []
    last_single = False
    for text, after_dot in words:
        # "single letter" ignores marks (key.rs counts non-mark chars): "é" spelled e + U+0301 is one
        single = len(text) == 1 or len(_MARK.sub("", text)) == 1
        if single and after_dot and last_single and out:
            out[-1] += text  # "r.e.m" → "rem"
            continue
        last_single = single
        out.append(text)
    return out


def _signs(s: str) -> str:
    """key.rs `signs`: an artist's name without a letter or a number is its own key."""
    # Rust's white space among the control characters; `str.split` takes a few more for it.
    shown = (c for c in _fold(s) if unicodedata.category(c) != "Cc" or c in "\t\n\v\f\r\x85")
    return " ".join("".join(shown).split())


def name_key(s: str, kind: KeyKind) -> str:
    """`NameKey::new(s, kind)` from key.rs, as a str."""
    words = _words(s)
    if kind is KeyKind.ARTIST and not words:
        return _signs(s)
    if kind is KeyKind.ARTIST and len(words) > 1:
        if words[0] == "the":
            words.pop(0)
        elif words[-1] == "the":
            words.pop()
    return " ".join(words)


def text_key(s: str | None) -> str | None:
    return None if s is None else name_key(s, KeyKind.TEXT)


def artist_key(s: str | None) -> str | None:
    return None if s is None else name_key(s, KeyKind.ARTIST)


# ─────────────────────────────────────────────────────────────────────────────────────────────────
# Compact encodings (schema 2; owner 2026-12-11: "do the smaller encodings"). Each is exact and
# shape-checked: a value that doesn't have the expected shape is stored as its original TEXT (SQLite
# columns take either), so nothing is lost and the build counts such values (meta `verbatim_*`).
# chorus encodes a lookup key the same way before querying (`WHERE isrc = ?` with the integer).
# ─────────────────────────────────────────────────────────────────────────────────────────────────

# Spotify ids are base62 renderings of a 128-bit id (librespot's alphabet), always 22 chars.
BASE62 = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
_B62 = {c: i for i, c in enumerate(BASE62)}
_ISRC = regex.compile(r"^[0-9A-Z]{12}$")
_UPC = regex.compile(r"^[0-9]{1,17}$")
_DATE = regex.compile(r"^([0-9]{4})(?:-([0-9]{2})(?:-([0-9]{2}))?)?$")
DATE_PRECISION = {"year": 0, "month": 1, "day": 2}

ENCODINGS = {
    "sp_id": "BLOB: the 22-char base62 id (alphabet 0-9a-zA-Z) as a 16-byte big-endian integer; TEXT when not that shape",
    "isrc": "INTEGER: the upper-cased 12-char ISRC read as a base-36 number (0-9A-Z); TEXT when not that shape",
    "upc": "INTEGER: the digits with a leading 1 (keeps leading zeros: '0094' → 10094); TEXT when not 1–17 digits",
    "release_date": "INTEGER YYYYMMDD, missing month/day as 00; TEXT when not YYYY[-MM[-DD]]; date_precision 0 year, 1 month, 2 day",
    "album.type, album.label, artist_genre.genre": "INTEGER codes into album_type, label, genre",
}


def sp_id_encode(s: str | None) -> bytes | str | None:
    if s is None or len(s) != 22:
        return s
    n = 0
    for c in s:
        d = _B62.get(c)
        if d is None:
            return s
        n = n * 62 + d
    return n.to_bytes(16, "big") if n < 1 << 128 else s


def sp_id_decode(v: bytes | str | None) -> str | None:
    if not isinstance(v, bytes):
        return v
    n = int.from_bytes(v, "big")
    out = []
    for _ in range(22):
        n, d = divmod(n, 62)
        out.append(BASE62[d])
    return "".join(reversed(out))


def isrc_encode(s: str | None) -> int | str | None:
    if s is None:
        return None
    s = s.strip().upper()
    if not s:
        return None
    return int(s, 36) if _ISRC.match(s) else s


def isrc_decode(v: int | str | None) -> str | None:
    if not isinstance(v, int):
        return v
    out = []
    for _ in range(12):
        v, d = divmod(v, 36)
        out.append("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[d])
    return "".join(reversed(out))


def upc_encode(s: str | None) -> int | str | None:
    return int("1" + s) if s is not None and _UPC.match(s) else s


def upc_decode(v: int | str | None) -> str | None:
    return str(v)[1:] if isinstance(v, int) else v


def date_encode(s: str | None) -> int | str | None:
    m = _DATE.match(s) if s is not None else None
    if not m:
        return s
    y, mo, d = m.groups()
    return int(y) * 10000 + int(mo or 0) * 100 + int(d or 0)


def artist_rows(rows: Sequence[tuple]) -> list[tuple]:
    """Staging artist rows (rowid, sp_id, name, popularity, followers) → catalogue rows."""
    return [(r[0], sp_id_encode(r[1]), r[2], name_key(r[2], KeyKind.ARTIST), r[3], r[4]) for r in rows]


def album_rows(rows: Sequence[tuple]) -> list[tuple]:
    """(rowid, sp_id, upc, name, type code, release_date, precision, total_tracks, label code, popularity)."""
    return [
        (r[0], sp_id_encode(r[1]), upc_encode(r[2]), r[3], name_key(r[3], KeyKind.TEXT), r[4], date_encode(r[5]),
         DATE_PRECISION.get(r[6], r[6]), r[7], r[8], r[9])
        for r in rows
    ]


def track_rows(rows: Sequence[tuple]) -> list[tuple]:
    """(rowid, sp_id, isrc, name, duration, album, disc, number, popularity, explicit)."""
    return [(r[0], sp_id_encode(r[1]), isrc_encode(r[2]), r[3], name_key(r[3], KeyKind.TEXT), *r[4:]) for r in rows]


def default_fixture_path() -> Path:
    """The shared fixture, found relative to this script (repo layout) or next to it (a copy)."""
    here = Path(__file__).resolve().parent
    for p in (here.parent.parent / "crates/chorus-domain/tests/fixtures/name-keys.jsonl", here / "name-keys.jsonl"):
        if p.exists():
            return p
    return here / "name-keys.jsonl"


def check_key_fixture(path: Path) -> tuple[int, str]:
    """Every fixture line must give the Rust keys. Returns (cases, sha256) for the meta table."""
    raw = path.read_bytes()
    bad = []
    cases = 0
    for line in raw.decode("utf-8").splitlines():
        if not line.strip():
            continue
        case = json.loads(line)
        cases += 1
        for kind, want in ((KeyKind.TEXT, case["text"]), (KeyKind.ARTIST, case["artist"])):
            got = name_key(case["input"], kind)
            if got != want:
                bad.append(f"{kind.value} key of {case['input']!r}: python {got!r} != rust {want!r}")
    if bad:
        raise SystemExit("name-key port disagrees with the Rust fixture:\n  " + "\n  ".join(bad[:20]))
    if cases == 0:
        raise SystemExit(f"name-key fixture {path} is empty")
    return cases, hashlib.sha256(raw).hexdigest()


# ─────────────────────────────────────────────────────────────────────────────────────────────────
# The dataset: manifest, part URLs, the tables and columns read.
# ─────────────────────────────────────────────────────────────────────────────────────────────────


@dataclasses.dataclass(frozen=True)
class Part:
    table: str
    index: int
    path: str  # relative to the dataset root, e.g. spotify_clean/tracks/part-000000.parquet
    rows: int
    first_rowid: int  # __sqlite_rowid range: for INTEGER PRIMARY KEY tables this is `rowid`
    last_rowid: int
    bytes: int


class Dataset:
    """The manifest's part lists for the tables this script reads, and where parts live."""

    # manifest database file → (folder in the repo, tables we read)
    TABLES = {
        "tracks_ranking": "spotify_tracks_ranking.sqlite3",
        "tracks": "spotify_clean.sqlite3",
        "albums": "spotify_clean.sqlite3",
        "track_artists": "spotify_clean.sqlite3",
        "artists": "spotify_clean.sqlite3",
        "artist_genres": "spotify_clean.sqlite3",
        # --extras only (separate files, see EXTRAS below)
        "track_audio_features": "spotify_clean_audio_features.sqlite3",
        "track_files": "spotify_clean_track_files.sqlite3",
        "artist_albums": "spotify_clean.sqlite3",
        "album_images": "spotify_clean.sqlite3",
        "artist_images": "spotify_clean.sqlite3",
    }

    def __init__(self, base: str, manifest: dict):
        self.base = base.rstrip("/") + "/"
        self.parts: dict[str, list[Part]] = {}
        for table, db in self.TABLES.items():
            folder = db.removesuffix(".sqlite3")
            entry = manifest["databases"][db]["tables"][table]
            parts = [
                Part(table, p["index"], f"{folder}/{table}/{p['part']}", p["rows"], p["first_sqlite_rowid"], p["last_sqlite_rowid"], p["bytes"])
                for p in entry["parts"]
            ]
            self.parts[table] = sorted(parts, key=lambda p: p.index)

    def url(self, part: Part) -> str:
        return self.base + part.path


def is_remote(base: str) -> bool:
    return base.startswith(("http://", "https://"))


def load_manifest(base: str, work: Path) -> dict:
    """The manifest (10 MB), cached in the work dir so resumes read the same part list."""
    cache = work / "manifest.json"
    if cache.exists():
        log.info("stage=manifest using the cached copy %s", cache)
        return json.loads(cache.read_text())
    src = base.rstrip("/") + "/manifest.json"
    log.info("stage=manifest fetching %s", src)
    if is_remote(base):
        data = http_get(src)
    else:
        data = Path(src).read_bytes()
    manifest = json.loads(data)
    if manifest.get("status") != "complete":
        raise SystemExit(f"manifest status is {manifest.get('status')!r}, expected 'complete'")
    tmp = cache.with_suffix(".tmp")
    tmp.write_bytes(data)
    tmp.rename(cache)
    return manifest


def http_get(url: str, attempts: int = 6) -> bytes:
    """GET with exponential backoff (be polite to Hugging Face: 2, 4, 8 … s between tries)."""
    for attempt in range(attempts):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": f"chorus-catalogue-prepare/{SCRIPT_VERSION}"})
            with urllib.request.urlopen(req, timeout=120) as r:
                return r.read()
        except OSError as e:
            if attempt == attempts - 1:
                raise
            wait = 2 ** (attempt + 1)
            log.warning("GET %s failed (%s); retry %d/%d in %d s", url, e, attempt + 1, attempts - 1, wait)
            time.sleep(wait)
    raise AssertionError("unreachable")


# ─────────────────────────────────────────────────────────────────────────────────────────────────
# Staging: a DuckDB file in the work dir holding the kept rows and the parts done.
# ─────────────────────────────────────────────────────────────────────────────────────────────────

STAGE_SCHEMA = """
CREATE TABLE IF NOT EXISTS done (stage TEXT, part INTEGER, rows_read BIGINT, rows_kept BIGINT,
                                 seconds DOUBLE, PRIMARY KEY (stage, part));
CREATE TABLE IF NOT EXISTS rank (track_rowid BIGINT, name TEXT, popularity INTEGER, rescued BOOLEAN DEFAULT false);
CREATE TABLE IF NOT EXISTS track (rowid BIGINT, sp_id TEXT, isrc TEXT, album BIGINT, number INTEGER,
                                  disc INTEGER, duration_ms BIGINT, explicit INTEGER,
                                  popularity INTEGER, fetched_at BIGINT, in_rank BOOLEAN);
CREATE TABLE IF NOT EXISTS album (rowid BIGINT, sp_id TEXT, upc TEXT, name TEXT, type TEXT,
                                  release_date TEXT, date_precision TEXT, total_tracks INTEGER,
                                  label TEXT, popularity INTEGER);
CREATE TABLE IF NOT EXISTS track_artist (src_rowid BIGINT, track BIGINT, artist BIGINT);
CREATE TABLE IF NOT EXISTS artist (rowid BIGINT, sp_id TEXT, name TEXT, popularity INTEGER, followers BIGINT);
CREATE TABLE IF NOT EXISTS artist_genre (artist BIGINT, genre TEXT);
CREATE TABLE IF NOT EXISTS need (kind TEXT, rowid BIGINT);
CREATE TABLE IF NOT EXISTS config (key TEXT PRIMARY KEY, value TEXT);
-- Parquet footer statistics of the parts the rescue may read (one row per part).
CREATE TABLE IF NOT EXISTS part_stats (tbl TEXT, part INTEGER, pop_min BIGINT, pop_max BIGINT, date_max TEXT);
-- Stagings from before 2.1 (no rescue column): existing rows are not rescued.
ALTER TABLE rank ADD COLUMN IF NOT EXISTS rescued BOOLEAN DEFAULT false;
"""


class Stage(enum.Enum):
    """The download stages, in order. Each value is the `done.stage` tag of its parts."""

    RANKING = "ranking"
    TRACKS = "tracks"
    ALBUMS = "albums"
    CREDITS = "credits"
    ARTISTS = "artists"
    GENRES = "genres"
    # --extras
    FEATURES = "features"
    TRACKINFO = "trackinfo"
    ARTIST_ALBUMS = "artist_albums"
    ALBUM_IMAGES = "album_images"
    ARTIST_IMAGES = "artist_images"
    # the rescue only: a part's footer statistics (decides which ranking parts to read)
    SCAN = "scan"


class Scope(enum.Enum):
    """Which rows a stage fetches. Its value prefixes the `done.stage` tag and the `need` kinds,
    so the rescue's parts and sets never mix with the tier's own."""

    CORE = ""  # the tier: ranking popularity ≥ N
    RESCUE = "rescue_"  # new popularity-0 releases added to it (Stager.rescue)

    def tag(self, stage: Stage) -> str:
        return self.value + stage.value

    def kind(self, kind: str) -> str:
        return self.value + kind

    @property
    def tracks(self) -> str:
        """The staging table of this scope's track rowids (sorted, unique)."""
        return {Scope.CORE: "tier", Scope.RESCUE: "rescue_tier"}[self]


# The rescue (owner, 2026-12-11: "keep popularity-0 tracks released during the scrape window
# (March 2025 on) by artists with popularity >= 20"). Popularity is a play-count average Spotify
# updates slowly, so a fresh album by a known artist is still 0 when scraped (Wet
# Leg's new album, scraped the day before its release). The artist's popularity is the highest of
# the track's credited artists, read from the ranking's "Name (pop),Name (pop)" text.
RESCUE_ARTIST_POPULARITY = 20
RESCUE_DEFAULT_TIER = 1  # on by default for this tier only; the ≥ 10 tier stays the light option
# The credited artists' highest popularity. A name may itself hold ", " or "(…)", so only a
# "(digits)" that ends an entry (before "," or the end) counts.
MAX_ARTIST_POPULARITY_SQL = r"list_max(list_transform(regexp_extract_all(artists, '\((\d+)\)(?:,|$)', 1), lambda x: CAST(x AS INTEGER)))"


@dataclasses.dataclass
class Config:
    base: str
    revision: str
    min_popularity: int
    work: Path
    out: Path | None
    parts_limit: int | None
    workers: int
    min_free_gb: float
    memory_limit: str
    fixture: Path
    isrc_list: Path | None
    stop_after_parts: int | None = None  # tests: stop cleanly after N parts, as a Ctrl-C would
    extras: bool = False  # also write the extra datasets (audio features, track info, artist–album, images)
    extras_tiers: tuple[int, ...] = ()  # the tiers to write extras for (each ≥ min_popularity)
    image_head_min: int = 1000  # a URL head enters the image dictionary from this many uses
    merge_extras: bool = True  # copy the extras into the tier's catalogue file (False: keep separate files)
    rescue: bool = False  # add new popularity-0 releases by known artists (see Stager.rescue)
    rescue_since: str | None = None  # "YYYY-MM": released from this month on; None = the snapshot's first month
    rescue_artist_popularity: int = RESCUE_ARTIST_POPULARITY


class Stopped(Exception):
    """A clean stop (signal or low disk): the parts done so far are kept for the resume."""


STOP = threading.Event()


def check_disk(cfg: Config, need_bytes: int = 0, what: str = "") -> None:
    free = shutil.disk_usage(cfg.work).free
    if free - need_bytes < cfg.min_free_gb * 1e9:
        raise Stopped(
            f"free space on {cfg.work} is {free / 1e9:.1f} GB; {what or 'continuing'} needs ≈ {need_bytes / 1e9:.1f} GB "
            f"and must leave {cfg.min_free_gb} GB free — stopping (rerun resumes)"
        )


def net_rx_bytes() -> int | None:
    """Machine-wide received bytes (Linux /proc/net/dev), to report what a stage downloaded.
    Approximate by nature: anything else on the machine counts too."""
    try:
        total = 0
        for line in Path("/proc/net/dev").read_text().splitlines()[2:]:
            name, data = line.split(":", 1)
            if name.strip() != "lo":
                total += int(data.split()[0])
        return total
    except OSError:
        return None


class Stager:
    """Owns the staging DuckDB and runs one stage's parts in a small thread pool."""

    def __init__(self, cfg: Config, dataset: Dataset):
        import duckdb  # imported here so the key functions stay importable without it (tests)

        self.cfg = cfg
        self.dataset = dataset
        self.path = cfg.work / f"stage-pop{cfg.min_popularity}.duckdb"
        self.con = duckdb.connect(str(self.path))
        self.duckdb = duckdb
        ext = cfg.work / "duckdb-extensions"
        ext.mkdir(exist_ok=True)
        tmp = cfg.work / "duckdb-tmp"
        tmp.mkdir(exist_ok=True)
        for stmt in (
            f"SET extension_directory = '{ext}'",
            f"SET temp_directory = '{tmp}'",
            f"SET memory_limit = '{cfg.memory_limit}'",
            "SET preserve_insertion_order = false",
        ):
            self.con.execute(stmt)
        if is_remote(cfg.base):
            self.con.execute("INSTALL httpfs")
            self.con.execute("LOAD httpfs")
            # DuckDB's own retry for one range request; whole-part retries are ours (run_part).
            for stmt in ("SET http_retries = 6", "SET http_retry_wait_ms = 2000", "SET http_retry_backoff = 2", "SET http_timeout = 120000"):
                self.con.execute(stmt)
        self.con.execute(STAGE_SCHEMA)
        self.check_config()
        self.parts_this_run = 0

    def check_config(self) -> None:
        """A staging file belongs to one tier, part limit and source: derived sets (`need`, `tier`)
        are computed once from completed stages, so mixing runs would silently drop rows."""
        want = {"min_popularity": str(self.cfg.min_popularity), "parts_limit": str(self.cfg.parts_limit), "base": self.cfg.base}
        have = {k: v for k, v in self.con.execute("SELECT key, value FROM config").fetchall() if k in want}
        if not have:
            self.con.executemany("INSERT INTO config VALUES (?, ?)", list(want.items()))
            return
        if have != want:
            raise SystemExit(f"{self.path} was staged with {have}, this run asks for {want}: use another --work or delete it")

    def done_parts(self, stage: Stage, scope: Scope = Scope.CORE) -> set[int]:
        return {r[0] for r in self.con.execute("SELECT part FROM done WHERE stage = ?", [scope.tag(stage)]).fetchall()}

    def limit(self, parts: list[Part]) -> list[Part]:
        return parts if self.cfg.parts_limit is None else parts[: self.cfg.parts_limit]

    def run_parts(self, stage: Stage, parts: list[Part], sql_for: Callable[[Part], str], scope: Scope = Scope.CORE) -> None:
        """Run `sql_for(part)` (an INSERT … SELECT reading the part) for each part not yet done,
        each in its own transaction together with its `done` row, `workers` at a time."""
        tag = scope.tag(stage)
        done = self.done_parts(stage, scope)
        todo = [p for p in parts if p.index not in done]
        log.info("stage=%s %d parts, %d already done, %d to read (%d workers)", tag, len(parts), len(parts) - len(todo), len(todo), self.cfg.workers)
        if not todo:
            return
        rx0, t0 = net_rx_bytes(), time.monotonic()
        finished = 0
        queue = collections.deque(todo)
        with ThreadPoolExecutor(max_workers=self.cfg.workers) as pool:
            running: dict = {}
            while queue or running:
                # Keep `workers` parts in flight; stop feeding on a signal or low disk.
                while queue and len(running) < self.cfg.workers and not STOP.is_set():
                    check_disk(self.cfg, what=f"stage {stage.value}")
                    p = queue.popleft()
                    running[pool.submit(self.run_part, tag, p, sql_for(p))] = p
                if not running:
                    break
                ready, _ = wait(running, return_when=FIRST_COMPLETED)
                for fut in ready:
                    part = running.pop(fut)
                    kept, read, secs = fut.result()
                    finished += 1
                    self.parts_this_run += 1
                    if self.cfg.stop_after_parts is not None and self.parts_this_run >= self.cfg.stop_after_parts:
                        STOP.set()
                    if finished % 25 == 0 or finished == len(todo) or secs > 60:
                        rx = net_rx_bytes()
                        rate = f", ≈ {(rx - rx0) / 1e6:.0f} MB received" if rx is not None and rx0 is not None else ""
                        log.info(
                            "stage=%s part %d done (%d/%d this run; kept %d of %d rows in %.1f s; %.0f s elapsed%s)",
                            tag, part.index, finished, len(todo), kept, read, secs, time.monotonic() - t0, rate,
                        )
        if STOP.is_set():
            raise Stopped("stopped by a signal; the parts finished so far are kept")
        rx = net_rx_bytes()
        got = f", ≈ {(rx - rx0) / 1e9:.2f} GB received (machine-wide counter)" if rx is not None and rx0 is not None else ""
        log.info("stage=%s finished: %d parts in %.0f s%s", tag, len(todo), time.monotonic() - t0, got)

    def run_part(self, tag: str, part: Part, sql: str) -> tuple[int, int, float]:
        """One part, retried with backoff (2, 4, … 64 s); the part's insert and its `done` row
        commit together, so a part is either fully staged or not at all."""
        cur = self.con.cursor()
        t0 = time.monotonic()
        attempts = 7
        for attempt in range(attempts):
            if STOP.is_set():
                raise Stopped("stopped by a signal")
            try:
                cur.execute("BEGIN TRANSACTION")
                kept = cur.execute(sql).fetchone()[0]
                secs = time.monotonic() - t0
                cur.execute("INSERT INTO done VALUES (?, ?, ?, ?, ?)", [tag, part.index, part.rows, kept, secs])
                cur.execute("COMMIT")
                cur.close()
                return kept, part.rows, secs
            except (self.duckdb.IOException, self.duckdb.HTTPException, self.duckdb.TransactionException) as e:
                try:
                    cur.execute("ROLLBACK")
                except self.duckdb.Error:
                    pass  # the failed statement may already have ended the transaction
                if attempt == attempts - 1:
                    raise
                wait = 2 ** (attempt + 1)
                log.warning("stage=%s part %d failed (%s); retry %d/%d in %d s", tag, part.index, str(e).splitlines()[0][:200], attempt + 1, attempts - 1, wait)
                time.sleep(wait)
        raise AssertionError("unreachable")

    def src(self, part: Part) -> str:
        """The read_parquet call for a part (a URL, or a local path in tests)."""
        return f"read_parquet('{self.dataset.url(part)}')"

    # ── the stages ──────────────────────────────────────────────────────────────────────────────

    def ranking(self) -> None:
        """tracks_ranking is sorted by popularity descending: read parts in order, in batches of
        `workers`, until a part ends below the tier (its last row is the minimum)."""
        n = self.cfg.min_popularity
        parts = self.limit(self.dataset.parts["tracks_ranking"])
        while True:
            boundary = self.con.execute("SELECT min(part) FROM done d WHERE stage = 'ranking' AND rows_kept < rows_read").fetchone()[0]
            if boundary is not None:
                break
            done = self.done_parts(Stage.RANKING)
            batch = [p for p in parts if p.index not in done][: self.cfg.workers]
            if not batch:
                break
            self.run_parts(
                Stage.RANKING,
                batch,
                lambda p: f"INSERT INTO rank (track_rowid, name, popularity) SELECT track_rowid, track_name, tracks_popularity FROM {self.src(p)} WHERE tracks_popularity >= {n}",
            )
        kept = self.con.execute("SELECT count(*) FROM rank").fetchone()[0]
        log.info("stage=ranking tier popularity ≥ %d: %d tracks; the boundary is ranking part %s", n, kept, boundary)
        # Parts read past the boundary in its batch kept 0 rows: harmless.
        # The tier's rowids, sorted, so DuckDB's zone maps prune the per-part range lookups below.
        self.sorted_table("rank_ids", "SELECT DISTINCT track_rowid AS rowid FROM rank ORDER BY 1")

    def sorted_table(self, name: str, sql: str) -> None:
        """Create a derived table once (a resume reuses it); sorted input gives tight zone maps."""
        if not self.con.execute("SELECT count(*) FROM duckdb_tables() WHERE table_name = ?", [name]).fetchone()[0]:
            self.con.execute(f"CREATE TABLE {name} AS {sql}")

    def tracks(self) -> None:
        """Every tracks part: the tier's rows, plus any row whose own popularity reaches the tier
        (flagged in_rank = false) so a disagreement between the two tables is measured, not hidden."""
        n = self.cfg.min_popularity
        parts = self.limit(self.dataset.parts["tracks"])
        self.run_parts(
            Stage.TRACKS,
            parts,
            lambda p: f"""
            INSERT INTO track
            SELECT * FROM (
                SELECT rowid, id, external_id_isrc, album_rowid, track_number, disc_number, duration_ms, explicit,
                       popularity, fetched_at,
                       rowid IN (SELECT rowid FROM rank_ids WHERE rowid BETWEEN {p.first_rowid} AND {p.last_rowid}) AS in_rank
                FROM {self.src(p)})
            WHERE popularity >= {n} OR in_rank""",
        )
        self.sorted_table("tier", "SELECT rowid FROM track WHERE in_rank ORDER BY 1")

    def _need(self, kind: str, sql: str) -> int:
        """Fill `need` (rowids a later stage must fetch) once; resumes reuse it."""
        have = self.con.execute("SELECT count(*) FROM need WHERE kind = ?", [kind]).fetchone()[0]
        if have == 0:
            self.con.execute(f"INSERT INTO need SELECT DISTINCT '{kind}', x FROM ({sql}) t(x) WHERE x IS NOT NULL ORDER BY 2")
            have = self.con.execute("SELECT count(*) FROM need WHERE kind = ?", [kind]).fetchone()[0]
        return have

    def _parts_with_needed(self, table: str, kind: str) -> list[Part]:
        """The parts of a rowid-ordered table whose rowid range holds at least one needed rowid."""
        rowids = [r[0] for r in self.con.execute("SELECT rowid FROM need WHERE kind = ? ORDER BY rowid", [kind]).fetchall()]
        out = []
        for p in self.limit(self.dataset.parts[table]):
            i = bisect.bisect_left(rowids, p.first_rowid)
            if i < len(rowids) and rowids[i] <= p.last_rowid:
                out.append(p)
        return out

    def albums(self, scope: Scope = Scope.CORE) -> None:
        """The albums of the scope's tracks that are not staged yet."""
        kind = scope.kind("album")
        count = self._need(kind, f"""SELECT t.album FROM track t JOIN {scope.tracks} s ON s.rowid = t.rowid
                                     WHERE t.album NOT IN (SELECT rowid FROM album)""")
        parts = self._parts_with_needed("albums", kind)
        log.info("stage=%s %d albums needed, in %d of %d parts", scope.tag(Stage.ALBUMS), count, len(parts), len(self.dataset.parts["albums"]))
        self.run_parts(
            Stage.ALBUMS,
            parts,
            lambda p: f"""
            INSERT INTO album
            SELECT rowid, id, external_id_upc, name, album_type, release_date, release_date_precision,
                   total_tracks, label, popularity
            FROM {self.src(p)}
            WHERE rowid IN (SELECT rowid FROM need WHERE kind = '{kind}' AND rowid BETWEEN {p.first_rowid} AND {p.last_rowid})""",
            scope,
        )

    def credits(self, scope: Scope = Scope.CORE) -> None:
        """track_artists is not ordered by track, so every part is read. An inner join with the
        scope's (unique, sorted) rowids keeps its rows; unlike a SEMI JOIN it lets DuckDB build its
        hash table on the part's 262k rows instead of the 45M-row tier."""
        parts = self.limit(self.dataset.parts["track_artists"])
        self.run_parts(
            Stage.CREDITS,
            parts,
            lambda p: f"""
            INSERT INTO track_artist
            SELECT s.__sqlite_rowid, s.track_rowid, s.artist_rowid
            FROM {self.src(p)} s JOIN {scope.tracks} t ON t.rowid = s.track_rowid""",
            scope,
        )

    def artists(self, scope: Scope = Scope.CORE) -> None:
        """The artists credited on the scope's tracks that are not staged yet."""
        kind = scope.kind("artist")
        count = self._need(kind, f"""SELECT ta.artist FROM track_artist ta JOIN {scope.tracks} s ON s.rowid = ta.track
                                      WHERE ta.artist NOT IN (SELECT rowid FROM artist)""")
        parts = self._parts_with_needed("artists", kind)
        log.info("stage=%s %d artists needed, in %d of %d parts", scope.tag(Stage.ARTISTS), count, len(parts), len(self.dataset.parts["artists"]))
        self.run_parts(
            Stage.ARTISTS,
            parts,
            lambda p: f"""
            INSERT INTO artist
            SELECT rowid, id, name, popularity, followers_total
            FROM {self.src(p)}
            WHERE rowid IN (SELECT rowid FROM need WHERE kind = '{kind}' AND rowid BETWEEN {p.first_rowid} AND {p.last_rowid})""",
            scope,
        )

    def genres(self, scope: Scope = Scope.CORE) -> None:
        kind = scope.kind("artist")
        if not self.con.execute("SELECT count(*) FROM need WHERE kind = ?", [kind]).fetchone()[0]:
            log.info("stage=%s no new artists: nothing to read", scope.tag(Stage.GENRES))
            return
        parts = self.limit(self.dataset.parts["artist_genres"])
        self.run_parts(
            Stage.GENRES,
            parts,
            lambda p: f"""
            INSERT INTO artist_genre
            SELECT s.artist_rowid, s.genre FROM {self.src(p)} s
            JOIN need n ON n.kind = '{kind}' AND n.rowid = s.artist_rowid""",
            scope,
        )

    # ── the rescue ──────────────────────────────────────────────────────────────────────────────

    def rescue(self) -> int:
        """Add the popularity-0 tracks released from `since` on whose credited artists reach the
        artist popularity (RESCUE_* above), with their albums, credits, artists and genres.
        Additive and resumable like the tier's own stages; it may run on a staging made before it
        existed (the build and the extras pick the new rows up). Returns the tracks rescued."""
        cfg = self.cfg
        rule = self._rescue_rule()
        if rule is None:
            log.info("stage=rescue off for tier %d (on by default for tier %d only; --rescue forces it)", cfg.min_popularity, RESCUE_DEFAULT_TIER)
            return 0
        since, min_artist = rule
        boundary = self.con.execute("SELECT min(part) FROM done WHERE stage = 'ranking' AND rows_kept < rows_read").fetchone()[0]
        ranking = self.limit(self.dataset.parts["tracks_ranking"])
        if boundary is None:
            log.info("stage=rescue every ranking part read is inside the tier: no popularity-0 rows to look at")
            return 0
        # 1. Footer statistics of every part from the boundary on (a few KB each): a part is read
        #    only when its popularity range holds 0 and its latest release date reaches `since`.
        #    Missing statistics read the part anyway. (The real ranking orders popularity-0 rows by
        #    release date, so ≈ 60 of its 977 parts qualify; nothing here relies on that order.)
        tail = [p for p in ranking if p.index >= boundary]
        self.run_parts(
            Stage.SCAN,
            tail,
            lambda p: f"""
            INSERT INTO part_stats
            SELECT 'tracks_ranking', {p.index},
                   min(TRY_CAST(stats_min_value AS BIGINT)) FILTER (WHERE path_in_schema = 'tracks_popularity'),
                   max(TRY_CAST(stats_max_value AS BIGINT)) FILTER (WHERE path_in_schema = 'tracks_popularity'),
                   max(stats_max_value) FILTER (WHERE path_in_schema = 'album_release_date')
            FROM parquet_metadata('{self.dataset.url(p)}')""",
            Scope.RESCUE,
        )
        wanted = {r[0] for r in self.con.execute(
            """SELECT part FROM part_stats WHERE tbl = 'tracks_ranking'
               AND coalesce(pop_min, 0) <= 0 AND coalesce(pop_max, 0) >= 0 AND (date_max IS NULL OR date_max >= ?)""", [since]).fetchall()}
        candidates = [p for p in tail if p.index in wanted]
        log.info("stage=rescue rule: popularity 0, released ≥ %s, an artist with popularity ≥ %d; %d of %d ranking parts past the tier can hold such rows",
                 since, min_artist, len(candidates), len(tail))
        # 2. The rescued ranking rows (`rank.rescued`): popularity 0, so never already in `rank`.
        self.run_parts(
            Stage.RANKING,
            candidates,
            lambda p: f"""
            INSERT INTO rank (track_rowid, name, popularity, rescued)
            SELECT track_rowid, track_name, tracks_popularity, true FROM {self.src(p)}
            WHERE tracks_popularity = 0 AND album_release_date >= '{since}' AND {MAX_ARTIST_POPULARITY_SQL} >= {min_artist}""",
            Scope.RESCUE,
        )
        self.sorted_table("rescue_ids", "SELECT DISTINCT track_rowid AS rowid FROM rank WHERE rescued ORDER BY 1")
        # 3. Their tracks rows. A rescued track already staged (the tracks table said popularity ≥ N
        #    while the ranking says 0: the `tracks_popular_not_ranked` diagnostic) only joins the tier.
        joined = self.con.execute("""UPDATE track SET in_rank = true
                                     WHERE NOT in_rank AND rowid IN (SELECT rowid FROM rescue_ids)""").fetchone()[0]
        count = self._need("rescue_track", "SELECT rowid FROM rescue_ids WHERE rowid NOT IN (SELECT rowid FROM track)")
        parts = self._parts_with_needed("tracks", "rescue_track")
        log.info("stage=rescue_tracks %d rescued tracks to fetch, in %d of %d parts (%d were staged already)",
                 count, len(parts), len(self.dataset.parts["tracks"]), joined)
        self.run_parts(
            Stage.TRACKS,
            parts,
            lambda p: f"""
            INSERT INTO track
            SELECT rowid, id, external_id_isrc, album_rowid, track_number, disc_number, duration_ms, explicit,
                   popularity, fetched_at, true
            FROM {self.src(p)}
            WHERE rowid IN (SELECT rowid FROM need WHERE kind = 'rescue_track' AND rowid BETWEEN {p.first_rowid} AND {p.last_rowid})""",
            Scope.RESCUE,
        )
        # 4. The chain the tier ran, for the rescued rows found in the tracks table only (a ranking
        #    row without one would leave orphan credits).
        self.sorted_table("rescue_tier", "SELECT rowid FROM track WHERE in_rank AND rowid IN (SELECT rowid FROM rescue_ids) ORDER BY 1")
        for stage in (self.albums, self.credits, self.artists, self.genres):
            stage(Scope.RESCUE)
        rescued = self.con.execute("SELECT count(*) FROM rescue_tier").fetchone()[0]
        log.info("stage=rescue %d tracks rescued into the tier", rescued)
        return rescued

    def _rescue_rule(self) -> tuple[str, int] | None:
        """(since, artist popularity) for this staging, or None when the rescue is off. Kept in
        `config` on first use: a resume must not change the rule, and a staging that holds rescued
        rows can't be rebuilt without them (they are already in `rank`)."""
        cfg = self.cfg
        have = dict(self.con.execute("SELECT key, value FROM config WHERE key LIKE 'rescue_%'").fetchall())
        if not cfg.rescue:
            if have:
                raise SystemExit(f"{self.path} holds rescued rows ({have}); rerun without --no-rescue, or use another --work")
            return None
        since = cfg.rescue_since or have.get("rescue_since") or self._snapshot_month()
        want = {"rescue_since": since, "rescue_artist_popularity": str(cfg.rescue_artist_popularity)}
        if not have:
            self.con.executemany("INSERT INTO config VALUES (?, ?)", list(want.items()))
        elif have != want:
            raise SystemExit(f"{self.path} was rescued with {have}, this run asks for {want}: use another --work")
        return since, cfg.rescue_artist_popularity

    def _snapshot_month(self) -> str:
        """The month the scrape began ("YYYY-MM"), from the tier's earliest `fetched_at`."""
        first = self.con.execute("SELECT min(fetched_at) FROM track WHERE in_rank").fetchone()[0]
        if first is None:
            raise SystemExit("rescue: no fetched_at in the staged tracks to start the window from; pass --rescue-since YYYY-MM")
        return dt.datetime.fromtimestamp(first / (1000 if first > 1e11 else 1), dt.UTC).strftime("%Y-%m")


# ─────────────────────────────────────────────────────────────────────────────────────────────────
# Build: the SQLite file chorus imports (schema version 1, DISCOVERY.md §8).
# ─────────────────────────────────────────────────────────────────────────────────────────────────

CATALOGUE_SCHEMA = """
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
-- rowid = the dataset's SQLite rowid (stable inside one snapshot). sp_id, isrc, upc, release_date
-- use the compact encodings in meta `encoding.*` (script: ENCODINGS); popularity is
-- tracks_ranking's, the table that defines the tier.
CREATE TABLE track (
    rowid        INTEGER PRIMARY KEY,
    sp_id        BLOB    NOT NULL,
    isrc         ANY,
    name         TEXT    NOT NULL,
    name_key     TEXT    NOT NULL,
    duration_ms  INTEGER NOT NULL,
    album        INTEGER NOT NULL,
    disc         INTEGER NOT NULL,
    number       INTEGER NOT NULL,
    popularity   INTEGER NOT NULL,
    explicit     INTEGER NOT NULL
);
CREATE TABLE album_type (code INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE label (code INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE album (
    rowid           INTEGER PRIMARY KEY,
    sp_id           BLOB    NOT NULL,
    upc             ANY,
    name            TEXT    NOT NULL,
    name_key        TEXT    NOT NULL,
    type            INTEGER NOT NULL REFERENCES album_type(code),
    release_date    ANY     NOT NULL,
    date_precision  INTEGER NOT NULL,
    total_tracks    INTEGER NOT NULL,
    label           INTEGER REFERENCES label(code),
    popularity      INTEGER NOT NULL
);
CREATE TABLE artist (
    rowid       INTEGER PRIMARY KEY,
    sp_id       BLOB    NOT NULL,
    name        TEXT    NOT NULL,
    name_key    TEXT    NOT NULL,
    popularity  INTEGER NOT NULL,
    followers   INTEGER NOT NULL
);
-- position 0 is the main artist (the dataset's row order within a track).
CREATE TABLE track_artist (
    track     INTEGER NOT NULL,
    artist    INTEGER NOT NULL,
    position  INTEGER NOT NULL,
    PRIMARY KEY (track, position)
) WITHOUT ROWID;
CREATE TABLE genre (code INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE artist_genre (
    artist  INTEGER NOT NULL,
    genre   INTEGER NOT NULL REFERENCES genre(code),
    PRIMARY KEY (artist, genre)
) WITHOUT ROWID;
-- Candidate step for text lookups: contentless (rowid = track rowid), keys are already folded.
-- detail=column keeps column filters (title: … artist: …) without storing positions;
-- columnsize=0 drops the per-row size table (bm25 still works, reading sizes from the index).
CREATE VIRTUAL TABLE track_fts USING fts5(title, artist, content='', detail=column, columnsize=0,
                                          tokenize='unicode61 remove_diacritics 2');
"""

CATALOGUE_INDEXES = [
    "CREATE INDEX track_by_isrc ON track(isrc)",
    "CREATE UNIQUE INDEX track_by_sp_id ON track(sp_id)",
    "CREATE INDEX track_by_album ON track(album)",
    "CREATE INDEX album_by_upc ON album(upc)",
    "CREATE UNIQUE INDEX album_by_sp_id ON album(sp_id)",
    "CREATE UNIQUE INDEX artist_by_sp_id ON artist(sp_id)",
    "CREATE INDEX artist_by_name_key ON artist(name_key)",
    "CREATE INDEX track_artist_by_artist ON track_artist(artist)",
    "CREATE INDEX artist_genre_by_genre ON artist_genre(genre)",
    "CREATE INDEX album_by_label ON album(label)",
]

BATCH = 50_000


def batches(con, sql: str) -> Iterator[list[tuple]]:
    """Rows of a DuckDB query in lists of BATCH (fetchmany keeps memory flat)."""
    cur = con.cursor()
    cur.execute(sql)
    while True:
        rows = cur.fetchmany(BATCH)
        if not rows:
            break
        yield rows
    cur.close()


def transformed_batches(pool, con, sql: str, transform: Callable, window: int = 16) -> Iterator[list[tuple]]:
    """Batches mapped by `transform` (name keys + encodings: the CPU cost of the build) in the
    process pool. At most `window` batches are in flight, so a 45M-row query never sits in memory;
    results come back in submission order."""
    pending: collections.deque = collections.deque()
    for rows in batches(con, sql):
        pending.append(pool.apply_async(transform, (rows,)))
        if len(pending) >= window:
            yield pending.popleft().get()
    while pending:
        yield pending.popleft().get()


def build(cfg: Config, stager: Stager, fixture_cases: int, fixture_sha: str) -> Path:
    con = stager.con
    n = cfg.min_popularity
    counts = dict(
        rank=con.execute("SELECT count(*) FROM rank").fetchone()[0],
        track=con.execute("SELECT count(*) FROM track WHERE in_rank").fetchone()[0],
    )
    rescued = con.execute("SELECT count(*) FROM track t JOIN rank r ON r.track_rowid = t.rowid WHERE t.in_rank AND r.rescued").fetchone()[0]
    rescue_rule = dict(con.execute("SELECT key, value FROM config WHERE key LIKE 'rescue_%'").fetchall())
    span = con.execute("SELECT min(fetched_at), max(fetched_at) FROM track WHERE in_rank").fetchone()
    snap_from, snap_to = (dt.datetime.fromtimestamp(x / (1000 if x > 1e11 else 1), dt.UTC).date().isoformat() if x else "unknown" for x in span)
    out = cfg.out or cfg.work / f"catalogue-{snap_to[:7]}-pop{n}.db"
    if out.exists():
        log.info("stage=build %s already exists: kept (delete it to rebuild)", out)
        return out
    # ≈ 250 B per track all-in: refuse to start a build the disk can't hold.
    check_disk(cfg, need_bytes=counts["track"] * 260, what="the SQLite build")
    partial = out.with_name(out.name + ".partial")
    for p in (partial, Path(str(partial) + "-journal")):
        p.unlink(missing_ok=True)
    log.info("stage=build writing %s (%d tracks, %d of them rescued; ranking rows %d)", partial, counts["track"], rescued, counts["rank"])
    db = sqlite3.connect(partial, isolation_level=None)
    for pragma in ("journal_mode = OFF", "synchronous = OFF", "temp_store = FILE", "cache_size = -1000000", "page_size = 4096"):
        db.execute(f"PRAGMA {pragma}")
    db.executescript(CATALOGUE_SCHEMA)
    t_build = time.monotonic()

    def load(table: str, sql: str, insert: str, transform: Callable | None = None) -> int:
        t0 = time.monotonic()
        total = 0
        db.execute("BEGIN")
        src = transformed_batches(pool, con, sql, transform) if transform else batches(con, sql)
        for rows in src:
            db.executemany(insert, rows)
            total += len(rows)
            if total % 5_000_000 < BATCH:
                log.info("stage=build %s: %d rows (%.0f s)", table, total, time.monotonic() - t0)
        db.execute("COMMIT")
        log.info("stage=build %s: %d rows in %.0f s", table, total, time.monotonic() - t0)
        return total

    # Dictionaries (codes ordered by name, so a rebuild gives the same codes).
    for table, sql in (
        ("album_type", "SELECT DISTINCT type FROM album WHERE type IS NOT NULL"),
        ("label", "SELECT DISTINCT label FROM album WHERE label IS NOT NULL"),
        ("genre", "SELECT DISTINCT genre FROM artist_genre"),
    ):
        con.execute(f"CREATE OR REPLACE TABLE dict_{table} AS SELECT row_number() OVER (ORDER BY v) AS code, v FROM ({sql}) t(v)")
        counts[table] = load(table, f"SELECT code, v FROM dict_{table} ORDER BY code", f"INSERT INTO {table} VALUES (?,?)")

    ctx = multiprocessing.get_context("spawn")  # never fork a process that holds DuckDB threads
    with ctx.Pool(max(1, os.cpu_count() or 1)) as pool:
        counts["artist"] = load(
            "artist",
            "SELECT rowid, sp_id, name, popularity, followers FROM artist ORDER BY rowid",
            "INSERT INTO artist (rowid, sp_id, name, name_key, popularity, followers) VALUES (?,?,?,?,?,?)",
            artist_rows,
        )
        counts["album"] = load(
            "album",
            """SELECT a.rowid, a.sp_id, a.upc, a.name, t.code, a.release_date, a.date_precision, a.total_tracks, l.code, a.popularity
               FROM album a JOIN dict_album_type t ON t.v = a.type LEFT JOIN dict_label l ON l.v = a.label ORDER BY a.rowid""",
            "INSERT INTO album (rowid, sp_id, upc, name, name_key, type, release_date, date_precision, total_tracks, label, popularity) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
            album_rows,
        )
        counts["track"] = load(
            "track",
            """SELECT t.rowid, t.sp_id, t.isrc, r.name, t.duration_ms, t.album, t.disc, t.number, r.popularity, t.explicit
               FROM track t JOIN rank r ON r.track_rowid = t.rowid WHERE t.in_rank ORDER BY t.rowid""",
            "INSERT INTO track (rowid, sp_id, isrc, name, name_key, duration_ms, album, disc, number, popularity, explicit) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
            track_rows,
        )
    counts["track_artist"] = load(
        "track_artist",
        """SELECT track, artist, row_number() OVER (PARTITION BY track ORDER BY src_rowid) - 1
           FROM track_artist ORDER BY track, 3""",
        "INSERT INTO track_artist VALUES (?,?,?)",
    )
    counts["artist_genre"] = load(
        "artist_genre",
        "SELECT DISTINCT g.artist, d.code FROM artist_genre g JOIN dict_genre d ON d.v = g.genre ORDER BY 1, 2",
        "INSERT INTO artist_genre VALUES (?,?)",
    )

    # FTS from the SQLite file itself: track keys + the main artist's key (no second key pass).
    t0 = time.monotonic()
    log.info("stage=build track_fts: indexing track + main artist keys")
    db.execute(
        """INSERT INTO track_fts (rowid, title, artist)
           SELECT t.rowid, t.name_key, coalesce(a.name_key, '')
           FROM track t LEFT JOIN track_artist ta ON ta.track = t.rowid AND ta.position = 0
                        LEFT JOIN artist a ON a.rowid = ta.artist"""
    )
    db.execute("INSERT INTO track_fts (track_fts) VALUES ('optimize')")
    log.info("stage=build track_fts done in %.0f s", time.monotonic() - t0)
    for stmt in CATALOGUE_INDEXES:
        t0 = time.monotonic()
        db.execute(stmt)
        log.info("stage=build %s (%.0f s)", stmt.split(" ON ")[0].removeprefix("CREATE ").lower(), time.monotonic() - t0)

    # Diagnostics that say how trustworthy the tier is (logged and kept in meta).
    diag = dict(
        tracks_popular_not_ranked=con.execute("SELECT count(*) FROM track WHERE NOT in_rank").fetchone()[0],
        ranked_missing_from_tracks=counts["rank"] - counts["track"],
        tracks_without_album=db.execute("SELECT count(*) FROM track t WHERE NOT EXISTS (SELECT 1 FROM album a WHERE a.rowid = t.album)").fetchone()[0],
        tracks_without_artist=db.execute("SELECT count(*) FROM track t WHERE NOT EXISTS (SELECT 1 FROM track_artist ta WHERE ta.track = t.rowid)").fetchone()[0],
        tracks_without_isrc=db.execute("SELECT count(*) FROM track WHERE isrc IS NULL").fetchone()[0],
        # values kept verbatim because they didn't have the encoded shape (expected ≈ 0)
        verbatim_track_sp_id=db.execute("SELECT count(*) FROM track WHERE typeof(sp_id) = 'text'").fetchone()[0],
        verbatim_track_isrc=db.execute("SELECT count(*) FROM track WHERE typeof(isrc) = 'text'").fetchone()[0],
        verbatim_album_sp_id=db.execute("SELECT count(*) FROM album WHERE typeof(sp_id) = 'text'").fetchone()[0],
        verbatim_album_upc=db.execute("SELECT count(*) FROM album WHERE typeof(upc) = 'text'").fetchone()[0],
        verbatim_album_release_date=db.execute("SELECT count(*) FROM album WHERE typeof(release_date) = 'text'").fetchone()[0],
        verbatim_artist_sp_id=db.execute("SELECT count(*) FROM artist WHERE typeof(sp_id) = 'text'").fetchone()[0],
    )
    for k, v in diag.items():
        log.info("stage=build check %s = %d", k, v)
    meta = {
        "schema_version": SCHEMA_VERSION,
        "script_version": SCRIPT_VERSION,
        "dataset": DATASET,
        "dataset_revision": cfg.revision,
        "tier_min_popularity": n,
        "snapshot_from": snap_from,
        "snapshot_to": snap_to,
        "built_at": dt.datetime.now(dt.UTC).isoformat(timespec="seconds"),
        "name_key_fixture_cases": fixture_cases,
        "name_key_fixture_sha256": fixture_sha,
        "python_unicode_version": unicodedata.unidata_version,
        "parts_limit": cfg.parts_limit if cfg.parts_limit is not None else "none",
        # the rescue: how many popularity-0 tracks joined the tier, and by which rule ("off" when not run)
        "count_rescued": rescued,
        "rescue_rule": (f"popularity 0, released >= {rescue_rule['rescue_since']}, an artist with popularity >= {rescue_rule['rescue_artist_popularity']}"
                        if rescue_rule else "off"),
        **{f"count_{k}": v for k, v in counts.items() if k != "rank"},
        **{f"check_{k}": v for k, v in diag.items()},
        **{f"encoding.{k}": v for k, v in ENCODINGS.items()},
    }
    db.executemany("INSERT INTO meta VALUES (?, ?)", [(k, str(v)) for k, v in meta.items()])
    log.info("stage=build ANALYZE")
    db.execute("ANALYZE")
    db.close()
    partial.rename(out)
    size = out.stat().st_size
    log.info("stage=build done: %s, %.2f GB, %.0f s", out, size / 1e9, time.monotonic() - t_build)
    return out


def coverage(db_path: Path, isrc_list: Path) -> dict:
    """How many ISRCs of a list (one per line, e.g. a library's) the catalogue knows."""
    isrcs = {line.strip().upper() for line in isrc_list.read_text().splitlines() if line.strip()}
    db = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    hit = 0
    for isrc in isrcs:
        if db.execute("SELECT 1 FROM track WHERE isrc = ? LIMIT 1", [isrc_encode(isrc)]).fetchone():
            hit += 1
    db.close()
    res = {"isrcs": len(isrcs), "covered": hit, "share": round(hit / len(isrcs), 4) if isrcs else 0.0}
    log.info("stage=coverage %d of %d ISRCs found (%.1f %%)", hit, len(isrcs), 100 * res["share"])
    return res


# ─────────────────────────────────────────────────────────────────────────────────────────────────
# Extras (--extras; owner, 2026-12-11: "Spotify for metadata and discovery … all in different
# datasets, in the most effective compressed and fast way to access them"). Each extra is its own
# SQLite file next to the catalogue, keyed by the catalogue's rowids, so chorus attaches only what
# a feature needs and the catalogue's schema stays version 1. SQLite, not Parquet: every use is an
# index seek (< 1 ms) and chorus already links SQLite; DuckDB can ATTACH these for bulk scans.
# Compactness comes from the encoding, not a codec: floats as exact scaled integers (SQLite stores
# small integers in 1–4 bytes, a REAL always in 8), image URLs as 12-byte ids plus a dictionary.
#
# The extras are downloaded ONCE, for the staging's tier (run them with --min-popularity 1), and a
# file per tier in --extras-tiers is cut from that staging locally (≥ 10 is a subset of ≥ 1).
# ─────────────────────────────────────────────────────────────────────────────────────────────────

EXTRAS_STAGE_SCHEMA = """
CREATE TABLE IF NOT EXISTS ext_feature (track BIGINT, danceability DOUBLE, energy DOUBLE, speechiness DOUBLE,
    acousticness DOUBLE, instrumentalness DOUBLE, liveness DOUBLE, valence DOUBLE, loudness DOUBLE, tempo DOUBLE,
    key INTEGER, mode INTEGER, time_signature INTEGER);
CREATE TABLE IF NOT EXISTS ext_trackinfo (track BIGINT, languages TEXT, has_lyrics INTEGER, original_title TEXT,
    version_title TEXT, artist_roles TEXT);
CREATE TABLE IF NOT EXISTS ext_artist_album (artist BIGINT, album BIGINT, appears_on INTEGER, implicit INTEGER, idx INTEGER);
CREATE TABLE IF NOT EXISTS ext_image (kind INTEGER, owner BIGINT, width INTEGER, height INTEGER, url TEXT);
"""

# Audio features: the 7 unit-interval features × 1e9 and loudness/tempo × 1e6, as integers. The
# values have 3 significant digits (0.00643, 1.23e-05, -15.858), so these grids hold them exactly;
# the build counts any value that doesn't round-trip (meta `inexact_values`, expected 0).
UNIT_FEATURES = ("danceability", "energy", "speechiness", "acousticness", "instrumentalness", "liveness", "valence")
UNIT_SCALE = 1_000_000_000
DB_SCALE = 1_000_000  # loudness (dB) and tempo (BPM)

IMAGE_PREFIX = "https://i.scdn.co/image/"
IMAGE_KINDS = {0: "album", 1: "artist"}


def stage_extras(stager: Stager) -> None:
    """Download the extras for the staging's tier (each table's parts resumable as usual).

    Two rounds. CORE covers the sets fixed when the extras were first staged (`tier_sp`,
    `tier_albums`, `tier_artists`, created once). RESCUE covers whatever joined the tier after
    that: on a staging whose extras predate the rescue, the rescued tracks and their new albums
    and artists. In a fresh run the rescue comes first, CORE already holds everything and the
    RESCUE round finds nothing to read."""
    con = stager.con
    con.execute(EXTRAS_STAGE_SCHEMA)
    # Audio features and track files are keyed by the Spotify track id: join on a sorted copy.
    stager.sorted_table("tier_sp", "SELECT sp_id, rowid FROM track WHERE in_rank ORDER BY sp_id")
    stager.sorted_table("tier_albums", "SELECT DISTINCT rowid FROM need WHERE kind IN ('album', 'rescue_album') ORDER BY 1")
    stager.sorted_table("tier_artists", "SELECT DISTINCT rowid FROM need WHERE kind IN ('artist', 'rescue_artist') ORDER BY 1")
    extras_round(stager, Scope.CORE, "tier_sp", "tier_albums", "tier_artists")
    if not con.execute("SELECT count(*) FROM duckdb_tables() WHERE table_name = 'rescue_tier'").fetchone()[0]:
        return  # no rescue in this staging
    stager.sorted_table("rescue_sp", "SELECT sp_id, rowid FROM track WHERE in_rank AND rowid NOT IN (SELECT rowid FROM tier_sp) ORDER BY sp_id")
    stager.sorted_table("rescue_albums", """SELECT DISTINCT rowid FROM need WHERE kind IN ('album', 'rescue_album')
                                            AND rowid NOT IN (SELECT rowid FROM tier_albums) ORDER BY 1""")
    stager.sorted_table("rescue_artists", """SELECT DISTINCT rowid FROM need WHERE kind IN ('artist', 'rescue_artist')
                                             AND rowid NOT IN (SELECT rowid FROM tier_artists) ORDER BY 1""")
    extras_round(stager, Scope.RESCUE, "rescue_sp", "rescue_albums", "rescue_artists")


def extras_round(stager: Stager, scope: Scope, tracks: str, albums: str, artists: str) -> None:
    """One pass over the extras tables for these sets (staging tables of Spotify track ids +
    rowids, album rowids, artist rowids). A table whose set is empty is not read at all."""
    con = stager.con
    size = {t: con.execute(f"SELECT count(*) FROM {t}").fetchone()[0] for t in (tracks, albums, artists)}
    log.info("stage=%sextras %d tracks, %d albums, %d artists to cover", scope.value, size[tracks], size[albums], size[artists])
    ds = stager.dataset
    f_cols = ", ".join(f"f.{c}" for c in (*UNIT_FEATURES, "loudness", "tempo", "key", "mode", "time_signature"))
    passes = [
        (Stage.FEATURES, "track_audio_features", tracks,
         lambda p: f"""INSERT INTO ext_feature SELECT t.rowid, {f_cols}
                       FROM {stager.src(p)} f JOIN {tracks} t ON t.sp_id = f.track_id WHERE f.null_response = 0"""),
        (Stage.TRACKINFO, "track_files", tracks,
         lambda p: f"""INSERT INTO ext_trackinfo
                       SELECT t.rowid, f.language_of_performance, f.has_lyrics, f.original_title, f.version_title, f.artist_roles
                       FROM {stager.src(p)} f JOIN {tracks} t ON t.sp_id = f.track_id
                       WHERE coalesce(f.language_of_performance, f.original_title, f.version_title, f.artist_roles) IS NOT NULL
                          OR f.has_lyrics IS NOT NULL"""),
        (Stage.ARTIST_ALBUMS, "artist_albums", albums,
         lambda p: f"""INSERT INTO ext_artist_album
                       SELECT s.artist_rowid, s.album_rowid, s.is_appears_on, s.is_implicit_appears_on, s.index_in_album
                       FROM {stager.src(p)} s JOIN {albums} a ON a.rowid = s.album_rowid"""),
        (Stage.ALBUM_IMAGES, "album_images", albums,
         lambda p: f"""INSERT INTO ext_image SELECT 0, s.album_rowid, s.width, s.height, s.url
                       FROM {stager.src(p)} s JOIN {albums} a ON a.rowid = s.album_rowid"""),
        (Stage.ARTIST_IMAGES, "artist_images", artists,
         lambda p: f"""INSERT INTO ext_image SELECT 1, s.artist_rowid, s.width, s.height, s.url
                       FROM {stager.src(p)} s JOIN {artists} a ON a.rowid = s.artist_rowid"""),
    ]
    for stage, table, keys, sql_for in passes:
        if size[keys] == 0:
            log.info("stage=%s nothing to cover: not read", scope.tag(stage))
            continue
        stager.run_parts(stage, stager.limit(ds.parts[table]), sql_for, scope)
    if STOP.is_set():
        raise Stopped("stopped by a signal")


def tier_sets(con, tier: int, staged: int) -> None:
    """(Re)create the rowid sets of one tier, cut from the staging: its tracks, their albums, the
    artists credited on them. They equal what a staging run at that tier would have fetched. The
    rescued tracks belong to the staged tier only (a higher tier is cut by popularity alone)."""
    con.execute(f"""CREATE OR REPLACE TABLE x_tracks AS
                    SELECT t.rowid FROM track t JOIN rank r ON r.track_rowid = t.rowid
                    WHERE t.in_rank AND (r.popularity >= {tier} OR (r.rescued AND {tier} = {staged})) ORDER BY 1""")
    con.execute("CREATE OR REPLACE TABLE x_albums AS SELECT DISTINCT t.album AS rowid FROM track t JOIN x_tracks USING (rowid) ORDER BY 1")
    con.execute("""CREATE OR REPLACE TABLE x_artists AS
                   SELECT DISTINCT ta.artist AS rowid FROM track_artist ta JOIN x_tracks x ON x.rowid = ta.track ORDER BY 1""")


def write_sqlite(path: Path, schema: str, loads: list[tuple[str, str, str]], con, meta: dict, finish: Iterable[str] = ()) -> dict[str, int]:
    """One extras file: schema, then each (table, DuckDB query, INSERT) streamed in batches, then
    `finish` statements (indexes), meta, ANALYZE; written to .partial and renamed when complete."""
    partial = path.with_name(path.name + ".partial")
    partial.unlink(missing_ok=True)
    db = sqlite3.connect(partial, isolation_level=None)
    for pragma in ("journal_mode = OFF", "synchronous = OFF", "cache_size = -500000"):
        db.execute(f"PRAGMA {pragma}")
    db.executescript("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;\n" + schema)
    counts = {}
    for table, sql, insert in loads:
        t0 = time.monotonic()
        total = 0
        db.execute("BEGIN")
        for rows in batches(con, sql):
            db.executemany(insert, rows)
            total += len(rows)
        db.execute("COMMIT")
        counts[table] = counts.get(table, 0) + total
        log.info("stage=extras %s: %s +%d rows (%.0f s)", path.name, table, total, time.monotonic() - t0)
    for stmt in finish:
        db.execute(stmt)
    full = {**meta, **{f"count_{k}": v for k, v in counts.items()}}
    db.executemany("INSERT INTO meta VALUES (?, ?)", [(k, str(v)) for k, v in full.items()])
    db.execute("ANALYZE")
    db.close()
    partial.rename(path)
    log.info("stage=extras wrote %s (%.2f GB)", path, path.stat().st_size / 1e9)
    return counts


def write_extras(cfg: Config, stager: Stager, catalogue: Path) -> list[Path]:
    con = stager.con
    written = []
    for tier in cfg.extras_tiers:
        target = catalogue.with_name(catalogue.name.removesuffix(".db").rsplit("-pop", 1)[0] + f"-pop{tier}.db")
        if cfg.merge_extras and target.exists() and already_merged(target):
            log.info("stage=extras %s already holds the extras: skipped", target.name)
            continue
        tier_sets(con, tier, cfg.min_popularity)
        # Named after the tier's catalogue file: catalogue-<snapshot>-pop<tier>-<dataset>.db
        stem = catalogue.name.removesuffix(".db").rsplit("-pop", 1)[0] + f"-pop{tier}"
        base_meta = {
            "schema_version": SCHEMA_VERSION,
            "script_version": SCRIPT_VERSION,
            "dataset": DATASET,
            "dataset_revision": cfg.revision,
            "tier_min_popularity": tier,
            "catalogue": f"{stem}.db",
            "built_at": dt.datetime.now(dt.UTC).isoformat(timespec="seconds"),
            "keys": "track/album/artist = the catalogue's rowids (the dataset's SQLite rowids)",
        }
        check_disk(cfg, need_bytes=con.execute("SELECT count(*) FROM x_tracks").fetchone()[0] * 80, what=f"the extras for tier {tier}")
        files = [
            write_features(cfg, con, stem, base_meta),
            write_trackinfo(cfg, con, stem, base_meta),
            write_artist_albums(cfg, con, stem, base_meta),
            write_images(cfg, con, stem, base_meta),
        ]
        if cfg.merge_extras:
            merge_extras(catalogue.with_name(f"{stem}.db"), files)
        written += files
    return written


def already_merged(catalogue: Path) -> bool:
    db = sqlite3.connect(f"file:{catalogue}?mode=ro", uri=True)
    try:
        return db.execute("SELECT 1 FROM meta WHERE key = 'extras'").fetchone() is not None
    finally:
        db.close()


def merge_extras(catalogue: Path, extras: Sequence[Path]) -> None:
    """Copy each extras file's tables (and indexes) into its tier's catalogue (owner: "merge
    everything into the same db"), in ONE transaction: a crash rolls back and leaves the catalogue
    as it was, and the extras files are deleted only after the commit. Their meta rows join the
    catalogue's meta prefixed with the dataset name ("features.count_feature")."""
    if not catalogue.exists():
        log.warning("stage=merge %s not found: the extras stay separate files", catalogue)
        return
    db = sqlite3.connect(catalogue, isolation_level=None)
    have = {r[0] for r in db.execute("SELECT name FROM sqlite_master")}
    todo = [e for e in extras if e.exists()]
    if not todo:
        return
    t0 = time.monotonic()
    db.execute("BEGIN IMMEDIATE")
    for i, path in enumerate(todo):
        name = path.name.removesuffix(".db").rsplit("-pop", 1)[1].split("-", 1)[1]  # e.g. "features"
        db.execute(f"ATTACH DATABASE ? AS x{i}", [str(path)])
        objs = db.execute(f"SELECT type, name, sql FROM x{i}.sqlite_master WHERE sql IS NOT NULL AND name <> 'meta' AND substr(name, 1, 7) <> 'sqlite_' ORDER BY type = 'index'").fetchall()
        for kind, obj, sql in objs:
            if obj in have:
                raise SystemExit(f"stage=merge {catalogue.name} already has a {kind} named {obj}: refusing to merge {path.name}")
            db.execute(sql)  # CREATE TABLE / CREATE INDEX, same definition
            if kind == "table":
                db.execute(f'INSERT INTO main."{obj}" SELECT * FROM x{i}."{obj}"')
            have.add(obj)
        db.executemany("INSERT OR REPLACE INTO meta VALUES (?, ?)",
                       [(f"{name}.{k}", v) for k, v in db.execute(f"SELECT key, value FROM x{i}.meta")])
        log.info("stage=merge %s: %d tables/indexes from %s", catalogue.name, len(objs), path.name)
    db.execute("INSERT OR REPLACE INTO meta VALUES ('extras', ?)",
               [",".join(p.name.removesuffix(".db").rsplit("-pop", 1)[1].split("-", 1)[1] for p in todo)])
    db.execute("COMMIT")
    for i in range(len(todo)):
        db.execute(f"DETACH DATABASE x{i}")
    db.execute("ANALYZE")
    db.close()
    for path in todo:
        path.unlink()
    log.info("stage=merge %s: done in %.0f s, now %.2f GB", catalogue.name, time.monotonic() - t0, catalogue.stat().st_size / 1e9)


def extras_path(cfg: Config, stem: str, name: str) -> Path | None:
    path = (cfg.out.parent if cfg.out else cfg.work) / f"{stem}-{name}.db"
    if path.exists():
        log.info("stage=extras %s already exists: kept (delete it to rebuild)", path)
        return None
    return path


def write_features(cfg: Config, con, stem: str, base_meta: dict) -> Path:
    path = extras_path(cfg, stem, "features")
    if path is None:
        return (cfg.out.parent if cfg.out else cfg.work) / f"{stem}-features.db"
    unit = ", ".join(f"CAST(round(f.{c} * {UNIT_SCALE}) AS BIGINT)" for c in UNIT_FEATURES)
    inexact = " + ".join(
        [f"count(*) FILTER (WHERE round(f.{c} * {UNIT_SCALE}) / {UNIT_SCALE} <> f.{c})" for c in UNIT_FEATURES]
        + [f"count(*) FILTER (WHERE round(f.{c} * {DB_SCALE}) / {DB_SCALE} <> f.{c})" for c in ("loudness", "tempo")]
    )
    bad = con.execute(f"SELECT {inexact} FROM ext_feature f JOIN x_tracks x ON x.rowid = f.track").fetchone()[0]
    log.info("stage=extras features: %d values off the integer grid (expected 0)", bad)
    schema = f"""
-- One row per catalogue track that Spotify analysed. Unit-interval features are integers in
-- billionths (value = column / {UNIT_SCALE}); loudness (dB) and tempo (BPM) in millionths
-- (/ {DB_SCALE}). key: 0–11 pitch class (-1 = none), mode: 1 major / 0 minor.
CREATE TABLE feature (
    track INTEGER PRIMARY KEY,
    {", ".join(f"{c} INTEGER" for c in UNIT_FEATURES)},
    loudness INTEGER, tempo INTEGER, key INTEGER, mode INTEGER, time_signature INTEGER
);"""
    write_sqlite(
        path, schema,
        [("feature",
          f"""SELECT f.track, {unit}, CAST(round(f.loudness * {DB_SCALE}) AS BIGINT), CAST(round(f.tempo * {DB_SCALE}) AS BIGINT),
                     f.key, f.mode, f.time_signature
              FROM ext_feature f JOIN x_tracks x ON x.rowid = f.track
              QUALIFY row_number() OVER (PARTITION BY f.track) = 1 ORDER BY f.track""",
          f"INSERT INTO feature VALUES ({', '.join('?' * 13)})")],
        con, {**base_meta, "unit_scale": UNIT_SCALE, "db_scale": DB_SCALE, "inexact_values": bad},
    )
    return path


def write_trackinfo(cfg: Config, con, stem: str, base_meta: dict) -> Path:
    """track_files' small columns: languages ('en', 'en,es'; '' when the list is empty, which
    Spotify uses for "declared, none"), has_lyrics, original/version title, artist roles."""
    path = extras_path(cfg, stem, "trackinfo")
    if path is None:
        return (cfg.out.parent if cfg.out else cfg.work) / f"{stem}-trackinfo.db"
    schema = """
CREATE TABLE track_info (
    track          INTEGER PRIMARY KEY,
    languages      TEXT,     -- ISO 639 codes, comma-joined; 'zxx' = no linguistic content
    has_lyrics     INTEGER,
    original_title TEXT,
    version_title  TEXT
);
-- Spotify's credited roles in order. artist = the catalogue's artist rowid when the artist is in
-- the catalogue, else NULL with the Spotify id kept in sp_id.
CREATE TABLE role (code INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE track_role (
    track    INTEGER NOT NULL,
    position INTEGER NOT NULL,
    artist   INTEGER,
    sp_id    TEXT,
    role     INTEGER NOT NULL REFERENCES role(code),
    PRIMARY KEY (track, position)
) WITHOUT ROWID;"""
    # unnest and generate_subscripts in one select list run in lockstep: element n with index n.
    con.execute("""CREATE OR REPLACE TABLE x_roles AS
        SELECT track, pos - 1 AS position, e.id AS sp_id, e.role AS role FROM (
            SELECT track, unnest(j) AS e, generate_subscripts(j, 1) AS pos FROM (
                SELECT DISTINCT ON (i.track) i.track, from_json(i.artist_roles, '[{"id":"VARCHAR","role":"VARCHAR"}]') AS j
                FROM ext_trackinfo i JOIN x_tracks x ON x.rowid = i.track
                WHERE i.artist_roles IS NOT NULL ORDER BY i.track))""")
    con.execute("CREATE OR REPLACE TABLE x_role_names AS SELECT row_number() OVER (ORDER BY role) AS code, role FROM (SELECT DISTINCT role FROM x_roles WHERE role IS NOT NULL)")
    write_sqlite(
        path, schema,
        [("track_info",
          """SELECT i.track,
                    CASE WHEN i.languages IS NULL THEN NULL
                         ELSE array_to_string(from_json(i.languages, '["VARCHAR"]'), ',') END,
                    i.has_lyrics, i.original_title, nullif(i.version_title, '')
             FROM (SELECT DISTINCT ON (track) * FROM ext_trackinfo i JOIN x_tracks x ON x.rowid = i.track ORDER BY track) i
             ORDER BY i.track""",
          "INSERT INTO track_info VALUES (?,?,?,?,?)"),
         ("role", "SELECT code, role FROM x_role_names ORDER BY code", "INSERT INTO role VALUES (?,?)"),
         ("track_role",
          """SELECT r.track, r.position, a.rowid, CASE WHEN a.rowid IS NULL THEN r.sp_id END, n.code
             FROM x_roles r JOIN x_role_names n ON n.role = r.role LEFT JOIN artist a ON a.sp_id = r.sp_id
             ORDER BY r.track, r.position""",
          "INSERT INTO track_role VALUES (?,?,?,?,?)")],
        con, base_meta,
        finish=["CREATE INDEX track_role_by_artist ON track_role(artist) WHERE artist IS NOT NULL"],
    )
    return path


def write_artist_albums(cfg: Config, con, stem: str, base_meta: dict) -> Path:
    """Who appears on the tier's albums, including "appears on" credits (compilations, features):
    the artist graph's album edges. artist may be outside the catalogue's artist table."""
    path = extras_path(cfg, stem, "artist-albums")
    if path is None:
        return (cfg.out.parent if cfg.out else cfg.work) / f"{stem}-artist-albums.db"
    schema = """
CREATE TABLE artist_album (
    album      INTEGER NOT NULL,
    artist     INTEGER NOT NULL,
    appears_on INTEGER NOT NULL,  -- 1: the artist appears on it (not one of its album artists)
    implicit   INTEGER NOT NULL,  -- 1: inferred by Spotify from track credits
    idx        INTEGER,           -- the dataset's index_in_album
    PRIMARY KEY (album, artist)
) WITHOUT ROWID;"""
    write_sqlite(
        path, schema,
        [("artist_album",
          """SELECT s.album, s.artist, min(s.appears_on), min(s.implicit), min(s.idx)
             FROM ext_artist_album s JOIN x_albums x ON x.rowid = s.album
             GROUP BY s.album, s.artist ORDER BY s.album, s.artist""",
          "INSERT INTO artist_album VALUES (?,?,?,?,?)")],
        con, base_meta,
        finish=["CREATE INDEX artist_album_by_artist ON artist_album(artist, album)"],
    )
    return path


def write_images(cfg: Config, con, stem: str, base_meta: dict) -> Path:
    """Image URLs, rebuilt exactly on read. A Spotify CDN URL is IMAGE_PREFIX + 40 hex; the first
    16 hex ("head") encode the image family and size (e.g. ab67616d0000b273 = album 640×640) and
    the last 24 identify the picture, shared by its sizes. So a picture is one row: a 12-byte id
    plus a bitmask over the `image_head` dictionary (heads seen ≥ 1000 times with one size). URLs
    of any other shape are kept as 20 raw bytes (`image_raw`) or, failing that, verbatim (`image_url`)."""
    path = extras_path(cfg, stem, "images")
    if path is None:
        return (cfg.out.parent if cfg.out else cfg.work) / f"{stem}-images.db"
    hexurl = f"regexp_matches(url, '^{IMAGE_PREFIX.replace('.', '[.]')}[0-9a-f]{{40}}$')"
    con.execute(f"""CREATE OR REPLACE TABLE x_img AS
        SELECT DISTINCT i.kind, i.owner, i.width, i.height, i.url FROM ext_image i
        WHERE (i.kind = 0 AND i.owner IN (SELECT rowid FROM x_albums)) OR (i.kind = 1 AND i.owner IN (SELECT rowid FROM x_artists))""")
    # The dictionary: frequent heads whose size never varies; at most 62 so a bitmask fits.
    con.execute(f"""CREATE OR REPLACE TABLE x_heads AS
        SELECT row_number() OVER (ORDER BY n DESC, head) - 1 AS code, head, width, height FROM (
            SELECT substr(url, {len(IMAGE_PREFIX) + 1}, 16) AS head, min(width) AS width, min(height) AS height, count(*) AS n
            FROM x_img WHERE {hexurl}
            GROUP BY 1 HAVING count(DISTINCT (width, height)) = 1 AND count(*) >= {cfg.image_head_min})
        QUALIFY code < 62""")
    tail = f"substr(i.url, {len(IMAGE_PREFIX) + 17}, 24)"
    con.execute(f"""CREATE OR REPLACE TABLE x_img_coded AS
        SELECT i.*, h.code FROM x_img i LEFT JOIN x_heads h ON {hexurl} AND h.head = substr(i.url, {len(IMAGE_PREFIX) + 1}, 16)""")
    total = con.execute("SELECT count(*) FROM x_img").fetchone()[0]
    schema = f"""
-- URL = '{IMAGE_PREFIX}' || head || hex(id), one URL per bit set in `heads` (bit n = code n).
CREATE TABLE image_head (code INTEGER PRIMARY KEY, head TEXT NOT NULL, width INTEGER, height INTEGER);
CREATE TABLE image (
    kind  INTEGER NOT NULL,  -- 0 album, 1 artist
    owner INTEGER NOT NULL,  -- the album's or artist's rowid
    id    BLOB    NOT NULL,  -- 12 bytes: the URL's last 24 hex
    heads INTEGER NOT NULL,  -- bitmask over image_head.code
    PRIMARY KEY (kind, owner, id)
) WITHOUT ROWID;
-- Hex URLs with a head outside the dictionary: URL = prefix || hex(hash).
CREATE TABLE image_raw (kind INTEGER NOT NULL, owner INTEGER NOT NULL, hash BLOB NOT NULL, width INTEGER, height INTEGER,
                        PRIMARY KEY (kind, owner, hash)) WITHOUT ROWID;
-- Anything else, verbatim.
CREATE TABLE image_url (kind INTEGER NOT NULL, owner INTEGER NOT NULL, url TEXT NOT NULL, width INTEGER, height INTEGER,
                        PRIMARY KEY (kind, owner, url)) WITHOUT ROWID;"""
    counts = write_sqlite(
        path, schema,
        [("image_head", "SELECT code, head, width, height FROM x_heads ORDER BY code", "INSERT INTO image_head VALUES (?,?,?,?)"),
         ("image",
          f"""SELECT i.kind, i.owner, unhex({tail}), CAST(bit_or(CAST(1 AS BIGINT) << i.code) AS BIGINT)
              FROM x_img_coded i WHERE i.code IS NOT NULL GROUP BY i.kind, i.owner, {tail} ORDER BY 1, 2, 3""",
          "INSERT INTO image VALUES (?,?,?,?)"),
         ("image_raw",
          f"""SELECT i.kind, i.owner, unhex(substr(i.url, {len(IMAGE_PREFIX) + 1}, 40)), min(i.width), min(i.height)
              FROM x_img_coded i WHERE i.code IS NULL AND {hexurl.replace('url', 'i.url')} GROUP BY 1, 2, 3 ORDER BY 1, 2, 3""",
          "INSERT INTO image_raw VALUES (?,?,?,?,?)"),
         ("image_url",
          f"""SELECT i.kind, i.owner, i.url, min(i.width), min(i.height) FROM x_img_coded i
              WHERE i.code IS NULL AND NOT {hexurl.replace('url', 'i.url')} GROUP BY 1, 2, 3 ORDER BY 1, 2, 3""",
          "INSERT INTO image_url VALUES (?,?,?,?,?)")],
        con, {**base_meta, "image_prefix": IMAGE_PREFIX, "source_urls": total},
    )
    # Exactness: rebuild every URL from the file and compare with the source set.
    db = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    rebuilt = db.execute(
        """SELECT (SELECT count(*) FROM image i JOIN image_head h ON (i.heads >> h.code) & 1)
                + (SELECT count(*) FROM image_raw) + (SELECT count(*) FROM image_url)"""
    ).fetchone()[0]
    db.close()
    if rebuilt != total:
        raise SystemExit(f"images: {rebuilt} URLs rebuilt from {path.name}, the source has {total}")
    log.info("stage=extras images: %d URLs stored as %d pictures + %d raw + %d verbatim, all rebuilt exactly",
             total, counts.get("image", 0), counts.get("image_raw", 0), counts.get("image_url", 0))
    return path


# ─────────────────────────────────────────────────────────────────────────────────────────────────


def parse_args(argv: Sequence[str] | None) -> Config:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0], formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--min-popularity", type=int, required=True, help="the tier: keep tracks with popularity ≥ N (1 or 10)")
    ap.add_argument("--work", type=Path, required=True, help="work dir: manifest cache, staging DuckDB, state (resumable)")
    ap.add_argument("--out", type=Path, help="the catalogue file (default: <work>/catalogue-<snapshot>-pop<N>.db)")
    ap.add_argument("--parts", type=int, help="read at most N parts per table (smoke tests; the result is partial)")
    ap.add_argument("--workers", type=int, default=3, help="parts read at once (be polite: 2–4)")
    ap.add_argument("--min-free-gb", type=float, default=4.0, help="stop when the work disk would go under this")
    ap.add_argument("--memory-limit", default="3GB", help="DuckDB memory limit")
    ap.add_argument("--base", help="dataset root: a URL (default: the Hugging Face mirror at --revision) or a local dir (tests)")
    ap.add_argument("--revision", default=DEFAULT_REVISION, help="dataset revision (git sha or 'main')")
    ap.add_argument("--key-fixture", type=Path, default=None, help="the name-key fixture (default: found from the repo layout)")
    ap.add_argument("--isrc-list", type=Path, help="after the build, report how many of these ISRCs (one per line) are covered")
    ap.add_argument("--extras", action="store_true",
                    help="also download the extra datasets (audio features, track info, artist–album links, images) and write them as separate files")
    ap.add_argument("--extras-tiers", default=None,
                    help="comma-separated tiers to write extras files for (default: --min-popularity); each must be ≥ it")
    ap.add_argument("--separate-extras", action="store_true", help="keep the extras as separate files instead of merging them into the catalogue")
    rescue = ap.add_mutually_exclusive_group()
    rescue.add_argument("--rescue", dest="rescue", action="store_true", default=None,
                        help=f"add the popularity-0 tracks released in the scrape window by an artist with popularity ≥ "
                             f"--rescue-artist-popularity (default: on for tier {RESCUE_DEFAULT_TIER} only)")
    rescue.add_argument("--no-rescue", dest="rescue", action="store_false")
    ap.add_argument("--rescue-since", help="YYYY-MM: the window's first month (default: the month the scrape began)")
    ap.add_argument("--rescue-artist-popularity", type=int, default=RESCUE_ARTIST_POPULARITY,
                    help=f"the credited artists' highest popularity must reach this (default {RESCUE_ARTIST_POPULARITY})")
    ap.add_argument("--image-head-min", type=int, default=1000, help=argparse.SUPPRESS)  # tests: small dictionaries
    ap.add_argument("--stop-after-parts", type=int, help=argparse.SUPPRESS)  # tests: simulate an interruption
    a = ap.parse_args(argv)
    if a.rescue_since is not None and not (len(a.rescue_since) == 7 and a.rescue_since[4] == "-"
                                           and a.rescue_since[:4].isdigit() and a.rescue_since[5:].isdigit()):
        ap.error(f"--rescue-since {a.rescue_since!r}: expected YYYY-MM")
    base = a.base or f"https://huggingface.co/datasets/{DATASET}/resolve/{a.revision}"
    return Config(
        base=base,
        revision=a.revision if is_remote(base) else "local",
        min_popularity=a.min_popularity,
        work=a.work.resolve(),
        out=a.out.resolve() if a.out else None,
        parts_limit=a.parts,
        workers=max(1, a.workers),
        min_free_gb=a.min_free_gb,
        memory_limit=a.memory_limit,
        fixture=a.key_fixture or default_fixture_path(),
        isrc_list=a.isrc_list,
        stop_after_parts=a.stop_after_parts,
        extras=a.extras,
        image_head_min=a.image_head_min,
        merge_extras=not a.separate_extras,
        extras_tiers=extras_tiers(a.extras_tiers, a.min_popularity),
        rescue=a.min_popularity == RESCUE_DEFAULT_TIER if a.rescue is None else a.rescue,
        rescue_since=a.rescue_since,
        rescue_artist_popularity=a.rescue_artist_popularity,
    )


def extras_tiers(spec: str | None, staged: int) -> tuple[int, ...]:
    tiers = tuple(sorted({int(x) for x in spec.split(",")})) if spec else (staged,)
    if any(t < staged for t in tiers):
        raise SystemExit(f"--extras-tiers {spec}: a tier below the staged {staged} would need rows that were never downloaded")
    return tiers


def main(argv: Sequence[str] | None = None) -> int:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(message)s", datefmt="%Y-%m-%dT%H:%M:%S")
    cfg = parse_args(argv)
    cfg.work.mkdir(parents=True, exist_ok=True)
    t0 = time.monotonic()
    log.info("catalogue-prepare %s: tier popularity ≥ %d, work %s, source %s", SCRIPT_VERSION, cfg.min_popularity, cfg.work, cfg.base)

    def on_signal(signum, _frame):
        log.warning("signal %d: finishing the parts in flight, then stopping (rerun resumes)", signum)
        STOP.set()

    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)

    cases, sha = check_key_fixture(cfg.fixture)
    log.info("stage=fixture the Python name keys match the Rust fixture (%d cases, %s)", cases, cfg.fixture.name)
    try:
        check_disk(cfg, what="the download")
        dataset = Dataset(cfg.base, load_manifest(cfg.base, cfg.work))
        stager = Stager(cfg, dataset)
        for stage in (stager.ranking, stager.tracks, stager.albums, stager.credits, stager.artists, stager.genres):
            stage()
        stager.rescue()
        out = build(cfg, stager, cases, sha)
        if cfg.extras:
            stage_extras(stager)
            for path in write_extras(cfg, stager, out):
                log.info("stage=extras %s: %s", "merged" if cfg.merge_extras else "ready", path)
        stager.con.close()
        if cfg.isrc_list:
            coverage(out, cfg.isrc_list)
    except Stopped as e:
        log.error("stopped: %s", e)
        return 3
    log.info("all stages done in %.0f s", time.monotonic() - t0)
    return 0


if __name__ == "__main__":
    sys.exit(main())
