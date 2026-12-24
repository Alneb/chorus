-- What the person heard, song by song (`GET /api/listens/counts`), for a shuffle made without the server [G-152].
-- Asked for now and then: `asked_at` (Unix ms). `body` NULL: this server or this account has none to give.
CREATE TABLE play_history (
    id        INTEGER PRIMARY KEY CHECK (id = 1),
    asked_at  INTEGER NOT NULL,
    body      TEXT
) STRICT;

-- What was known of the songs of the kept queue edits (`queue_pending`) when they were shuffled: replayed with
-- anything else after a restart, the order would be another one.
CREATE TABLE queue_known (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    body  TEXT    NOT NULL
) STRICT;
