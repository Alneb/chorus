-- What a name written in another script is sorted by: its reading in Latin letters, or an artist's own sort name
-- [G-368]. SQLite can't read Japanese, so the program fills it (`sorts_as.rs`) when it commits and when the store
-- opens. NULL: the name sorts as it is written, or, beyond U+024F, hasn't been looked at yet. The program asks for
-- those in the very words of the partial indexes below.
-- An artist's is a key as `sort_key` is; the others are compared without case, as their names are.
ALTER TABLE artist_alias ADD COLUMN sorts_as TEXT;
ALTER TABLE release_alias ADD COLUMN sorts_as TEXT;
ALTER TABLE track ADD COLUMN sorts_as TEXT;
ALTER TABLE artist_credit_part ADD COLUMN sorts_as TEXT;

CREATE INDEX artist_alias_unread ON artist_alias(artist_id) WHERE sorts_as IS NULL AND is_primary = 1 AND text GLOB '*[^ -ɏ]*';
CREATE INDEX release_alias_unread ON release_alias(release_id) WHERE sorts_as IS NULL AND is_primary = 1 AND text GLOB '*[^ -ɏ]*';
CREATE INDEX track_unread ON track(id) WHERE sorts_as IS NULL AND title GLOB '*[^ -ɏ]*';
CREATE INDEX artist_credit_part_unread ON artist_credit_part(credit_id) WHERE sorts_as IS NULL AND position = 0 AND credited_as GLOB '*[^ -ɏ]*';

-- The lists walk these, as they walked those on the bare names.
DROP INDEX artist_alias_primary_by_sort;
CREATE INDEX artist_alias_primary_by_sort ON artist_alias(ifnull(sorts_as, sort_key), artist_id) WHERE is_primary = 1;
DROP INDEX release_alias_primary_by_text;
CREATE INDEX release_alias_primary_by_text ON release_alias(ifnull(sorts_as, text) COLLATE NOCASE, release_id) WHERE is_primary = 1;
DROP INDEX artist_credit_part_first_by_name;
CREATE INDEX artist_credit_part_first_by_name ON artist_credit_part(ifnull(sorts_as, credited_as) COLLATE NOCASE, credit_id) WHERE position = 0;

-- Another title, another sort name or a romanised name is looked at anew.
CREATE TRIGGER track_retitled AFTER UPDATE OF title ON track WHEN OLD.title <> NEW.title AND NEW.sorts_as IS NOT NULL BEGIN
    UPDATE track SET sorts_as = NULL WHERE id = NEW.id;
END;
CREATE TRIGGER artist_sort_name_changed AFTER UPDATE OF sort_name ON artist WHEN OLD.sort_name IS NOT NEW.sort_name BEGIN
    UPDATE artist_alias SET sorts_as = NULL WHERE artist_id = NEW.id AND sorts_as IS NOT NULL;
END;
CREATE TRIGGER artist_romanised AFTER INSERT ON artist_alias WHEN NEW.kind = 'romanised' BEGIN
    UPDATE artist_alias SET sorts_as = NULL WHERE artist_id = NEW.artist_id AND sorts_as IS NOT NULL;
END;
