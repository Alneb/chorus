-- M2: the user's accounts at the services listens are forwarded to (ListenBrainz, Last.fm).
-- docs/design/SCROBBLES.md §"Sink accounts" explains the model; conventions as in 0001.
--
-- `scrobble_sink` (0002) stays the user's on/off switch: listens are queued only while it is on.
-- This table holds what the forwarding needs: whose account it is and the credential, which is
-- **sealed** (XChaCha20-Poly1305 under a key derived from server.key, chorus-auth `Sealer`), so a
-- copy of the database alone reveals no token. The store never sees a plaintext credential.

CREATE TABLE sink_account (
    user_id          INTEGER NOT NULL,
    sink             TEXT    NOT NULL CHECK (sink IN ('listenbrainz','lastfm')),
    -- The account's name at the service (LB `user_name` from validate-token, Last.fm session
    -- name), for display only.
    account_name     TEXT    NOT NULL CHECK (length(trim(account_name)) > 0),
    -- version byte ‖ 24-byte nonce ‖ ciphertext+tag; the AAD binds it to (user, sink), so a
    -- sealed value copied onto another row does not open.
    sealed           BLOB    NOT NULL CHECK (length(sealed) > 25),
    -- Bumped whenever the credential is replaced. Marking an account broken names the generation
    -- that failed, so a credential set meanwhile is never disabled by a late answer for the old one
    -- (Navidrome's compare-and-delete lesson, docs/design/SCROBBLES.md).
    generation       INTEGER NOT NULL DEFAULT 1 CHECK (generation >= 1),
    -- `chorus_domain::outbox::AccountState`: active, or needs_auth after the service refused the
    -- credential (deliveries are then held without contacting the service).
    state            TEXT    NOT NULL DEFAULT 'active' CHECK (state IN ('active','needs_auth')),
    -- The last failure, for the UI: its class, a short text (never a credential) and when.
    last_error       TEXT    CHECK (last_error IS NULL OR last_error IN ('transient','permanent','auth','rate_limited')),
    last_error_text  TEXT,
    last_error_at    INTEGER,
    last_ok_at       INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    CHECK ((last_error IS NULL) = (last_error_at IS NULL)),
    CHECK (state <> 'needs_auth' OR coalesce(last_error, '') = 'auth'),
    PRIMARY KEY (user_id, sink),
    -- Removing the switch removes the account.
    FOREIGN KEY (user_id, sink) REFERENCES scrobble_sink(user_id, sink) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
