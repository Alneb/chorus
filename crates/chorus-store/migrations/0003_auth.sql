-- chorus schema, part 3: devices and their credentials (docs/design/AUTH.md).
--
-- * Every client is a **device** of a user, with a kind and a scope set. Revoking a device bumps
--   its `generation`, which invalidates everything derived from it (app password, signed URLs)
--   without a lookup table of revoked tokens.
-- * **API keys** are stored as blake3 hashes only (keys are 256-bit random, so a fast hash is
--   enough; nothing to brute-force). The key itself is shown once, at creation.
-- * **App passwords** for legacy Subsonic token auth are not stored at all: they are derived as
--   HMAC(server key, device id, generation) and recomputed when checking a login.
-- * `oidc_identity` links an OpenID Connect subject to a user by (issuer, subject), never by
--   e-mail (ADR 0006).

ALTER TABLE user ADD COLUMN is_admin INTEGER NOT NULL DEFAULT 0 CHECK (is_admin IN (0, 1));

CREATE TABLE device (
    id            INTEGER PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    name          TEXT    NOT NULL CHECK (length(trim(name)) > 0),
    kind          TEXT    NOT NULL CHECK (kind IN ('chorus_app','subsonic_app','scrobbler','capture')),
    -- Comma-separated `Scope` wire names (chorus-domain `scope.rs`); parsed and validated on read.
    scopes        TEXT    NOT NULL,
    -- Whether the derived app password (legacy Subsonic u/p and u/t/s) is accepted.
    legacy_login  INTEGER NOT NULL DEFAULT 0 CHECK (legacy_login IN (0, 1)),
    generation    INTEGER NOT NULL DEFAULT 1 CHECK (generation >= 1),
    created_at    INTEGER NOT NULL,
    last_seen_at  INTEGER,
    revoked_at    INTEGER,
    UNIQUE (user_id, name)
) STRICT;

CREATE TABLE api_key (
    hash        BLOB    PRIMARY KEY CHECK (length(hash) = 32),
    device_id   INTEGER NOT NULL REFERENCES device(id) ON DELETE CASCADE,
    created_at  INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX api_key_by_device ON api_key(device_id);

CREATE TABLE oidc_identity (
    issuer      TEXT    NOT NULL,
    subject     TEXT    NOT NULL,
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (issuer, subject)
) STRICT, WITHOUT ROWID;
