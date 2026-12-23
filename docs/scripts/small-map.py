#!/usr/bin/env python3
"""A small map of music (docs/design/RADIO.md) for a test server, on which everybody is near everybody:

    docs/scripts/small-map.py OUT.db NAME...

A radio needs five artists of the library, and a map one more."""
import sqlite3
import sys

out, names = sys.argv[1], sys.argv[2:]
db = sqlite3.connect(out)
db.executescript("""
  CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
  CREATE TABLE artist (id INTEGER PRIMARY KEY, mbid TEXT, key TEXT NOT NULL, name TEXT NOT NULL,
    listeners INTEGER NOT NULL, genres TEXT NOT NULL, languages TEXT NOT NULL);
  CREATE TABLE near (artist INTEGER, place INTEGER, other INTEGER, share REAL, PRIMARY KEY (artist, place)) WITHOUT ROWID;
  CREATE TABLE song (artist INTEGER, place INTEGER, title TEXT, PRIMARY KEY (artist, place)) WITHOUT ROWID;
  INSERT INTO meta VALUES ('schema_version', '1');""")
db.executemany("INSERT INTO meta VALUES (?, ?)", [("artists", str(len(names))), ("listeners", "10")])
for i, name in enumerate(names):
    # As `NameKey::artist` writes a plain name.
    key = name.lower().removeprefix("the ")
    db.execute("INSERT INTO artist VALUES (?, NULL, ?, ?, 10, '[]', '[]')", (i, key, name))
    others = [(i + n) % len(names) for n in range(1, len(names))]
    db.executemany("INSERT INTO near VALUES (?, ?, ?, 0.7)", [(i, place, o) for place, o in enumerate(others)])
db.commit()
