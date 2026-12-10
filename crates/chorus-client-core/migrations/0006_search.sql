-- Offline search (MIRROR.md, open question 3, default): FTS5 over the mirrored albums,
-- recordings and artists. Kept by triggers on `doc`, so every write path (put, delete, the
-- snapshot's sweep) keeps it right. Its ranking is its own: exempt from the parity test.
CREATE VIRTUAL TABLE doc_search USING fts5(
    kind UNINDEXED,
    id UNINDEXED,
    title,
    names,
    tokenize = 'unicode61 remove_diacritics 2'
);

-- The searchable text of one document: (title, the people's names). NULL for other kinds.
CREATE VIEW doc_search_text AS
SELECT kind, id,
       CASE kind WHEN 'group' THEN json_extract(body, '$.group.title')
                 WHEN 'recording' THEN json_extract(body, '$.title')
                 WHEN 'artist' THEN json_extract(body, '$.name') END AS title,
       CASE kind WHEN 'group' THEN (SELECT group_concat(json_extract(value, '$.name') || ' ' ||
                                                        coalesce(json_extract(value, '$.credited_as'), ''), ' ')
                                    FROM json_each(body, '$.group.credit'))
                 WHEN 'recording' THEN (SELECT group_concat(json_extract(value, '$.name') || ' ' ||
                                                            coalesce(json_extract(value, '$.credited_as'), ''), ' ')
                                        FROM json_each(body, '$.credit'))
                 WHEN 'artist' THEN (SELECT group_concat(json_extract(value, '$.text'), ' ')
                                     FROM json_each(body, '$.aliases')) END AS names
FROM doc WHERE kind IN ('group', 'recording', 'artist');

CREATE TRIGGER doc_search_insert AFTER INSERT ON doc WHEN new.kind IN ('group', 'recording', 'artist') BEGIN
    INSERT INTO doc_search (kind, id, title, names)
        SELECT kind, id, title, names FROM doc_search_text WHERE kind = new.kind AND id = new.id;
END;
CREATE TRIGGER doc_search_update AFTER UPDATE OF body ON doc WHEN new.kind IN ('group', 'recording', 'artist') BEGIN
    DELETE FROM doc_search WHERE kind = old.kind AND id = old.id;
    INSERT INTO doc_search (kind, id, title, names)
        SELECT kind, id, title, names FROM doc_search_text WHERE kind = new.kind AND id = new.id;
END;
CREATE TRIGGER doc_search_delete AFTER DELETE ON doc WHEN old.kind IN ('group', 'recording', 'artist') BEGIN
    DELETE FROM doc_search WHERE kind = old.kind AND id = old.id;
END;

INSERT INTO doc_search (kind, id, title, names) SELECT kind, id, title, names FROM doc_search_text;
