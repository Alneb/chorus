"""What a guest found at a streaming service, as opening it there would leave it: no service is asked in the walk."""

from __future__ import annotations

import sqlite3
import time
import uuid

ALBUM = "Long Road"
# What the song is called in the library, at the service (docs/design/GUESTS.md: a guest is told only that), and its id there.
SONGS = (("Signal", "Far Signal", "walkguest01"), ("Drift", "Far Drift", "walkguest02"))
BY = "The Far Mile"


def found(path: str, guest: str) -> list[str]:
    """Songs the library has, reached by `guest` (a name) under the service's names; their ids, to put into a list."""
    db = sqlite3.connect(path, timeout=20, isolation_level=None)
    now, ids = int(time.time() * 1000), []
    db.execute("PRAGMA foreign_keys = ON")
    db.execute("BEGIN IMMEDIATE")
    (user,) = db.execute("SELECT id FROM user WHERE name = ?", (guest,)).fetchone()
    for title, theirs, video in SONGS:
        track, recording, uid, length = db.execute(
            "SELECT t.id, r.id, r.uuid, (SELECT duration_ms FROM copy WHERE recording_id = r.id AND kind = 'local' LIMIT 1)"
            " FROM track t JOIN release_alias a ON a.release_id = t.release_id JOIN recording r ON r.id = t.recording_id"
            " WHERE t.title = ? AND a.text = ? LIMIT 1",
            (title, ALBUM),
        ).fetchone()
        db.execute(
            "INSERT INTO copy (uuid, recording_id, track_id, kind, provider, provider_ref, provenance, codec, codec_known, duration_ms, added_at)"
            " VALUES (?, ?, ?, 'remote', 'ytmusic', ?, 'stream', 'opus', 0, ?, ?)",
            (str(uuid.uuid4()), recording, track, video, length, now),
        )
        db.execute(
            "INSERT INTO guest_song (user_id, recording_id, title, artist, duration_ms, provider, added_at) VALUES (?, ?, ?, ?, ?, 'ytmusic', ?)",
            (user, recording, theirs, BY, length, now),
        )
        ids.append(uid)
    db.execute("COMMIT")
    db.close()
    return ids
