-- Places in songs that a user keeps, for long recordings: Subsonic's bookmarks [G-030].
CREATE TABLE bookmark (
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    track_id     INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE,
    position_ms  INTEGER NOT NULL CHECK (position_ms >= 0),
    comment      TEXT,
    created_at   INTEGER NOT NULL,
    changed_at   INTEGER NOT NULL,
    PRIMARY KEY (user_id, track_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX bookmark_by_track ON bookmark(track_id);
