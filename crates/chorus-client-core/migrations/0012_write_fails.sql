-- How often the server failed (500) at a waiting write, and since when: one it fails at for good is set aside in
-- the end, however often the app was closed in between.
ALTER TABLE write_outbox ADD COLUMN failed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE write_outbox ADD COLUMN failed_since INTEGER;
