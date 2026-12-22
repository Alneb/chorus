-- When each background job last got through, so a restart doesn't run them all again at once
-- [G-456]. `version`: which chorus it was; a new one runs every job again.
CREATE TABLE background_run (
    name     TEXT PRIMARY KEY,
    ended_at INTEGER NOT NULL,
    failure  TEXT,
    version  TEXT NOT NULL
) STRICT;
