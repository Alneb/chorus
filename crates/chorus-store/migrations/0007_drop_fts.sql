-- 0007: drop the FTS5 search of migration 0002.
--
-- Search moved out of SQLite into chorus-search, an in-memory index built from the library tables
-- and rebuilt when the library changes (docs/design/SEARCH.md). FTS5 could not rank every match
-- fast enough (bm25 scores one row at a time: ~40 ms for "the" at 100k tracks) and had no place
-- for importance signals. Nothing reads these tables any more; dropping them also removes the
-- alias triggers, so library writes stop paying for an index nobody uses.

DROP TRIGGER IF EXISTS artist_alias_ai;
DROP TRIGGER IF EXISTS artist_alias_ad;
DROP TRIGGER IF EXISTS release_alias_ai;
DROP TRIGGER IF EXISTS release_alias_ad;
DROP TRIGGER IF EXISTS name_doc_ai;
DROP TRIGGER IF EXISTS name_doc_ad;
DROP TRIGGER IF EXISTS recording_doc_ai;
DROP TRIGGER IF EXISTS recording_doc_ad;
DROP TRIGGER IF EXISTS recording_doc_au;
DROP TABLE IF EXISTS name_fts;
DROP TABLE IF EXISTS recording_fts;
DROP TABLE IF EXISTS name_doc;
DROP TABLE IF EXISTS recording_doc;
