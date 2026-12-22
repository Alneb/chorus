-- The resolver's text step looks a listen's title up instead of scanning every title for a word of it
-- (docs/design/SCROBBLES.md §Matching) [G-083]. `chorus_domain::matching::title_key(text)`: the normalised
-- title. SQLite can't compute it, so rows without one are filled when the store opens; until then
-- a NULL is always looked at. Changing the normalisation means setting this column to NULL again.
ALTER TABLE recording_alias ADD COLUMN title_key TEXT;
CREATE INDEX recording_alias_by_title_key ON recording_alias(title_key);
