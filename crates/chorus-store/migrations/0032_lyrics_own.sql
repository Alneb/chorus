-- A person's own words for a song [G-093]: written or corrected by hand, one text a song, theirs alone.
-- Apart from `lyrics`: neither a scan nor a look-up reads or replaces them.
CREATE TABLE lyrics_own (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    uuid          TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    -- Plain or LRC, as written.
    body          TEXT    NOT NULL CHECK (length(body) > 0),
    written_at    INTEGER NOT NULL,
    PRIMARY KEY (user_id, recording_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX lyrics_own_by_recording ON lyrics_own(recording_id);
