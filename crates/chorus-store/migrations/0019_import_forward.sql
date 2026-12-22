-- Whether an import's listens are sent on to the user's scrobble accounts (owner: opt-in per import,
-- docs/design/SCROBBLES.md question 3) [G-080]. Kept with the job, so one a restart interrupted goes on
-- as it was asked for.
ALTER TABLE import_job ADD COLUMN forward INTEGER NOT NULL DEFAULT 0 CHECK (forward IN (0, 1));
