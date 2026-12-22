-- Playlist files are switched by a setting of their own, `playlist_files` [G-196]. Until now a period of
-- 0 seconds meant "off": what was off stays off, with the usual period for when it is turned on.
INSERT INTO server_setting (key, value, updated_at)
SELECT 'playlist_files', 'false', updated_at FROM server_setting
WHERE key = 'playlist_sync_secs' AND value = '0'
ON CONFLICT (key) DO NOTHING;

UPDATE server_setting SET value = '60' WHERE key = 'playlist_sync_secs' AND value = '0';
