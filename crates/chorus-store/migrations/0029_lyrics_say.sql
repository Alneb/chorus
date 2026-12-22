-- What a person says about a song's words: earlier or later, and which version is shown first
-- [G-034] [G-093]. Named by its place (source, kind, language), not by its row: a rescan and a new
-- look-up write the row again.
CREATE TABLE lyrics_say (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    source        TEXT    NOT NULL,
    kind          TEXT    NOT NULL,
    -- '' when the version names none.
    language      TEXT    NOT NULL,
    -- Positive: the lines come sooner.
    offset_ms     INTEGER NOT NULL CHECK (offset_ms BETWEEN -60000 AND 60000),
    chosen        INTEGER NOT NULL CHECK (chosen IN (0, 1)),
    PRIMARY KEY (user_id, recording_id, source, kind, language),
    CHECK (offset_ms <> 0 OR chosen = 1)
) STRICT, WITHOUT ROWID;
CREATE INDEX lyrics_say_by_recording ON lyrics_say(recording_id);
CREATE UNIQUE INDEX lyrics_say_one_chosen ON lyrics_say(user_id, recording_id) WHERE chosen = 1;
