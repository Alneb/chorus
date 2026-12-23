-- What the open questions on the Tidy page are, by class (G-382). Read-only; run against a copy of
-- the live database:   sqlite3 -readonly chorus.db < docs/scripts/review-classes.sql
-- The classes follow chorus_domain::identity (merge_recordings / group_editions) and the metadata
-- matcher (match_mb): the confidence says which rule asked, the evidence kinds what it saw.
-- It only reads. Counted on the live library on 2026-12-23: 29 open, all group_editions.
.headers on
.mode column

-- 1. How many, by kind.
SELECT kind, count(*) AS open FROM review_item WHERE state = 'open' GROUP BY kind ORDER BY open DESC;

-- 2. By the rule that asked (identity.rs: 0.7 = within 2 s but different ISRCs and no remaster word;
--    0.6 = 2-5 s apart; 0.5 = a length unknown, or two plain equal album titles; 0.4 = live beside studio).
SELECT kind, round(confidence, 2) AS confidence,
       (SELECT group_concat(k, '+') FROM (SELECT DISTINCT json_extract(e.value, '$.kind') AS k
          FROM json_each(r.evidence) e ORDER BY 1)) AS evidence,
       count(*) AS open
FROM review_item r WHERE state = 'open'
GROUP BY 1, 2, 3 ORDER BY open DESC LIMIT 40;

-- 3. merge_recordings by duration difference (the Duration evidence), in seconds.
SELECT CAST(json_extract(e.value, '$.delta_ms') / 1000 AS INTEGER) AS seconds_apart, count(*) AS open
FROM review_item r, json_each(r.evidence) e
WHERE r.state = 'open' AND r.kind = 'merge_recordings' AND json_extract(e.value, '$.kind') = 'duration'
GROUP BY 1 ORDER BY 1;

-- 4. How many distinct recordings the open merge questions touch (pairs grow as n·(n-1)/2 with
--    n copies of one song from several sources).
SELECT count(DISTINCT s.value) AS recordings_in_questions
FROM review_item r, json_each(r.subjects) s
WHERE r.state = 'open' AND r.kind = 'merge_recordings';

-- 5. group_editions: is one side an upload kept as a single (its service named no album)? Such a question
--    is only asked while the upload is about as long as a song of the other (rules-v5).
SELECT count(*) AS open,
       sum(EXISTS (SELECT 1 FROM json_each(r.subjects) s JOIN release_group g ON g.uuid = s.value
                    WHERE g.primary_type = 'single' AND g.mbid IS NULL AND json_extract(g.sources, '$.primary_type') IS NULL
                      AND NOT EXISTS (SELECT 1 FROM release o WHERE o.release_group_id = g.id AND o.owned = 1))) AS beside_an_upload
FROM review_item r WHERE r.state = 'open' AND r.kind = 'group_editions';
