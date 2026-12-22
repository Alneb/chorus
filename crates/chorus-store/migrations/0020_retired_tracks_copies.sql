-- Tracks and copies have public ids too (0001 did this for the kinds the change log names): the uuid of
-- a deleted one stays nameable [G-061].
CREATE TRIGGER track_retire AFTER DELETE ON track BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('track', OLD.id, OLD.uuid);
END;
CREATE TRIGGER copy_retire AFTER DELETE ON copy BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('copy', OLD.id, OLD.uuid);
END;
