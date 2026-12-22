-- The queues a user left by starting another, to go back to [G-477].
CREATE TABLE past_queue (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    left_at      INTEGER NOT NULL,
    -- What it was started from (`ContextRef`), and its tracks' uuids in the order they played.
    source       TEXT    NOT NULL CHECK (json_valid(source)),
    tracks       TEXT    NOT NULL CHECK (json_valid(tracks)),
    -- The song it was at: an index into `tracks`.
    at           INTEGER NOT NULL
) STRICT;
CREATE INDEX past_queue_by_user ON past_queue(user_id, left_at);
