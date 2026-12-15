-- Downloads keep their history (owner, 2026-12-14: "history + failures: what, when, where to"):
-- where the file went stays after the library has it, when the last try ended, and what the file
-- is made as. SQLite can't loosen a CHECK in place, so the table is made again.
CREATE TABLE download_new (
    id            INTEGER PRIMARY KEY,
    recording_id  INTEGER NOT NULL UNIQUE REFERENCES recording(id) ON DELETE CASCADE,
    user_id       INTEGER REFERENCES user(id) ON DELETE SET NULL,
    -- `filed`: the file is in its folder, and a scan adds it to the library.
    state         TEXT    NOT NULL CHECK (state IN ('waiting','filed','done','failed')),
    -- Where it was filed (absolute); kept once the library has it, for the history.
    path          TEXT,
    -- What the file is made as (`DownloadFormat`); NULL: the server's setting when its turn comes.
    format        TEXT    CHECK (format IN ('original','opus','m4a','mp3')),
    attempts      INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_at       INTEGER,
    reason        TEXT,
    asked_at      INTEGER NOT NULL,
    -- When its last try ended (filed, or failed).
    finished_at   INTEGER,
    CHECK ((state = 'waiting') = (next_at IS NOT NULL)),
    CHECK (state <> 'filed' OR path IS NOT NULL)
) STRICT;

INSERT INTO download_new (id, recording_id, user_id, state, path, attempts, next_at, reason, asked_at)
SELECT id, recording_id, user_id, state, path, attempts, next_at, reason, asked_at FROM download;

DROP TABLE download;
-- SQLite re-parses every view on a table rename, and album_front's correlated subquery trips
-- that parser (`no such column: g.default_release_id` although the view is untouched); legacy
-- rename skips the rewrite. No view names `download`, so nothing else needs it.
PRAGMA legacy_alter_table = ON;
ALTER TABLE download_new RENAME TO download;
PRAGMA legacy_alter_table = OFF;

CREATE INDEX download_due ON download(next_at) WHERE state = 'waiting';
CREATE INDEX download_by_user ON download(user_id) WHERE user_id IS NOT NULL;
-- The history, the last ended first.
CREATE INDEX download_ended ON download(finished_at) WHERE finished_at IS NOT NULL;
