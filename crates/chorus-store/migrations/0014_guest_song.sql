-- The songs a guest reached, and what the provider called them (docs/design/GUESTS.md) [G-442]. A guest
-- is only ever answered about these, in these words: the song itself may be one the owner has, under the
-- library's corrected names.
CREATE TABLE guest_song (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    title         TEXT    NOT NULL,
    artist        TEXT    NOT NULL,
    album         TEXT,
    year          INTEGER,
    duration_ms   INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    -- Whose stream it was found as, and the picture's address there.
    provider      TEXT    NOT NULL,
    picture       TEXT,
    added_at      INTEGER NOT NULL,
    PRIMARY KEY (user_id, recording_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX guest_song_by_recording ON guest_song(recording_id);
CREATE INDEX guest_song_by_time ON guest_song(user_id, added_at);
