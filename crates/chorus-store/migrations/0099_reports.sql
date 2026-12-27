-- What went wrong, told by the apps and the server themselves or written by a person, until somebody looked at it.
CREATE TABLE report (
  id       INTEGER PRIMARY KEY,
  -- NULL: the server itself.
  user_id  INTEGER REFERENCES user(id) ON DELETE CASCADE,
  kind     TEXT NOT NULL CHECK (kind IN ('auto', 'person')),
  -- Which app and version, on what.
  app      TEXT NOT NULL,
  what     TEXT NOT NULL,
  -- What went on just before, as the app tells it.
  detail   TEXT NOT NULL DEFAULT '',
  -- The server's own warnings of the minutes before.
  server   TEXT NOT NULL DEFAULT '',
  -- What makes two automatic ones the same trouble: it is counted, not listed again.
  same     TEXT NOT NULL,
  times    INTEGER NOT NULL DEFAULT 1 CHECK (times > 0),
  first_at INTEGER NOT NULL,
  last_at  INTEGER NOT NULL,
  done_at  INTEGER
) STRICT;
CREATE UNIQUE INDEX report_same ON report(same) WHERE kind = 'auto' AND done_at IS NULL;
CREATE INDEX report_last ON report(last_at);
CREATE INDEX report_user ON report(user_id);
