-- One file that holds several songs, divided by its CUE sheet [G-060]: a copy that is a range of a local file plays
-- too. A range of a stream doesn't yet [G-007].
-- As in 0064, the views that a changed table trips step aside and come back as they were.
DROP VIEW album_front;
DROP VIEW track_copy;
ALTER TABLE copy DROP COLUMN playable;
-- Whether chorus can play this copy now: a file here, whole or a part of it, or a provider's whole stream (cached
-- copies and discs join as they are built). Every "can it play" query reads this.
ALTER TABLE copy ADD COLUMN playable INTEGER GENERATED ALWAYS AS (
    status = 'present' AND (kind = 'local' OR (kind = 'remote' AND segment_start_ms IS NULL))) VIRTUAL;
CREATE VIEW track_copy (track_id, own, id, recording_id, kind, status, playable, pick_rank, provider, file_id) AS
    SELECT t.id, c.track_id IS t.id, c.id, c.recording_id, c.kind, c.status, c.playable, c.pick_rank, c.provider, c.file_id
      FROM track t JOIN copy c ON c.recording_id = t.recording_id;
CREATE VIEW album_front AS
    SELECT g.id AS release_group_id,
           (SELECT r.id FROM release r WHERE r.release_group_id = g.id AND r.hidden = 0
            ORDER BY r.owned DESC, r.id IS g.default_release_id DESC, r.id LIMIT 1) AS release_id
    FROM release_group g;
-- The files that are divided: a handful, asked for by every scan and before every change to a file.
CREATE INDEX copy_by_part ON copy(file_id) WHERE segment_start_ms IS NOT NULL;
