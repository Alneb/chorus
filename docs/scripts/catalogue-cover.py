#!/usr/bin/env python3
"""What the Spotify catalogue file can tell discovery about one library and its listens.

    python3 catalogue-cover.py ask --library chorus.db [--listens listens.zip] > q.json
    jq '{isrcs, library, played}' q.json | python3 catalogue-cover.py answer --catalogue catalogue-…-pop1.db > a.json
    python3 catalogue-cover.py report q.json a.json

How much of the songs, artists and listening the file knows, and what each Discover shelf could be
filled with from it (missing albums, co-credited artists, artists of the same genres), with how long
each question takes (docs/history/REFACTOR-discovery-unified.md).

Three steps because the two files are often on two machines. `answer` needs nothing but Python, reads
its questions (name keys and ISRCs, no counts or times) from standard input, opens the catalogue
read-only, writes no file and answers with numbers. `report` prints **totals only**: no names, no titles,
no paths, so it can be shared.
"""

from __future__ import annotations

import argparse
import collections
import importlib.util
import json
import sqlite3
import statistics
import sys
import time
import zipfile
from collections.abc import Iterable
from pathlib import Path

# An artist heard this often is a favourite worth a shelf (chorus-store/src/artist_graph.rs).
ENOUGH_LISTENS = 5
# More credits than this is "Various Artists", not somebody's neighbours.
HUGE = 20_000


def load_prepare():
    """catalogue-prepare.py's name keys and encodings (its module name has a dash)."""
    spec = importlib.util.spec_from_file_location("catalogue_prepare", Path(__file__).resolve().parent / "catalogue-prepare.py")
    mod = importlib.util.module_from_spec(spec)
    sys.modules["catalogue_prepare"] = mod
    spec.loader.exec_module(mod)
    return mod


def share(part: int, whole: int) -> str:
    return f"{part} of {whole} ({100 * part / whole:.1f} %)" if whole else "none to look for"


def spread(xs: Iterable[float], unit: str = "") -> str:
    xs = sorted(xs)
    if not xs:
        return "none"
    return f"median {statistics.median(xs):.4g}{unit}, p95 {xs[int(0.95 * (len(xs) - 1))]:.4g}{unit}, max {xs[-1]:.4g}{unit}"


def listened(zip_path: Path) -> collections.Counter[str]:
    """Listens by main artist name in a ListenBrainz export."""
    out: collections.Counter[str] = collections.Counter()
    with zipfile.ZipFile(zip_path) as z:
        for name in (n for n in z.namelist() if n.endswith((".json", ".jsonl"))):
            for line in z.open(name):
                if not line.strip():
                    continue
                doc = json.loads(line)
                for listen in doc if isinstance(doc, list) else [doc]:
                    if "track_metadata" in listen:
                        out[listen["track_metadata"]["artist_name"]] += 1
    return out


def ask(library: Path, listens: Path | None) -> dict:
    """The questions as keys, and what only `report` needs (how often each was played)."""
    keys = load_prepare()
    lib = sqlite3.connect(f"{library.resolve().as_uri()}?mode=ro", uri=True)
    isrcs = [r[0] for r in lib.execute("SELECT DISTINCT isrc FROM recording WHERE isrc IS NOT NULL AND hidden = 0")]
    albums: dict[str, set[str]] = collections.defaultdict(set)
    for name, title in lib.execute(
        """SELECT p.credited_as, a.text FROM release_group g JOIN artist_credit_part p ON p.credit_id = g.credit_id AND p.position = 0
           JOIN release_alias a ON a.release_id = g.default_release_id"""):
        albums[keys.artist_key(name)].add(keys.text_key(title))
    own = {keys.artist_key(r[0]) for r in lib.execute(
        """SELECT DISTINCT p.credited_as FROM recording r JOIN artist_credit_part p ON p.credit_id = r.credit_id AND p.position = 0
           WHERE r.hidden = 0""")} | set(albums)
    heard: collections.Counter[str] = collections.Counter()
    for name, n in (listened(listens) if listens else {}).items():
        heard[keys.artist_key(name)] += n
    favourites = sorted(k for k, n in heard.items() if k and n >= ENOUGH_LISTENS)
    return {
        "songs": lib.execute("SELECT count(*) FROM recording WHERE hidden = 0").fetchone()[0],
        "listens": sum(heard.values()),
        "weights": [heard[k] for k in favourites],
        "isrcs": [keys.isrc_encode(i) for i in isrcs],
        "library": [[k, sorted(albums.get(k, ()))] for k in sorted(own) if k],
        "played": [[k, []] for k in favourites],
    }


class Catalogue:
    """`answer`: numbers only, one indexed question at a time."""

    def __init__(self, path: Path) -> None:
        self.db = sqlite3.connect(f"{path.resolve().as_uri()}?mode=ro", uri=True)

    def timed(self, sql: str, args: list) -> tuple[list, float]:
        at = time.perf_counter()
        rows = self.db.execute(sql, args).fetchall()
        return rows, (time.perf_counter() - at) * 1000

    def song(self, isrc: int | str) -> dict | None:
        (popularity, some), = self.db.execute("SELECT max(popularity), min(rowid) FROM track WHERE isrc = ?", [isrc])
        if some is None:
            return None
        feature = self.db.execute("SELECT 1 FROM feature WHERE track = ?", [some]).fetchone()
        return {"popularity": popularity, "feature": bool(feature)}

    def albums(self, artist: int) -> set[str]:
        return {r[0] for r in self.db.execute(
            """SELECT DISTINCT al.name_key FROM artist_album e JOIN album al ON al.rowid = e.album JOIN album_type ty ON ty.code = al.type
               WHERE e.artist = ? AND e.appears_on = 0 AND ty.name = 'album'""", [artist])}

    def artist(self, key: str, owned: list[str]) -> dict:
        named = self.db.execute("SELECT rowid, followers FROM artist WHERE name_key = ? ORDER BY followers DESC", [key]).fetchall()
        out: dict = {"same_name": len(named)}
        if len(named) > 1:
            # Told apart by an album of theirs in the library, or (a guess) by having most of the followers.
            by_album = [a for a, _ in named if self.albums(a) & set(owned)]
            out |= {"by_album": len(by_album), "dominant": named[0][1] >= 20 * max(1, named[1][1])}
            named = [(a, 0) for a in by_album]
        if len(named) != 1:
            return out
        a = named[0][0]
        out["sure"] = True
        out["genres"] = self.db.execute("SELECT count(*) FROM artist_genre WHERE artist = ?", [a]).fetchone()[0]
        at = time.perf_counter()
        names = self.albums(a)
        ms = (time.perf_counter() - at) * 1000
        out |= {"albums": len(names), "owned": len(names & set(owned)), "albums_ms": ms}
        credits = self.db.execute("SELECT count(*) FROM (SELECT 1 FROM track_artist WHERE artist = ? LIMIT ?)", [a, HUGE]).fetchone()[0]
        if credits < HUGE:
            rows, ms = self.timed(
                """SELECT o.artist FROM track_artist m JOIN track_artist o ON o.track = m.track AND o.artist <> m.artist
                   WHERE m.artist = ? GROUP BY 1 HAVING count(*) >= 2""", [a])
            out |= {"credited": len(rows), "credited_ms": ms}
        rows, ms = self.timed(
            """SELECT count(*) FROM (SELECT o.artist FROM artist_genre m JOIN artist_genre o ON o.genre = m.genre AND o.artist <> m.artist
               WHERE m.artist = ? GROUP BY 1 HAVING count(*) >= 2)""", [a])
        return out | {"alike": rows[0][0], "alike_ms": ms}

    def answer(self, q: dict) -> dict:
        meta = dict(self.db.execute("SELECT key, value FROM meta"))
        plain = ("schema_version", "tier_min_popularity", "snapshot_from", "snapshot_to")
        return {
            "meta": {k: v for k, v in sorted(meta.items()) if k in plain or k.startswith("count_")},
            "isrcs": [self.song(i) for i in q["isrcs"]],
            "library": [self.artist(k, owned) for k, owned in q["library"]],
            "played": [self.artist(k, owned) for k, owned in q["played"]],
        }


def report(q: dict, a: dict) -> list[tuple[str, str]]:
    out = [(f"catalogue {k}", v) for k, v in a["meta"].items()]
    found = [s for s in a["isrcs"] if s]
    out += [
        ("library songs with an ISRC", share(len(q["isrcs"]), q["songs"])),
        ("of those, in the catalogue", share(len(found), len(q["isrcs"]))),
        ("their popularity", spread(s["popularity"] for s in found)),
        ("with audio features", share(sum(s["feature"] for s in found), len(found))),
    ]
    for what in ("library", "played"):
        all_ = a[what]
        if not all_:
            continue
        single = [x for x in all_ if x.get("sure")]
        several = [x for x in all_ if x["same_name"] > 1]
        out += [
            (f"{what} artists in the catalogue by name", share(sum(x["same_name"] > 0 for x in all_), len(all_))),
            (f"{what} artists with exactly one of that name", share(sum(x["same_name"] == 1 for x in all_), len(all_))),
            (f"{what}: of several, one told by an album", share(sum(x["by_album"] == 1 for x in several), len(several))),
            (f"{what}: of several, one with 20 times the followers", share(sum(x["dominant"] for x in several), len(several))),
            (f"{what}: told for sure", share(len(single), len(all_))),
            (f"{what}: with a genre (of those)", share(sum(x["genres"] > 0 for x in single), len(single))),
            (f"{what}: albums per artist", spread(x["albums"] for x in single)),
            (f"{what}: artists credited together on two songs", spread(x["credited"] for x in single if "credited" in x)),
            (f"{what}: with at least one such artist", share(sum(x.get("credited", 0) > 0 for x in single), len(single))),
            (f"{what}: artists sharing two genres", spread(x["alike"] for x in single)),
            (f"{what}: with at least one such artist by genre", share(sum(x["alike"] > 0 for x in single), len(single))),
            *((f"{what}: time for {k}", spread((x[k] for x in single if k in x), " ms")) for k in ("albums_ms", "credited_ms", "alike_ms")),
        ]
    owners = [x for x in a["library"] if x.get("owned")]
    out += [
        ("artists with an album both here and there", str(len(owners))),
        ("their albums the library lacks", spread(x["albums"] - x["owned"] for x in owners)),
    ]
    if a["played"]:
        named = sum(n for n, x in zip(q["weights"], a["played"], strict=True) if x["same_name"])
        sure = sum(n for n, x in zip(q["weights"], a["played"], strict=True) if x.get("sure"))
        out += [("listens by an artist the catalogue names", share(named, q["listens"])),
                ("listens by an artist told for sure", share(sure, q["listens"]))]
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    steps = ap.add_subparsers(dest="step", required=True)
    p = steps.add_parser("ask")
    p.add_argument("--library", type=Path, required=True)
    p.add_argument("--listens", type=Path)
    p = steps.add_parser("answer")
    p.add_argument("--catalogue", type=Path, required=True)
    p = steps.add_parser("report")
    p.add_argument("questions", type=Path)
    p.add_argument("answers", type=Path)
    a = ap.parse_args()
    if a.step == "ask":
        json.dump(ask(a.library, a.listens), sys.stdout)
    elif a.step == "answer":
        json.dump(Catalogue(a.catalogue).answer(json.load(sys.stdin)), sys.stdout)
    else:
        for what, value in report(json.loads(a.questions.read_text()), json.loads(a.answers.read_text())):
            print(f"{what}: {value}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
