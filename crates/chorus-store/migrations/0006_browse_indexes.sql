-- 0006: indexes for the browse lists, found by the perf harness at 100k tracks (docs/design/PERF.md).
--
-- Album pages select their 50 ids first, straight from an index, and only then compute the
-- per-album columns (credit, track count, duration). Before, every page computed those for every
-- release and sorted the lot: about 60 ms per page at 7.7k releases.

-- "newest" order: created_at DESC, id DESC, read backwards.
CREATE INDEX release_by_created ON release(created_at, id);

-- "name" order: the primary alias, case-insensitively (the same collation the query sorts by).
CREATE INDEX release_alias_primary_by_text ON release_alias(text COLLATE NOCASE, release_id) WHERE is_primary = 1;

-- "artist" order: the first credited artist as it reads. Every release has one (the store
-- refuses files that credit no album artist).
CREATE INDEX release_credit_first_by_name ON release_credit(credited_as COLLATE NOCASE, release_id) WHERE position = 0;
