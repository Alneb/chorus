#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "scipy>=1.14", "pyarrow>=18"]
# ///
"""Make the song file (docs/design/DISCOVERY.md, "Songs from the song file"): which songs the same people play.

    music-map.py listens WORK --files 40     # ListenBrainz's public dump: what people play
    song-map.py build WORK song-map.db       # the song file
    chorusd serve --music-map map.db --song-map song-map.db

`music-map.py update` does both. Nothing of this server or its users goes in. A song needs 15 listeners among the
strangers of the public data, and has 128 numbers that sum up over all of them: no person can be told from it.
Its listeners are counted only to tell an artist's best known songs. Nothing of Spotify's is read.

Needs about 4 GB of memory for 40 files, and some ten minutes.
Data: ListenBrainz (CC0), https://metabrainz.org/datasets
"""

import argparse
import hashlib
import json
import os
import random
import sqlite3
import time
from pathlib import Path

os.environ.setdefault("OPENBLAS_NUM_THREADS", "2")

SCHEMA_VERSION = "2"
# A song counts for somebody who played it twice, and is in the file from so many listeners on.
PLAYED, LISTENERS = 2, 15
# Numbers of each song. 64 to 256 found equally many right songs (docs/design/DISCOVERY.md).
FACTORS = 128
# So many songs with the most listeners count as songs everybody knows.
FAMOUS = 2000
FILES = 40
# People with fewer songs than this count as if they had so many.
PERSON_SONGS = 30
OTHER_VERSION = r"(?i)\b(live|vivo|directo|demo|remix|karaoke|instrumental|interlude|skit|intro|outro|commentary)\b"
# What makes two titles of an artist one song: without brackets, a part after a dash, guests, spaces and marks.
PLAIN = (r"\s*[(\[].*$", r"\s+-\s+.*$", r"\s+(feat|ft)\.?\s.*$", r"[\s'’.,!?\-]+")


def say(*what: object) -> None:
    print(time.strftime("%H:%M:%S"), *what, flush=True)


def numbered(column):
    """A number for each text of a column, the same in every file."""
    import numpy as np

    d = column.combine_chunks().dictionary_encode()
    of = [int.from_bytes(hashlib.blake2b((x or "").encode(), digest_size=8).digest(), "little", signed=True) for x in d.dictionary.to_pylist()]
    return np.array(of, np.int64)[d.indices.to_numpy(zero_copy_only=False)]


def one_file(work: Path, stem: str):
    """A file's people and songs: (person, song, plays) and what each recording is; other versions left out."""
    import numpy as np
    import pyarrow.compute as pc
    import pyarrow.parquet as pq

    art = pq.read_table(work / f"art-{stem}.parquet", columns=["r", "a", "n", "t"])
    title = pc.fill_null(art["t"], "")
    good = ~pc.match_substring_regex(title, OTHER_VERSION).to_numpy(zero_copy_only=False).astype(bool)
    good &= pc.not_equal(pc.fill_null(art["a"], ""), "").to_numpy(zero_copy_only=False).astype(bool)
    plain = pc.utf8_lower(title)
    for pattern in PLAIN:
        shorter = pc.replace_substring_regex(plain, pattern, "")
        plain = pc.if_else(pc.equal(shorter, ""), plain, shorter)
    with np.errstate(over="ignore"):
        song = numbered(art["a"]) * np.int64(1000003) ^ numbered(plain)
    played = pq.read_table(work / f"song-{stem}.parquet")
    u, s, p = (played[c].to_numpy() for c in "usp")
    some = (p >= PLAYED) & good[s]
    return art, song, u[some], s[some], p[some]


def songs_of(u, song, p):
    """People x songs, a song once whatever its recordings, by the logarithm of the plays."""
    import numpy as np

    order = np.lexsort((song, u))
    u, song, p = u[order], song[order], p[order]
    at = np.flatnonzero(np.r_[True, (u[1:] != u[:-1]) | (song[1:] != song[:-1])]) if len(u) else np.zeros(0, np.int64)
    return u[at], song[at], np.log1p(np.add.reduceat(p, at)).astype(np.float32) if len(u) else np.zeros(0, np.float32)


def known_songs(work: Path, stems: list[str], least: int):
    """The songs with enough listeners, and how many each has."""
    import numpy as np

    ids, counts = np.zeros(0, np.int64), np.zeros(0, np.int64)
    for stem in stems:
        _, song, u, s, p = one_file(work, stem)
        own, n = np.unique(songs_of(u, song[s], p)[1], return_counts=True)
        ids, back = np.unique(np.concatenate([ids, own]), return_inverse=True)
        counts = np.bincount(back, np.concatenate([counts, n])).astype(np.int64)
    return ids[counts >= least], counts[counts >= least]


def read(work: Path, stems: list[str], ids):
    """People x known songs, and of each song the recording most people play, with its names."""
    import numpy as np
    import pyarrow as pa
    import scipy.sparse as sp

    rows, people, called = [], 0, None
    for stem in stems:
        art, song, u, s, p = one_file(work, stem)
        at = np.searchsorted(ids, song).clip(0, len(ids) - 1)
        has = ids[at] == song
        u, s, p = (x[has[s]] for x in (u, s, p))
        # How many people play each recording, as each pair of them is there once.
        heard = np.bincount(s, minlength=art.num_rows)
        few = np.flatnonzero(heard)
        names = art.take(pa.array(few)).append_column("s", pa.array(at[few])).append_column("c", pa.array(heard[few]))
        called = names if called is None else pa.concat_tables([called, names])
        called = called.group_by(["s", "r", "a"]).aggregate([("n", "min"), ("t", "min"), ("c", "sum")])
        called = called.rename_columns({"n_min": "n", "t_min": "t", "c_sum": "c"}).select(["r", "a", "n", "t", "s", "c"])
        who, u = np.unique(u, return_inverse=True)
        u, own, w = songs_of(u, at[s], p)
        rows.append((u.astype(np.int32) + people, own.astype(np.int32), w))
        people += len(who)
    u, s, w = (np.concatenate(x) for x in zip(*rows, strict=True))
    del rows
    called = called.sort_by([("s", "ascending"), ("c", "descending"), ("r", "ascending")])
    first = np.unique(called["s"].to_numpy(), return_index=True)[1]
    return sp.csr_matrix((w, (u, s)), (people, len(ids)), dtype=np.float32), called.take(pa.array(first))


def vectors(given: list, factors: int):
    """Each song's numbers: songs that the same people play have like ones. In 8 bits, with what one of them is worth.
    The matrix is taken out of `given`, for the memory."""
    import numpy as np
    import scipy.sparse as sp
    from scipy.sparse.linalg import svds

    x = given.pop()
    # Nobody's taste counts for more because they play much.
    much = 1 / np.sqrt(np.maximum(np.diff(x.indptr), PERSON_SONGS) / PERSON_SONGS)
    length = np.sqrt(np.asarray(x.multiply(x).sum(0)).ravel())
    y = (sp.diags(much.astype(np.float32)) @ x @ sp.diags((1 / (length + 0.6)).astype(np.float32))).tocsr()
    del x
    _, strength, v = svds(y, k=min(factors, min(y.shape) - 1), random_state=1)
    v = (v.T * np.sqrt(strength / strength.max())).astype(np.float32)
    # The same data make the same file: a direction has no sign of its own.
    v *= np.where(v[np.abs(v).argmax(0), np.arange(v.shape[1])] < 0, -1, 1).astype(np.float32)
    unit = np.abs(v).max(1) / 127 + 1e-12
    return np.rint(v / unit[:, None]).astype(np.int8), unit


def chosen(work: Path, files: int) -> list[str]:
    stems = sorted(p.stem.removeprefix("song-") for p in work.glob("song-*.parquet"))
    stems = [s for s in stems if (work / f"art-{s}.parquet").exists()]
    return sorted(random.Random(5).sample(stems, min(files, len(stems))))


def build(work: Path, out: Path, files: int = FILES, least: int = LISTENERS, factors: int = FACTORS) -> None:
    import numpy as np

    stems = chosen(work, files)
    ids, listeners = known_songs(work, stems, least)
    say(len(stems), "files:", len(ids), "songs with", least, "listeners")
    x, called = read(work, stems, ids)
    people, given = x.shape[0], [x]
    del x
    say(people, "people")
    v, unit = vectors(given, factors)
    say("songs compared")
    artist_of = called["a"].to_pylist()
    number = {a: i for i, a in enumerate(sorted(set(artist_of)), 1)}
    artist = np.array([number[a] for a in artist_of])
    order = np.lexsort((ids, -listeners, artist))
    recording, credit, title = (called[c].to_pylist() for c in ("r", "n", "t"))
    new = out.with_suffix(".tmp")
    new.unlink(missing_ok=True)
    db = sqlite3.connect(new)
    db.executescript("""
        PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
        CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
        CREATE TABLE artist (id INTEGER PRIMARY KEY, mbid TEXT NOT NULL UNIQUE);
        -- By artist, the best known song first; `share`: its listeners, of those of the artist's best known one.
        -- `famous`: 1 for the songs everybody knows.
        -- `v`: a signed byte for each factor, each worth `unit`.
        CREATE TABLE song (id INTEGER PRIMARY KEY, artist INTEGER NOT NULL, mbid TEXT NOT NULL, title TEXT NOT NULL,
            credit TEXT NOT NULL, share REAL NOT NULL, famous INTEGER NOT NULL, unit REAL NOT NULL, v BLOB NOT NULL);""")
    db.executemany("INSERT INTO artist VALUES (?, ?)", [(i, a) for a, i in number.items()])
    most = np.zeros(len(number) + 1)
    np.maximum.at(most, artist, listeners)
    famous = np.zeros(len(ids), bool)
    famous[np.argsort(-listeners, kind="stable")[:FAMOUS]] = True
    db.executemany(
        "INSERT INTO song VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        ((i, int(artist[k]), recording[k], title[k], credit[k] or "", round(listeners[k] / most[artist[k]], 4), int(famous[k]), float(unit[k]), v[k].tobytes())
         for i, k in enumerate(order.tolist(), 1)),
    )  # fmt: skip
    index = work / "files.json"
    dump = json.loads(index.read_text())["url"].split("/")[-2] if index.exists() else ""
    meta = {"schema_version": SCHEMA_VERSION, "dump": dump, "songs": len(ids), "artists": len(number), "listeners": people,
            "factors": v.shape[1], "files": len(stems), "made": time.strftime("%Y-%m-%d"), "from": "ListenBrainz"}  # fmt: skip
    db.executemany("INSERT INTO meta VALUES (?, ?)", [(k, str(value)) for k, value in meta.items()])
    db.executescript("CREATE INDEX song_by_artist ON song(artist); ANALYZE;")
    db.commit()
    db.close()
    new.replace(out)
    say(out, round(out.stat().st_size / 1e6), "MB")


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    one = p.add_subparsers(dest="step", required=True).add_parser("build", help="make the song file from the counted listens")
    one.add_argument("work", type=Path)
    one.add_argument("out", type=Path)
    one.add_argument("--files", type=int, default=FILES, help=f"use so many of them (default {FILES})")
    one.add_argument("--listeners", type=int, default=LISTENERS, help=f"leave out songs with fewer (default {LISTENERS})")
    a = p.parse_args()
    build(a.work, a.out, a.files, a.listeners)


if __name__ == "__main__":
    main()
