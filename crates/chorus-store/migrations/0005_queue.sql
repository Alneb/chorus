-- chorus schema, part 5: the play queue (Chorus Connect). One per user (the owner's choice:
-- Spotify's model). Stored as one JSON document: a queue is read and written whole, never
-- queried inside, and one row keeps every edit atomic. `chorus_domain::queue::Queue` re-validates
-- its invariants when the body is read back. `version` mirrors the body's version so a stale
-- edit can be refused without parsing.
CREATE TABLE play_queue (
    user_id      INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
    version      INTEGER NOT NULL,
    body         TEXT    NOT NULL CHECK (json_valid(body)),
    -- Where the player was in the current entry, for handing off and resuming. Reported by the
    -- active player; not part of the version (position moves constantly, edits don't).
    position_ms  INTEGER NOT NULL DEFAULT 0,
    updated_at   INTEGER NOT NULL
) STRICT;
