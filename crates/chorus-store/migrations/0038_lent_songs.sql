-- Songs an album has, by its kept list (`album_list`), whose track stands on another release: a single that came
-- first. The album shows and plays that track in its place (`lent.rs`), so one file or download serves both.
-- Worked out again after every change, so nothing here is referred to and nothing keeps a deleted row.
CREATE TABLE lent_song (
    release_id INTEGER NOT NULL,
    disc       INTEGER NOT NULL CHECK (disc > 0),
    number     INTEGER NOT NULL CHECK (number > 0),
    track_id   INTEGER NOT NULL,
    PRIMARY KEY (release_id, disc, number)
) STRICT, WITHOUT ROWID;
