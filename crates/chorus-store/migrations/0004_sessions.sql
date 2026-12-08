-- chorus schema, part 4: browser sessions (docs/design/AUTH.md §Sessions).
--
-- A session is created by an OIDC login (or, later, a local-account login). The cookie carries a
-- 256-bit random token; only its blake3 hash is stored, so a database leak can't be replayed as
-- a login. Sessions slide: each use (at most once a minute) pushes `expires_at` forward.

CREATE TABLE session (
    hash          BLOB    PRIMARY KEY CHECK (length(hash) = 32),
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- How the session was established, for the "Devices & sessions" page and audits.
    method        TEXT    NOT NULL CHECK (method IN ('oidc','local')),
    created_at    INTEGER NOT NULL,
    last_used_at  INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX session_by_user ON session(user_id);
CREATE INDEX session_by_expiry ON session(expires_at);
