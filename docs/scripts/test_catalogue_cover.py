#!/usr/bin/env python3
"""catalogue-cover.py on a made-up catalogue and library: the numbers, and that no name is printed."""

import contextlib
import importlib.util
import json
import sqlite3
import tempfile
import unittest
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("catalogue_cover", HERE / "catalogue-cover.py")
cover = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cover)

CATALOGUE = """
CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('schema_version','2'), ('count_track','3');
CREATE TABLE track (rowid INTEGER PRIMARY KEY, isrc, popularity INTEGER, album INTEGER);
CREATE TABLE feature (track INTEGER PRIMARY KEY); INSERT INTO feature VALUES (1);
CREATE TABLE album_type (code INTEGER, name TEXT); INSERT INTO album_type VALUES (0,'album'), (1,'single');
CREATE TABLE album (rowid INTEGER PRIMARY KEY, type INTEGER, name_key TEXT);
INSERT INTO album VALUES (1,0,'untrue'), (2,0,'burial'), (3,1,'nova');
CREATE TABLE artist (rowid INTEGER PRIMARY KEY, name_key TEXT, followers INTEGER);
INSERT INTO artist VALUES (1,'burial',9), (2,'four tet',9), (3,'nirvana',900), (4,'nirvana',3);
CREATE TABLE track_artist (track INTEGER, artist INTEGER, position INTEGER);
INSERT INTO track_artist VALUES (1,1,0), (1,2,1), (2,1,0), (2,2,1), (3,3,0);
CREATE TABLE artist_genre (artist INTEGER, genre INTEGER); INSERT INTO artist_genre VALUES (1,7), (2,7), (1,8), (2,8);
CREATE TABLE artist_album (album INTEGER, artist INTEGER, appears_on INTEGER);
INSERT INTO artist_album VALUES (1,1,0), (2,1,0), (3,1,0), (2,2,1);
"""
LIBRARY = """
CREATE TABLE recording (id INTEGER, isrc TEXT, credit_id INTEGER, hidden INTEGER);
INSERT INTO recording VALUES (1,'GBAYE0601498',1,0), (2,'GBAYE0601499',2,0), (3,NULL,3,0);
CREATE TABLE artist_credit_part (credit_id INTEGER, position INTEGER, credited_as TEXT);
INSERT INTO artist_credit_part VALUES (1,0,'Burial'), (2,0,'Nirvana'), (3,0,'Nobody Known');
CREATE TABLE release_group (credit_id INTEGER, default_release_id INTEGER, hidden INTEGER);
INSERT INTO release_group VALUES (1,1,0);
CREATE TABLE release_alias (release_id INTEGER, text TEXT); INSERT INTO release_alias VALUES (1,'Untrue');
"""


class CoverTest(unittest.TestCase):
    def test_counts_without_names(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            cat, lib, listens = Path(d, "cat.db"), Path(d, "lib.db"), Path(d, "l.zip")
            with contextlib.closing(sqlite3.connect(cat)) as c:
                c.executescript(CATALOGUE)
                c.execute("INSERT INTO track VALUES (1, ?, 60, 1)", [cover.load_prepare().isrc_encode("GBAYE0601498")])
                c.commit()
            with contextlib.closing(sqlite3.connect(lib)) as c:
                c.executescript(LIBRARY)
                c.commit()
            heard = ["Burial"] * 5 + ["Nobody Known"] * 2
            with zipfile.ZipFile(listens, "w") as z:
                z.writestr("listens/2025.jsonl", "\n".join(json.dumps({"track_metadata": {"artist_name": a}}) for a in heard))
            q = cover.ask(lib, listens)
            sent = {k: q[k] for k in ("isrcs", "library", "played")}
            answer = json.loads(json.dumps(cover.Catalogue(cat).answer(sent)))
            said = dict(cover.report(q, answer))
        self.assertEqual(said["library songs with an ISRC"], "2 of 3 (66.7 %)")
        self.assertEqual(said["of those, in the catalogue"], "1 of 2 (50.0 %)")
        self.assertEqual(said["library artists in the catalogue by name"], "2 of 3 (66.7 %)")
        self.assertEqual(said["library artists with exactly one of that name"], "1 of 3 (33.3 %)")
        self.assertEqual(said["library: of several, one with 20 times the followers"], "1 of 1 (100.0 %)")
        self.assertEqual(said["library: told for sure"], "1 of 3 (33.3 %)")
        self.assertTrue(said["library: albums per artist"].startswith("median 2,"), said)
        self.assertTrue(said["their albums the library lacks"].startswith("median 1,"), said)
        self.assertEqual(said["library: with at least one such artist"], "1 of 1 (100.0 %)")
        self.assertEqual(said["library: with at least one such artist by genre"], "1 of 1 (100.0 %)")
        self.assertEqual(said["listens by an artist the catalogue names"], "5 of 7 (71.4 %)")
        for private in ("burial", "nirvana", "nobody", "untrue"):
            self.assertNotIn(private, str([said, answer]).lower(), "answers are numbers")


if __name__ == "__main__":
    unittest.main()
