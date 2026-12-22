-- Lookups that read a whole table (docs/scripts/queryplan.py found them).
-- A listen's text against every like of the user, resolved or not: `liked_by_key` only held the
-- unresolved ones, and answers for those come from this one too.
CREATE INDEX liked_by_text ON liked(user_id, messy_key) WHERE messy_key IS NOT NULL;
DROP INDEX liked_by_key;
-- The likes of a user, newest first, a page at a time.
CREATE INDEX liked_by_time ON liked(user_id, updated_at);
