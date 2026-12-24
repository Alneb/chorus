-- Songs are found by a line of their lyrics. The words only: the text itself stays in `lyrics`.
CREATE VIRTUAL TABLE lyrics_words USING fts5(
    body, content='lyrics', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
);
INSERT INTO lyrics_words (lyrics_words) VALUES ('rebuild');
CREATE TRIGGER lyrics_words_new AFTER INSERT ON lyrics BEGIN
    INSERT INTO lyrics_words (rowid, body) VALUES (new.id, new.body);
END;
CREATE TRIGGER lyrics_words_gone AFTER DELETE ON lyrics BEGIN
    INSERT INTO lyrics_words (lyrics_words, rowid, body) VALUES ('delete', old.id, old.body);
END;
CREATE TRIGGER lyrics_words_changed AFTER UPDATE OF id, body ON lyrics BEGIN
    INSERT INTO lyrics_words (lyrics_words, rowid, body) VALUES ('delete', old.id, old.body);
    INSERT INTO lyrics_words (rowid, body) VALUES (new.id, new.body);
END;
