-- Songs are found by a line of their lyrics. The words only: the text itself stays in `lyrics`.
CREATE VIRTUAL TABLE lyrics_fts USING fts5(
    body, content='lyrics', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
);
INSERT INTO lyrics_fts (lyrics_fts) VALUES ('rebuild');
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
