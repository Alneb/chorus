#!/usr/bin/env python3
"""What the metadata sources say about a chorusd library, and how the linking went (read-only).

Usage: metadata-report.py DB [--labels LABELS.csv]

Aggregates only: counts and shares, never a title, name or id, so the output can be committed
(METADATA.md MD1.9, G-308). Sections:

1. claims: current and superseded claims per source.
2. coverage: per entity kind, the share of entities at least one current claim of each source covers.
3. disagreements: per kind and field, entities whose current claims hold several values, split
   into "between sources" and "within one source" (two files of an album that differ). Fields
   whose policy keeps every value (Union), or that are measurements or evidence, are left out:
   several values are normal there (`chorus_metadata::consensus`, mirrored in NOT_ONE_VALUE).
4. decisions: per kind, entities linked automatically / by a person / waiting in review
   (`match_mb`) / neither, per source.
5. links: per source, kind, method and state; automatic links' confidence in bands.
6. wrong links: automatic links a person later lifted ("this match is wrong", not undone), per
   source and method. With --labels, the holdout audit (METADATA.md §16): a CSV with the header
   `kind,uuid,source,record_kind,external_id,verdict` (verdict `right` or `wrong`), labelled by
   hand; the owner's condition is zero wrong automatic links.
"""
from __future__ import annotations

import argparse
import csv
import json
import sqlite3
import sys
from collections import Counter, defaultdict

KINDS = ["artist", "release_group", "release", "recording"]
# Fields where several current values are not a disagreement: chorus_metadata::consensus's Union,
# Measured and Evidence policies (test_metadata_report.py checks this against consensus.rs).
NOT_ONE_VALUE = {
    "artist": {"alias", "genre", "link"},
    "release_group": {"secondary_type", "genre", "link", "series"},
    "release": set(),
    "recording": {"isrc", "external_id", "genre", "duration"},
    "track": {"stream_length"},
}
BANDS = [(0.99, "≥ 0.99"), (0.95, "0.95–0.99"), (0.9, "0.90–0.95"), (0.0, "< 0.90")]


def pct(n: int, of: int) -> str:
    return f"{100 * n / of:5.1f}%" if of else "    –"


def table(header: list[str], rows: list[list]) -> None:
    """A plain aligned table (the report is read in a terminal and committed as text)."""
    cells = [header] + [[str(c) for c in r] for r in rows]
    widths = [max(len(r[i]) for r in cells) for i in range(len(header))]
    for i, r in enumerate(cells):
        print("  " + "  ".join(c.ljust(w) if j == 0 else c.rjust(w) for j, (c, w) in enumerate(zip(r, widths))))
        if i == 0:
            print("  " + "  ".join("-" * w for w in widths))
    if not rows:
        print("  (none)")


def claims(q) -> None:
    print("== claims per source")
    rows = q("SELECT source, SUM(superseded_at IS NULL), SUM(superseded_at IS NOT NULL) FROM claim GROUP BY source ORDER BY 2 DESC")
    table(["source", "current", "superseded"], [list(r) for r in rows])


def coverage(q) -> None:
    print("\n== coverage: share of entities a source's current claims cover")
    sources = [s for (s,) in q("SELECT DISTINCT source FROM claim WHERE superseded_at IS NULL ORDER BY source")]
    rows = []
    for kind in KINDS:
        total = q(f"SELECT COUNT(*) FROM {kind}")[0][0]
        by = dict(q(f"SELECT source, COUNT(DISTINCT {kind}_id) FROM claim WHERE {kind}_id IS NOT NULL "
                    "AND superseded_at IS NULL GROUP BY source"))
        rows.append([kind, total] + [pct(by.get(s, 0), total) for s in sources])
    table(["kind", "entities"] + sources, rows)


def disagreements(q) -> None:
    print("\n== disagreements: entities whose current claims hold several values")
    rows = []
    for kind in KINDS + ["track"]:
        values = defaultdict(lambda: defaultdict(set))  # (entity, field) -> source -> values
        for eid, field, source, value in q(f"SELECT {kind}_id, field, source, value FROM claim "
                                           f"WHERE {kind}_id IS NOT NULL AND superseded_at IS NULL"):
            if field not in NOT_ONE_VALUE[kind]:
                values[(eid, field)][source].add(value)
        per_field = defaultdict(Counter)
        for (_, field), by_source in values.items():
            per_field[field]["claimed"] += 1
            if len(set().union(*by_source.values())) > 1 and len(by_source) > 1:
                per_field[field]["between"] += 1
            if any(len(v) > 1 for v in by_source.values()):
                per_field[field]["within"] += 1
        for field, c in sorted(per_field.items()):
            rows.append([f"{kind}.{field}", c["claimed"], c["between"], pct(c["between"], c["claimed"]),
                         c["within"], pct(c["within"], c["claimed"])])
    table(["field", "claimed", "between sources", "", "within one", ""], rows)


def decisions(q) -> None:
    print("\n== decisions per kind and source: automatic link / by a person / in review / neither")
    reviewed = Counter()
    for (subjects,) in q("SELECT subjects FROM review_item WHERE kind = 'match_mb' AND state = 'open'"):
        for uuid in json.loads(subjects):
            reviewed[uuid] += 1
    rows = []
    for kind in KINDS:
        total = q(f"SELECT COUNT(*) FROM {kind}")[0][0]
        for (source,) in q(f"SELECT DISTINCT source FROM source_link WHERE {kind}_id IS NOT NULL ORDER BY source"):
            auto, user = q(f"SELECT COUNT(DISTINCT CASE WHEN method != 'user' THEN {kind}_id END), "
                           f"COUNT(DISTINCT CASE WHEN method = 'user' THEN {kind}_id END) "
                           f"FROM source_link WHERE {kind}_id IS NOT NULL AND source = ? AND state = 'linked'", (source,))[0]
            review = 0
            if source == "musicbrainz" and reviewed:
                linked = {u for (u,) in q(f"SELECT x.uuid FROM {kind} x JOIN source_link l ON l.{kind}_id = x.id "
                                          "AND l.source = 'musicbrainz' AND l.state = 'linked'")}
                review = sum(1 for (u,) in q(f"SELECT uuid FROM {kind}") if u in reviewed and u not in linked)
            none = total - auto - user - review
            rows.append([kind, source, total, pct(auto, total), pct(user, total), pct(review, total), pct(none, total)])
    table(["kind", "source", "entities", "auto", "person", "review", "neither"], rows)


def links(q) -> None:
    print("\n== links per source, kind, method and state")
    rows = q("SELECT source, kind, method, state, COUNT(*) FROM source_link GROUP BY 1, 2, 3, 4 ORDER BY 1, 2, 3, 4")
    table(["source", "kind", "method", "state", "links"], [list(r) for r in rows])
    print("\n== automatic links' confidence")
    bands = Counter()
    for (c,) in q("SELECT confidence FROM source_link WHERE state = 'linked' AND method != 'user'"):
        bands[next(label for floor, label in BANDS if c >= floor)] += 1
    total = sum(bands.values())
    table(["confidence", "links", "share"], [[label, bands[label], pct(bands[label], total)] for _, label in BANDS])


def lifted(q) -> list[list]:
    """Automatic links a person lifted and did not undo: (source, method) counts, from the
    journal (the link row is gone; its last state is in the event's undo steps)."""
    lifted = Counter()
    for payload, undo in q("SELECT payload, undo FROM event WHERE kind = 'link_source' AND undone_by IS NULL "
                           "AND actor LIKE 'user:%' AND undo IS NOT NULL"):
        if json.loads(payload).get("action") != "unlink":
            continue
        for step in json.loads(undo):
            row = step.get("row") or {}
            if step.get("op") == "deleted" and step.get("table") == "source_link" and row.get("method") != "user":
                lifted[(row.get("source"), row.get("method"))] += 1
    return [[s, m, n] for (s, m), n in sorted(lifted.items())]


def holdout(q, path: str) -> None:
    print("\n== holdout audit (hand-labelled pairs)")
    linked = {}
    for kind in KINDS:
        for uuid, source, rkind, ext, method in q(
                f"SELECT x.uuid, l.source, l.kind, l.external_id, l.method FROM source_link l "
                f"JOIN {kind} x ON x.id = l.{kind}_id WHERE l.state = 'linked'"):
            linked[(kind, uuid, source, rkind, ext)] = method
    out = Counter()
    with open(path, newline="", encoding="utf-8") as f:
        for r in csv.DictReader(f):
            key = (r["kind"], r["uuid"], r["source"], r["record_kind"], r["external_id"])
            verdict = r["verdict"].strip()
            if verdict not in ("right", "wrong"):
                sys.exit(f"metadata-report: verdict must be right or wrong, got {verdict!r}")
            method = linked.get(key)
            auto = method is not None and method != "user"
            out[(r["kind"], verdict, "auto" if auto else "person" if method else "unlinked")] += 1
    rows = []
    for kind in KINDS:
        right = sum(out[(kind, "right", s)] for s in ("auto", "person", "unlinked"))
        wrong = sum(out[(kind, "wrong", s)] for s in ("auto", "person", "unlinked"))
        if right or wrong:
            rows.append([kind, right, out[(kind, "right", "auto")], pct(out[(kind, "right", "auto")], right),
                         wrong, out[(kind, "wrong", "auto")]])
    table(["kind", "right pairs", "linked automatically", "recall", "wrong pairs", "WRONG AUTOMATIC"], rows)
    bad = sum(out[(k, "wrong", "auto")] for k in KINDS)
    print(f"  verdict: {'PASS' if bad == 0 else 'FAIL'}: {bad} wrong automatic link(s) (the condition is 0)")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("db")
    ap.add_argument("--labels", help="hand-labelled holdout CSV (see the module docstring)")
    a = ap.parse_args()
    con = sqlite3.connect(f"file:{a.db}?mode=ro", uri=True)

    def q(sql: str, args: tuple = ()) -> list[tuple]:
        return con.execute(sql, args).fetchall()

    claims(q)
    coverage(q)
    disagreements(q)
    decisions(q)
    links(q)
    print("\n== automatic links a person lifted (\"this match is wrong\")")
    table(["source", "method", "lifted"], lifted(q))
    if a.labels:
        holdout(q, a.labels)


if __name__ == "__main__":
    main()
