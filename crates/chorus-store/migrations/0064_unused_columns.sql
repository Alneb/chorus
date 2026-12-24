-- What the first schema kept ready and nothing ever wrote [G-443]. A feature that needs one adds it then, in the
-- shape it needs.
-- As in 0007, a changed table re-parses every view and album_front trips that parser; dropping a column fails in
-- legacy mode too, so the view steps aside and comes back as it was.
DROP VIEW album_front;
ALTER TABLE file DROP COLUMN content_hash;
ALTER TABLE medium DROP COLUMN disc_id;
ALTER TABLE library_root DROP COLUMN scan_rules;
ALTER TABLE work_alias DROP COLUMN locale;
ALTER TABLE work DROP COLUMN parent_work_id;
ALTER TABLE work DROP COLUMN part_number;
DROP TABLE mb_redirect;
CREATE VIEW album_front AS
    SELECT g.id AS release_group_id,
           (SELECT r.id FROM release r WHERE r.release_group_id = g.id AND r.hidden = 0
            ORDER BY r.owned DESC, r.id IS g.default_release_id DESC, r.id LIMIT 1) AS release_id
    FROM release_group g;
