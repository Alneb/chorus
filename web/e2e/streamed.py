"""streamed.py DB TITLE: a song of the library gets a copy at a streaming service, as opening it there would leave it."""

import sqlite3
import sys
import time
import uuid

path, title = sys.argv[1:]
FIND = """SELECT t.id, r.id, c.duration_ms FROM track t JOIN recording r ON r.id = t.recording_id
          JOIN copy c ON c.recording_id = r.id AND c.kind = 'local' WHERE t.title = ? LIMIT 1"""
db = sqlite3.connect(path, timeout=20, isolation_level=None)
db.execute("PRAGMA foreign_keys = ON")
for _ in range(60):  # until the first scan has it
    if song := db.execute(FIND, (title,)).fetchone():
        break
    time.sleep(1)
else:
    sys.exit(f"streamed.py: the library never got {title!r}")
db.execute(
    "INSERT INTO copy (uuid, recording_id, track_id, kind, provider, provider_ref, provenance, codec, codec_known, duration_ms, added_at)"
    " VALUES (?, ?, ?, 'remote', 'ytmusic', 'e2estreamed', 'stream', 'opus', 0, ?, ?)",
    (str(uuid.uuid4()), song[1], song[0], song[2], int(time.time() * 1000)),
)
