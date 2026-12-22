-- What the scan made of the files (merges, questions, linked listens), as JSON: it survives a restart
-- [G-003]. Of a scan of several directories the last one's row holds the sum. NULL: it didn't get there.
ALTER TABLE scan ADD COLUMN found TEXT CHECK (found IS NULL OR json_valid(found));
