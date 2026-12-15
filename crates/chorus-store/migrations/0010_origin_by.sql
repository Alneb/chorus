-- Review fixes of 2026-12-15 (docs/REFACTOR-downloads-live.md).
--
-- 1. Who set a copy's origin (`chorus_domain::asset::OriginBy`), weakest first: `scan` (read
--    from the folder, re-read every scan), `download` (chorus's own download record), `owner` (a
--    manual edit). A weaker source never overwrites a stronger one: a free Bandcamp stream chorus
--    filed was read back as a purchase by every scan, and a scan could undo what the download
--    recorded.
ALTER TABLE copy ADD COLUMN origin_by TEXT NOT NULL DEFAULT 'scan' CHECK (origin_by IN ('scan','download','owner'));
-- The owner's provenance edits so far (their lock rows stay, for undo).
UPDATE copy SET origin_by = 'owner'
WHERE id IN (SELECT o.id FROM user_override o WHERE o.entity = 'copy' AND o.field = 'provenance');

-- 2. Where a filed download is, as the scan names files: its library directory and the path in
--    it. Matching the absolute `download.path` against `library_dir.path` as text missed a
--    directory stored with a trailing `/` or reached through a link, and nested directories made
--    the lookup pick any row. `path` stays, for the history.
ALTER TABLE download ADD COLUMN dir_id INTEGER REFERENCES library_dir(id) ON DELETE SET NULL;
ALTER TABLE download ADD COLUMN file_path TEXT;
UPDATE download SET (dir_id, file_path) = (
    SELECT l.id, substr(download.path, length(rtrim(l.path, '/')) + 2)
    FROM library_dir l
    WHERE substr(download.path, 1, length(rtrim(l.path, '/')) + 1) = rtrim(l.path, '/') || '/'
    ORDER BY length(l.path) DESC
    LIMIT 1
)
WHERE path IS NOT NULL;
CREATE INDEX download_file ON download(dir_id, file_path) WHERE file_path IS NOT NULL;
