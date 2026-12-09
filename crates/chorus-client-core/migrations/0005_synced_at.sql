-- When the last sync pass completed (Unix ms): the UI's "as of" for mirrored reads.
ALTER TABLE sync_state ADD COLUMN synced_at INTEGER;
