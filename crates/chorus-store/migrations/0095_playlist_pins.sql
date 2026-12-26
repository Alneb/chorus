-- The playlists a person pinned: they stand first in every list of theirs, a shared one too (owner, 2026-12-26).
CREATE TABLE playlist_pin (
  user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
  playlist_id INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
  PRIMARY KEY (user_id, playlist_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX playlist_pin_by_playlist ON playlist_pin(playlist_id);
