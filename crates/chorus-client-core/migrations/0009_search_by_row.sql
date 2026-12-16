-- The search index names its rows by the document's rowid. Found by `kind` and `id`, which FTS5 doesn't
-- index, every document written over an old one read the whole index: a page of 500 in a library of
-- 20,000 held the write lock for seconds (longer than a play event waits for it on a phone: "database is
-- locked", owner 2026-12-17). An unchanged document is left alone.
DROP TRIGGER doc_search_insert;
DROP TRIGGER doc_search_update;
DROP TRIGGER doc_search_delete;
DROP TABLE doc_search;
CREATE VIRTUAL TABLE doc_search USING fts5(
    kind UNINDEXED,
    id UNINDEXED,
    title,
    names,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER doc_search_insert AFTER INSERT ON doc WHEN new.kind IN ('group', 'recording', 'artist') BEGIN
    INSERT INTO doc_search (rowid, kind, id, title, names)
        SELECT new.rowid, kind, id, title, names FROM doc_search_text WHERE kind = new.kind AND id = new.id;
END;
CREATE TRIGGER doc_search_update AFTER UPDATE OF body ON doc
WHEN new.kind IN ('group', 'recording', 'artist') AND new.body <> old.body BEGIN
    DELETE FROM doc_search WHERE rowid = old.rowid;
    INSERT INTO doc_search (rowid, kind, id, title, names)
        SELECT new.rowid, kind, id, title, names FROM doc_search_text WHERE kind = new.kind AND id = new.id;
END;
CREATE TRIGGER doc_search_delete AFTER DELETE ON doc WHEN old.kind IN ('group', 'recording', 'artist') BEGIN
    DELETE FROM doc_search WHERE rowid = old.rowid;
END;

INSERT INTO doc_search (rowid, kind, id, title, names)
    SELECT d.rowid, t.kind, t.id, t.title, t.names FROM doc_search_text t JOIN doc d ON d.kind = t.kind AND d.id = t.id;
