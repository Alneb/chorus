-- Songs of the person's own files that the server was not told of yet (`own_files::strangers`): they play here at once,
-- under ids worked out from their names, and are named to the server before anything about them is.
CREATE TABLE own_song (
    track     TEXT PRIMARY KEY NOT NULL,
    recording TEXT NOT NULL,
    song      TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX own_song_by_recording ON own_song(recording);
