-- A file or a stream is of a recording, and every track of that recording plays from it (owner, 2026-12-23): the
-- single and the album have one file. `copy.track_id` only says where the file was found.
-- `own`: found on this very track. It goes before the others of its kind, so a remaster plays the remaster.
CREATE VIEW track_copy (track_id, own, id, recording_id, kind, status, playable, pick_rank, provider, file_id, segment_start_ms) AS
    SELECT t.id, c.track_id IS t.id, c.id, c.recording_id, c.kind, c.status, c.playable, c.pick_rank, c.provider, c.file_id, c.segment_start_ms
      FROM track t JOIN copy c ON c.recording_id = t.recording_id;

-- 1: no file was found on it; the album's kept list says the album has the song (`listed_songs.rs`).
ALTER TABLE track ADD COLUMN listed INTEGER NOT NULL DEFAULT 0 CHECK (listed IN (0, 1));
