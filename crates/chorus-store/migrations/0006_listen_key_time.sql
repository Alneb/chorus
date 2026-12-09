-- M2 hardening (session 004): the unlinked report aggregates every listen of a user per text key
-- (count, first and last time, newest id). With `listen_by_user_key` (user_id, messy_key) each row
-- also needed a table lookup for `listened_at`; with the time in the index the aggregate is read
-- from the index alone, in key order (no sort for the GROUP BY). Measured at 110k listens:
-- unlinked page 267 → 83 ms with this index, 40 ms with the query rewrite (docs/design/PERF.md
-- §"Scrobbles at 100k"). The new index has the old one as its prefix, so it replaces it.
CREATE INDEX listen_by_user_key_time ON listen(user_id, messy_key, listened_at);
DROP INDEX listen_by_user_key;
