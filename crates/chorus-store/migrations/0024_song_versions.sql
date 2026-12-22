-- A song's versions point at it (`version_of`: another recording of the same song by the same
-- artist; which kind it is, its own `recording.version` says), and a track that is several songs of an
-- album in one points at each (`medley_of`) [G-019]. SQLite can't widen a CHECK, so the table is made
-- again.
CREATE TABLE recording_relation_new (
    from_recording  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    to_recording    INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    kind            TEXT    NOT NULL CHECK (kind IN ('version_of','medley_of','edit_of','remix_of','instrumental_of','a_cappella_of','karaoke_of','samples','dj_mix_of','mashup_of')),
    source          TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','auto')),
    confidence      REAL    CHECK (confidence IS NULL OR confidence BETWEEN 0.0 AND 1.0),
    PRIMARY KEY (from_recording, to_recording, kind),
    CHECK (from_recording <> to_recording)
) STRICT, WITHOUT ROWID;
INSERT INTO recording_relation_new SELECT from_recording, to_recording, kind, source, confidence FROM recording_relation;
DROP TABLE recording_relation;
-- As in 0007: a rename re-parses every view, and album_front trips that parser.
PRAGMA legacy_alter_table = ON;
ALTER TABLE recording_relation_new RENAME TO recording_relation;
PRAGMA legacy_alter_table = OFF;
CREATE INDEX recording_relation_to ON recording_relation(to_recording);
