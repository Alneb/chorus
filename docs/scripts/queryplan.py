#!/usr/bin/env python3
"""queryplan.py: how SQLite would run every compile-time-checked query, without building anything.

`sqlx::query!` leaves each query's text in `.sqlx/`. This script builds an empty database from
`crates/chorus-store/migrations/`, asks SQLite for each query's plan and looks for the two shapes that
are fast on a test library and slow on a real one:

  scan   a whole table (or index) that grows with the library or the listening history is read
  sort   the rows are sorted in memory after reading (`USE TEMP B-TREE FOR ORDER BY`)

A scan is not always wrong (a library-wide sweep has to read the library), so the counts are a
ratchet, not a ban: the known ones are listed in docs/reports/query-plans.json, and a new one fails the
gate until its index exists or it is accepted with `--accept` and a reason in the commit.

An empty database has no statistics, so this is the plan SQLite chooses by its rules alone: what a
fresh server gets before its first `PRAGMA optimize`.

  python3 docs/scripts/queryplan.py            # print what is found
  python3 docs/scripts/queryplan.py --check    # gate: fail on a scan or a sort that isn't listed
  python3 docs/scripts/queryplan.py --accept   # list today's
  python3 docs/scripts/queryplan.py --self-test
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sqlite3
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
QUERIES = ROOT / ".sqlx"
MIGRATIONS = ROOT / "crates/chorus-store/migrations"
KNOWN = ROOT / "docs/reports/query-plans.json"

# Tables with a row per song, file, play or change. The others (users, devices, settings, queues) stay small.
GROWS = {
    "artist", "artist_alias", "artist_credit", "artist_credit_part", "artist_edge", "change", "claim", "copy", "file",
    "file_tags", "journal_event", "listen", "listen_link", "liked", "lookup_cache", "lyrics", "medium", "outbox",
    "play", "play_event", "playlist_entry", "recording", "recording_isrc", "release", "release_group", "review",
    "source_record", "track", "track_genre",
}  # fmt: skip


def database() -> sqlite3.Connection:
    db = sqlite3.connect(":memory:")
    for migration in sorted(MIGRATIONS.glob("*.sql")):
        db.executescript(migration.read_text())
    return db


def aliases(sql: str) -> dict[str, str]:
    """`FROM recording r JOIN track AS t` → {r: recording, t: track}: a plan names the alias."""
    found = {}
    for table, alias in re.findall(r"\b(?:FROM|JOIN|UPDATE|INTO)\s+(\w+)(?:\s+(?:AS\s+)?(\w+))?", sql, re.I):
        found[table] = table
        if alias:
            found.setdefault(alias, table)
    return found


def problems(db: sqlite3.Connection, sql: str, params: int) -> list[str]:
    """What is slow about this query's plan, one short text each, in a stable order."""
    names = aliases(sql)
    try:
        plan = db.execute(f"EXPLAIN QUERY PLAN {sql}", [None] * params).fetchall()
    except sqlite3.Error as e:
        return [f"unreadable: {e}"]
    out = set()
    for *_, step in plan:
        scan = re.match(r"SCAN (\w+)", step)
        if scan and names.get(scan[1], scan[1]) in GROWS:
            how = " by an index" if "USING" in step else ""
            out.add(f"scan {names.get(scan[1], scan[1])}{how}")
        if "TEMP B-TREE FOR ORDER BY" in step or "TEMP B-TREE FOR LAST" in step:
            out.add("sort")
    return sorted(out)


def queries() -> dict[str, tuple[str, int]]:
    """Every checked query and its number of parameters, by a short id of its text (stable while the text is)."""
    out = {}
    for f in sorted(QUERIES.glob("query-*.json")):
        q = json.loads(f.read_text())
        text = " ".join(q["query"].split())
        out[hashlib.sha256(text.encode()).hexdigest()[:12]] = (q["query"], q["describe"]["parameters"]["Right"])
    return out


def measure() -> dict[str, dict]:
    db = database()
    found = {}
    for key, (sql, params) in queries().items():
        if bad := problems(db, sql, params):
            found[key] = {"plan": bad, "query": " ".join(sql.split())}
    return found


def self_test() -> None:
    db = sqlite3.connect(":memory:")
    db.executescript("CREATE TABLE listen (id INTEGER PRIMARY KEY, at INT, who INT); CREATE INDEX li ON listen (who);")
    assert problems(db, "SELECT id FROM listen l WHERE at > ?", 1) == ["scan listen"]
    assert problems(db, "SELECT id FROM listen WHERE who = ?", 1) == []
    assert problems(db, "SELECT id FROM listen WHERE who = ?1 ORDER BY at", 1) == ["sort"]
    assert problems(db, "SELECT id FROM listen WHERE id = ?", 1) == []
    assert problems(db, "SELECT nothing FROM listen", 0)[0].startswith("unreadable")


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    g = p.add_mutually_exclusive_group()
    for flag in ("--check", "--accept", "--self-test"):
        g.add_argument(flag, action="store_true")
    a = p.parse_args()
    if a.self_test:
        self_test()
        print("queryplan: self-test ok")
        return 0
    found = measure()
    known = json.loads(KNOWN.read_text()) if KNOWN.exists() else {}
    if a.accept:
        # Another SQLite plans some queries otherwise (GitHub's Python has an older one): what it found stays listed.
        for k, v in found.items():
            v["plan"] = sorted({*v["plan"], *known.get(k, {}).get("plan", [])})
        KNOWN.write_text(json.dumps(found, indent=1, sort_keys=True, ensure_ascii=False) + "\n")
        print(f"queryplan: {len(found)} listed in {KNOWN.relative_to(ROOT)}")
        return 0
    new = {k: v for k, v in found.items() if k not in known or set(v["plan"]) - set(known[k]["plan"])}
    for k, v in (new if a.check else found).items():
        print(f"{k}  {', '.join(v['plan'])}\n    {v['query'][:240]}")
    if a.check and new:
        print(
            f"queryplan: FAIL: {len(new)} quer{'y reads' if len(new) == 1 else 'ies read'} a growing table whole or"
            " sort in memory. Add an index in a new migration, or run queryplan.py --accept and say why."
        )
        return 1
    print(f"queryplan: ok ({len(queries())} queries, {len(found)} known slow shapes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
