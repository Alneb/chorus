#!/usr/bin/env python3
"""guess.py DB: a song of the walk's playlist gets a best guess, as a look-up at a streaming service would leave it.

No service is asked in the walk, so nothing else makes one. Waits until the first scan has read the playlist.
"""

import sqlite3
import sys
import time

ENTRY = "SELECT id FROM playlist_entry WHERE json_extract(hints, '$.title') = 'Low Water'"
SONG = "SELECT recording_id FROM track WHERE title = 'Lantern' ORDER BY id LIMIT 1"

db = sqlite3.connect(sys.argv[1], timeout=20, isolation_level=None)
db.execute("PRAGMA foreign_keys = ON")
for _ in range(60):
    entry, song = db.execute(ENTRY).fetchone(), db.execute(SONG).fetchone()
    if entry and song:
        db.execute("INSERT INTO entry_guess (entry_id, recording_id, others, guessed_at) VALUES (?, ?, '[]', ?)", (*entry, *song, int(time.time() * 1000)))
        sys.exit()
    time.sleep(1)
sys.exit("the playlist with Low Water never came")
