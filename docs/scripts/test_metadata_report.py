#!/usr/bin/env python3
"""Tests for metadata-report.py (METADATA.md MD1.9, G-308).

A database built from chorus's own migration, filled with a few claims, links, a review item, a
lifted link and an undone one; the report's numbers are checked against what was put in, and its
output must carry no name or id (aggregates only). NOT_ONE_VALUE is checked against the Rust
policy table it mirrors.

Run: `python3 docs/scripts/test_metadata_report.py`.
"""
from __future__ import annotations

import importlib.util
import json
import re
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SCRIPT = HERE / "metadata-report.py"
SCHEMA = ROOT / "crates/chorus-store/migrations/0001_schema.sql"
CONSENSUS = ROOT / "crates/chorus-metadata/src/consensus.rs"
MODEL = ROOT / "crates/chorus-metadata/src/model.rs"

SECRET = "Unreleased Demo Title"  # must never appear in the output


def uid(n: int) -> str:
    return f"00000000-0000-7000-8000-{n:012d}"


def build(db: Path) -> None:
    c = sqlite3.connect(db)
    c.executescript(SCHEMA.read_text())
    c.execute("PRAGMA foreign_keys = OFF")  # only the columns the report reads
    for i in range(1, 5):
        c.execute("INSERT INTO release (id, uuid, release_group_id, credit_id, created_at) VALUES (?, ?, 1, 1, 0)",
                  (i, uid(i)))
    for i in range(1, 3):
        c.execute("INSERT INTO recording (id, uuid, credit_id, created_at) VALUES (?, ?, 1, 0)", (i, uid(100 + i)))
    c.execute("UPDATE recording SET owned = 1 WHERE id = 1")
    c.execute("INSERT INTO lookup_cache (source, query_key, outcome, misses, looked_up_at) "
              "VALUES ('musicbrainz', ?, 'not_found', 3, 0)", (f"recording:{uid(101)}:",))
    claim = ("INSERT INTO claim (release_id, recording_id, field, value, source, file_id, record_id, observed_at, "
             "superseded_at) VALUES (?, ?, ?, ?, ?, ?, ?, 0, ?)")
    rows = [
        # release 1: the files and MusicBrainz agree on the title, disagree on the date
        (1, None, "title", SECRET, "file_tag", 1, None, None),
        (1, None, "title", SECRET, "musicbrainz", None, 1, None),
        (1, None, "date", "2007", "file_tag", 1, None, None),
        (1, None, "date", "2008", "musicbrainz", None, 1, None),
        # release 2: two files of one album disagree on the title (within one source)
        (2, None, "title", "A", "file_tag", 2, None, None),
        (2, None, "title", "B", "file_tag", 3, None, None),
        # an old MusicBrainz claim: superseded, not counted as current
        (2, None, "date", "1999", "musicbrainz", None, 2, 5),
        # recording 1: two ISRCs (Union: not a disagreement)
        (None, 1, "isrc", "GBAAA0000001", "file_tag", 4, None, None),
        (None, 1, "isrc", "GBAAA0000002", "musicbrainz", None, 3, None),
    ]
    c.executemany(claim, rows)
    link = ("INSERT INTO source_link (release_id, source, kind, external_id, state, method, confidence, decided_at) "
            "VALUES (?, 'musicbrainz', 'release', ?, ?, ?, ?, 0)")
    c.executemany(link, [
        (1, "mb-1", "linked", "alignment", 0.97),   # automatic
        (2, "mb-2", "linked", "user", 1.0),         # by a person
        (3, "mb-3", "blocked", "user", 0.0),        # a refusal (the lifted link below)
    ])
    c.execute("INSERT INTO review_item (uuid, kind, subjects, created_at) VALUES (?, 'match_mb', ?, 0)",
              (uid(900), json.dumps([uid(4)])))
    lifted = [{"op": "deleted", "table": "source_link",
               "row": {"source": "musicbrainz", "method": "barcode", "external_id": "mb-3"}}]
    event = "INSERT INTO event (id, uuid, at, actor, kind, payload, undo, undone_by) VALUES (?, ?, 0, ?, 'link_source', ?, ?, ?)"
    c.execute(event, (1, uid(901), "user:1", json.dumps({"action": "unlink"}), json.dumps(lifted), None))
    # lifted, then the lift undone: not counted
    c.execute(event, (2, uid(902), "user:1", json.dumps({"action": "unlink"}), json.dumps(lifted), 3))
    c.commit()


def run(*args: str) -> str:
    out = subprocess.run([sys.executable, str(SCRIPT), *args], capture_output=True, text=True, check=True)
    return out.stdout


def line(out: str, starts: str) -> list[str]:
    """The first row whose leading cells are `starts`'s words."""
    want = starts.split()
    hit = [l.split() for l in out.splitlines() if l.split()[: len(want)] == want]
    assert hit, f"no line starting {starts!r} in:\n{out}"
    return hit[0]


class Report(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.tmp = tempfile.TemporaryDirectory()
        cls.db = Path(cls.tmp.name) / "chorus.db"
        build(cls.db)
        cls.out = run(str(cls.db))

    def test_aggregates_only(self) -> None:
        self.assertNotIn(SECRET, self.out)
        self.assertNotIn("mb-1", self.out)
        self.assertIsNone(re.search(r"[0-9a-f]{8}-[0-9a-f]{4}-", self.out), "no uuid in the report")

    def test_claims_and_coverage(self) -> None:
        self.assertEqual(line(self.out, "file_tag")[1:3], ["5", "0"])
        self.assertEqual(line(self.out, "musicbrainz")[1:3], ["3", "1"])
        # releases: file_tag covers 1 and 2 of 4, MusicBrainz 1 of 4 (its claim on 2 is superseded)
        self.assertEqual(line(self.out, "release")[1:], ["4", "50.0%", "25.0%"])

    def test_disagreements(self) -> None:
        date = line(self.out, "release.date")
        self.assertEqual(date[1:3], ["1", "1"], "1 claimed, 1 between sources")
        title = line(self.out, "release.title")
        self.assertEqual(title[1], "2")
        self.assertEqual(title[2], "0", "the same title from two sources is agreement")
        self.assertEqual(title[4], "1", "two files of one album differ")
        self.assertNotIn("recording.isrc", self.out, "a Union field is never a disagreement")

    def test_decisions_links_and_lifted(self) -> None:
        dec = line(self.out, "release musicbrainz")
        self.assertEqual(dec[2:], ["4", "25.0%", "25.0%", "25.0%", "25.0%"])
        self.assertEqual(line(self.out, "0.95–0.99")[1], "1")
        lifted = line(self.out, "musicbrainz barcode")
        self.assertEqual(lifted[2], "1", "the undone lift is not counted")

    def test_what_isnt_linked_tells_the_librarys_own_apart(self) -> None:
        # Song 1 is a file's and was looked for in vain; song 2 was only streamed, and nobody asked yet.
        own = line(self.out, "recording owned")
        self.assertEqual(own[2:], ["1", "0.0%", "1", "1", "0", "0", "0"])
        self.assertEqual(line(self.out, "recording seen")[2:], ["1", "0.0%", "0", "0", "0", "0", "1"])
        self.assertEqual(line(self.out, "owned")[1:4], ["1", "100.0%", "0.0%"], "it has an ISRC, the catalogue not")

    def test_holdout(self) -> None:
        labels = Path(self.tmp.name) / "labels.csv"
        labels.write_text("kind,uuid,source,record_kind,external_id,verdict\n"
                          f"release,{uid(1)},musicbrainz,release,mb-1,right\n"
                          f"release,{uid(4)},musicbrainz,release,mb-4,right\n"
                          f"release,{uid(2)},musicbrainz,release,mb-2,wrong\n")
        out = run(str(self.db), "--labels", str(labels))
        audit = [l.split() for l in out.split("holdout audit")[1].splitlines() if l.strip().startswith("release")][0]
        self.assertEqual(audit[1:], ["2", "1", "50.0%", "1", "0"], "a person's wrong link is not an automatic one")
        self.assertIn("verdict: PASS", out)
        labels.write_text("kind,uuid,source,record_kind,external_id,verdict\n"
                          f"release,{uid(1)},musicbrainz,release,mb-1,wrong\n")
        self.assertIn("verdict: FAIL: 1 wrong", run(str(self.db), "--labels", str(labels)))

    def test_not_one_value_mirrors_the_rust_policies(self) -> None:
        spec = importlib.util.spec_from_file_location("report", SCRIPT)
        report = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(report)
        src, model = CONSENSUS.read_text(), MODEL.read_text()
        wire = dict(re.findall(r"(\w+) = \"(\w+)\"", model))  # variant -> stored name
        expected = {}
        for kind, enum in [("artist", "ArtistField"), ("release_group", "ReleaseGroupField"),
                           ("release", "ReleaseField"), ("recording", "RecordingField"), ("track", "TrackField")]:
            names = set()
            for arm in re.findall(r"((?:\|?\s*" + enum + r"::\w+\s*)+)=> FieldPolicy::(Union|Measured|Evidence)", src):
                names |= {wire[v] for v in re.findall(enum + r"::(\w+)", arm[0])}
            expected[kind] = names
        self.assertEqual(report.NOT_ONE_VALUE, expected)


if __name__ == "__main__":
    unittest.main()
