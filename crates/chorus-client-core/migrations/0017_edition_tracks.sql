-- Which edition a song is on, by the edition document's rowid (as `doc_search`) [G-067]. Found by the text of the
-- documents, naming one song read every album of the library. An unchanged document is left alone.
CREATE TABLE edition_track (
    track    TEXT    NOT NULL,
    edition  INTEGER NOT NULL,
    PRIMARY KEY (track, edition)
) STRICT, WITHOUT ROWID;
CREATE INDEX edition_track_by_edition ON edition_track(edition);

CREATE TRIGGER edition_track_insert AFTER INSERT ON doc WHEN new.kind = 'edition' BEGIN
    INSERT OR IGNORE INTO edition_track (track, edition)
        SELECT t.value ->> 'id', new.rowid FROM json_each(new.body, '$.media') m, json_each(m.value, '$.tracks') t;
END;
CREATE TRIGGER edition_track_update AFTER UPDATE OF body ON doc WHEN new.kind = 'edition' AND new.body <> old.body BEGIN
    DELETE FROM edition_track WHERE edition = old.rowid;
    INSERT OR IGNORE INTO edition_track (track, edition)
        SELECT t.value ->> 'id', new.rowid FROM json_each(new.body, '$.media') m, json_each(m.value, '$.tracks') t;
END;
CREATE TRIGGER edition_track_delete AFTER DELETE ON doc WHEN old.kind = 'edition' BEGIN
    DELETE FROM edition_track WHERE edition = old.rowid;
END;

INSERT OR IGNORE INTO edition_track (track, edition)
    SELECT t.value ->> 'id', d.rowid FROM doc d, json_each(d.body, '$.media') m, json_each(m.value, '$.tracks') t
    WHERE d.kind = 'edition';
