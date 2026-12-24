-- Whether the person was told that the server refused a change: once, also when that came long after they
-- made it. Those refused before this was kept count as told.
ALTER TABLE write_outbox_refused ADD COLUMN told INTEGER NOT NULL DEFAULT 0;
UPDATE write_outbox_refused SET told = 1;
