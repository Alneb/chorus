-- A smart playlist read from a Navidrome `.nsp` file [G-117]: its file is one more format. SQLite can't
-- change a CHECK, so the table is made again; nothing points at it.
CREATE TABLE playlist_file_new (
    id           INTEGER PRIMARY KEY,
    place        TEXT    NOT NULL CHECK (place IN ('playlist_dir','library_dir','absolute')),
    dir_id       INTEGER REFERENCES library_dir(id) ON DELETE CASCADE,
    path         TEXT    NOT NULL CHECK (length(path) > 0),
    playlist_id  INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
    format       TEXT    NOT NULL CHECK (format IN ('m3u8','xspf','jspf','nsp')),
    hash         BLOB    NOT NULL CHECK (length(hash) = 32),
    revision     INTEGER NOT NULL CHECK (revision >= 0),
    synced_at    INTEGER NOT NULL,
    CHECK ((place = 'library_dir') = (dir_id IS NOT NULL)),
    CHECK ((place = 'absolute') = (substr(path, 1, 1) = '/'))
) STRICT;
INSERT INTO playlist_file_new (id, place, dir_id, path, playlist_id, format, hash, revision, synced_at)
SELECT id, place, dir_id, path, playlist_id, format, hash, revision, synced_at FROM playlist_file;
DROP TABLE playlist_file;
-- As in 0007: a rename re-parses every view, and album_front trips that parser.
PRAGMA legacy_alter_table = ON;
ALTER TABLE playlist_file_new RENAME TO playlist_file;
PRAGMA legacy_alter_table = OFF;
CREATE UNIQUE INDEX playlist_file_at ON playlist_file(place, ifnull(dir_id, 0), path);
-- Two playlists whose names differ only in case would collide on a case-folding phone.
CREATE INDEX playlist_file_nocase ON playlist_file(place, path COLLATE NOCASE);
CREATE INDEX playlist_file_by_playlist ON playlist_file(playlist_id);
CREATE INDEX playlist_file_by_dir ON playlist_file(dir_id) WHERE dir_id IS NOT NULL;
