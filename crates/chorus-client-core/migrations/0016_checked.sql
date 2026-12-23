-- When the mirror was last compared with the server, document by document (Unix ms), or copied whole [G-478].
-- NULL: never, so it is compared soon.
ALTER TABLE sync_state ADD COLUMN checked_at INTEGER;
