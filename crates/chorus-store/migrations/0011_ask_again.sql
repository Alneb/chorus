-- Songs of listens and of playlists looked up while a streaming service gave no answer were kept as
-- "nothing sure" or "nothing found" for two weeks, though the service that was silent may have the
-- song. Nothing tells those apart now, so every such answer counts as broken off once: it is asked
-- again at the usual pace.
UPDATE listen_lookup SET outcome = 'failed' WHERE outcome IN ('unsure', 'no_result');
UPDATE playlist_entry_lookup SET outcome = 'failed' WHERE outcome IN ('unsure', 'no_result');
