-- The server's own id (`SyncPage::server`), whatever its address: a server that moved finds this mirror by it.
ALTER TABLE sync_state ADD COLUMN server_id TEXT;
