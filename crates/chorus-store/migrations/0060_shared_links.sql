-- A link one person made by hand serves the others who heard the same text (docs/design/SCROBBLES.md §Links shared
-- between people) [G-139]: the method `shared`. SQLite can't widen a CHECK, so the table is made again.
CREATE TABLE listen_link_new (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    messy_key     TEXT    NOT NULL CHECK (length(messy_key) = 32),
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    -- `acoustid`: an audio fingerprint matched it; `provider`: a provider's own id did; `shared`: others chose it by hand.
    method        TEXT    NOT NULL CHECK (method IN ('manual','library','mbid','isrc','shared','acoustid','library_text','provider','musicbrainz')),
    confidence    REAL    NOT NULL CHECK (confidence BETWEEN 0.0 AND 1.0),
    why           TEXT    NOT NULL CHECK (length(trim(why)) > 0),
    linked_at     INTEGER NOT NULL,
    PRIMARY KEY (user_id, messy_key)
) STRICT, WITHOUT ROWID;
INSERT INTO listen_link_new (user_id, messy_key, recording_id, method, confidence, why, linked_at)
    SELECT user_id, messy_key, recording_id, method, confidence, why, linked_at FROM listen_link;
DROP TABLE listen_link;
-- As in 0007: a rename re-parses every view, and album_front trips that parser.
PRAGMA legacy_alter_table = ON;
ALTER TABLE listen_link_new RENAME TO listen_link;
PRAGMA legacy_alter_table = OFF;
CREATE INDEX listen_link_by_recording ON listen_link(recording_id);
-- What people said of a text, whoever they are.
CREATE INDEX listen_link_by_hand ON listen_link(messy_key) WHERE method = 'manual';
