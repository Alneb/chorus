-- An artist's own words on their Bandcamp page are a source of lyrics too. The CHECKs name the sources, so both tables
-- are made again; the rows keep their ids, and with them the index of the words (`lyrics_fts`).
CREATE TABLE lyrics_new (
    id            INTEGER PRIMARY KEY,
    -- Public id: a client picks a version, a user may prefer one.
    uuid          TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    -- A BCP 47 tag.
    language      TEXT    CHECK (language IS NULL OR length(language) BETWEEN 2 AND 12),
    kind          TEXT    NOT NULL CHECK (kind IN ('original','translation','romanised')),
    sync          TEXT    NOT NULL CHECK (sync IN ('none','line','word')),
    format        TEXT    NOT NULL CHECK (format IN ('plain','lrc','enhanced_lrc','ttml')),
    body          TEXT    NOT NULL CHECK (length(body) > 0),
    offset_ms     INTEGER NOT NULL DEFAULT 0,
    source        TEXT    NOT NULL
        CHECK (source IN ('file','embedded','lrclib','bandcamp','musixmatch','genius','netease','qq','user')),
    file_id       INTEGER REFERENCES file(id) ON DELETE CASCADE,
    fetched_at    INTEGER NOT NULL,
    CHECK (sync = 'none' OR format <> 'plain'),
    CHECK ((source IN ('file','embedded')) = (file_id IS NOT NULL))
) STRICT;
INSERT INTO lyrics_new (id, uuid, recording_id, language, kind, sync, format, body, offset_ms, source, file_id, fetched_at)
SELECT id, uuid, recording_id, language, kind, sync, format, body, offset_ms, source, file_id, fetched_at FROM lyrics;
-- The triggers go before the table does: its rows are no news to the index.
DROP TRIGGER lyrics_fts_new;
DROP TRIGGER lyrics_fts_gone;
DROP TRIGGER lyrics_fts_changed;
DROP TABLE lyrics;
-- As in 0007: a rename re-parses every view, and album_front trips that parser.
PRAGMA legacy_alter_table = ON;
ALTER TABLE lyrics_new RENAME TO lyrics;
PRAGMA legacy_alter_table = OFF;
CREATE INDEX lyrics_by_recording ON lyrics(recording_id, kind);
-- Each file read clears its old versions first; the cascade from `file` uses it too.
CREATE INDEX lyrics_by_file ON lyrics(file_id) WHERE file_id IS NOT NULL;
-- A refetch replaces a version instead of adding one.
CREATE UNIQUE INDEX lyrics_one_per_version ON lyrics(recording_id, source, kind, ifnull(language, ''), ifnull(file_id, 0));
CREATE TRIGGER lyrics_fts_new AFTER INSERT ON lyrics BEGIN
    INSERT INTO lyrics_fts (rowid, body) VALUES (new.id, new.body);
END;
CREATE TRIGGER lyrics_fts_gone AFTER DELETE ON lyrics BEGIN
    INSERT INTO lyrics_fts (lyrics_fts, rowid, body) VALUES ('delete', old.id, old.body);
END;
CREATE TRIGGER lyrics_fts_changed AFTER UPDATE OF id, body ON lyrics BEGIN
    INSERT INTO lyrics_fts (lyrics_fts, rowid, body) VALUES ('delete', old.id, old.body);
    INSERT INTO lyrics_fts (rowid, body) VALUES (new.id, new.body);
END;

CREATE TABLE lyrics_lookup_new (
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    source        TEXT    NOT NULL CHECK (source IN ('lrclib','bandcamp','musixmatch','genius','netease','qq')),
    outcome       TEXT    NOT NULL CHECK (outcome IN ('found','instrumental','not_found')),
    looked_up_at  INTEGER NOT NULL,
    PRIMARY KEY (recording_id, source)
) STRICT, WITHOUT ROWID;
INSERT INTO lyrics_lookup_new SELECT recording_id, source, outcome, looked_up_at FROM lyrics_lookup;
DROP TABLE lyrics_lookup;
PRAGMA legacy_alter_table = ON;
ALTER TABLE lyrics_lookup_new RENAME TO lyrics_lookup;
PRAGMA legacy_alter_table = OFF;
