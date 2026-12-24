-- A genre can be made one with another (docs/design/GENRES.md), so its id is kept from being used again, like
-- the ids of everything else that merges: the redirect and the undo still mean the old genre by it [G-331].
CREATE TRIGGER genre_retire AFTER DELETE ON genre BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('genre', OLD.id, OLD.uuid);
END;
