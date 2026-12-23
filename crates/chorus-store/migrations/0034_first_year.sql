-- The year an edition is listed under: its own, else its album's first: as a source says, else of the album's
-- earliest dated edition (as the album's own page counts it).
DROP VIEW release_year;
CREATE VIEW release_year AS
    SELECT r.id AS release_id,
           coalesce(r.date_year,
                    (SELECT CAST(substr(g.first_date, 1, 4) AS INTEGER) FROM release_group g WHERE g.id = r.release_group_id),
                    (SELECT min(o.date_year) FROM release o WHERE o.release_group_id = r.release_group_id)) AS year
    FROM release r;
