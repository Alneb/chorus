-- Which songs and albums have which genre (`GET /api/genres/index`), for browsing them without the server [G-332].
-- No change says that a genre moved, so it is asked for now and then: `asked_at` (Unix ms), and `version` for
-- the server to say that nothing changed. `body` NULL: this server or this account has none to give.
CREATE TABLE genre_index (
    id        INTEGER PRIMARY KEY CHECK (id = 1),
    version   TEXT,
    asked_at  INTEGER NOT NULL,
    body      TEXT
) STRICT;
