-- What the server was last told of the songs kept here (a sum of the list), and when (Unix ms) [G-312].
-- NULL: nothing yet.
ALTER TABLE sync_state ADD COLUMN kept_sum INTEGER;
ALTER TABLE sync_state ADD COLUMN kept_told_at INTEGER;
