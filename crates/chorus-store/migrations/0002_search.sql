-- chorus schema, part 2: full-text search (FTS5), replacing M1's LIKE stopgap.
--
-- Two indexes, both "external content" FTS5 tables over ordinary tables, kept in sync by
-- triggers, so no Rust code path can forget to index something:
-- * `name_fts` over `name_doc`: every alias of every artist and release (one row per spelling,
--   so "Beyonce" finds "Beyoncé" and an old imported spelling still finds the artist).
-- * `recording_fts` over `recording_doc`: one row per recording with its title, artist credit
--   and release names in one text, so a query mixing words ("simon bridge") matches a track whose
--   artist has one word and whose album has the other. The store refreshes a recording's doc
--   with one SQL statement whenever its track rows change (`WriteTx::refresh_recording_doc`).
--
-- Tokenizer: unicode61 with remove_diacritics 2 (é = e, ñ = n, also for composed characters), and
-- prefix indexes for 2- and 3-letter prefixes, so search-as-you-type stays an index lookup.

CREATE TABLE name_doc (
    id    INTEGER PRIMARY KEY,
    kind  TEXT    NOT NULL CHECK (kind IN ('artist', 'release')),
    ref   INTEGER NOT NULL,
    text  TEXT    NOT NULL,
    UNIQUE (kind, ref, text)
) STRICT;

CREATE VIRTUAL TABLE name_fts USING fts5(
    text, content = 'name_doc', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
);

CREATE TRIGGER name_doc_ai AFTER INSERT ON name_doc BEGIN
    INSERT INTO name_fts (rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER name_doc_ad AFTER DELETE ON name_doc BEGIN
    INSERT INTO name_fts (name_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;

-- Aliases feed name_doc. (Alias text is part of the alias primary key, so it is never UPDATEd.)
CREATE TRIGGER artist_alias_ai AFTER INSERT ON artist_alias BEGIN
    INSERT OR IGNORE INTO name_doc (kind, ref, text) VALUES ('artist', new.artist_id, new.text);
END;
CREATE TRIGGER artist_alias_ad AFTER DELETE ON artist_alias BEGIN
    DELETE FROM name_doc WHERE kind = 'artist' AND ref = old.artist_id AND text = old.text;
END;
CREATE TRIGGER release_alias_ai AFTER INSERT ON release_alias BEGIN
    INSERT OR IGNORE INTO name_doc (kind, ref, text) VALUES ('release', new.release_id, new.text);
END;
CREATE TRIGGER release_alias_ad AFTER DELETE ON release_alias BEGIN
    DELETE FROM name_doc WHERE kind = 'release' AND ref = old.release_id AND text = old.text;
END;

CREATE TABLE recording_doc (
    recording_id  INTEGER PRIMARY KEY REFERENCES recording(id) ON DELETE CASCADE,
    text          TEXT NOT NULL
) STRICT;

CREATE VIRTUAL TABLE recording_fts USING fts5(
    text, content = 'recording_doc', content_rowid = 'recording_id',
    tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
);

CREATE TRIGGER recording_doc_ai AFTER INSERT ON recording_doc BEGIN
    INSERT INTO recording_fts (rowid, text) VALUES (new.recording_id, new.text);
END;
CREATE TRIGGER recording_doc_ad AFTER DELETE ON recording_doc BEGIN
    INSERT INTO recording_fts (recording_fts, rowid, text) VALUES ('delete', old.recording_id, old.text);
END;
CREATE TRIGGER recording_doc_au AFTER UPDATE ON recording_doc BEGIN
    INSERT INTO recording_fts (recording_fts, rowid, text) VALUES ('delete', old.recording_id, old.text);
    INSERT INTO recording_fts (rowid, text) VALUES (new.recording_id, new.text);
END;

-- Databases created before this migration: index what already exists.
INSERT OR IGNORE INTO name_doc (kind, ref, text) SELECT 'artist', artist_id, text FROM artist_alias;
INSERT OR IGNORE INTO name_doc (kind, ref, text) SELECT 'release', release_id, text FROM release_alias;
INSERT INTO recording_doc (recording_id, text)
SELECT rec.id,
       COALESCE((SELECT group_concat(text, ' ') FROM recording_alias WHERE recording_id = rec.id), '') || ' ' ||
       COALESCE((SELECT group_concat(credited_as, ' ') FROM recording_credit WHERE recording_id = rec.id), '') || ' ' ||
       COALESCE((SELECT group_concat(ra.text, ' ') FROM track t JOIN release_alias ra ON ra.release_id = t.release_id
                 WHERE t.recording_id = rec.id), '')
FROM recording rec;
