-- chorus schema: users, the library index, the change log, devices and credentials, sessions,
-- the play queue.
--
-- One file on purpose: migrations 0001–0010 of M1 development were squashed into this one before
-- the first deployment (session 004; the old files are in git history up to commit a04f3ec).
-- From here on migrations are permanent: never edit this file, add 0002_… instead.
--
-- Conventions (docs/design/STORE.md explains each):
-- * Every table is STRICT: a TEXT can't land in an INTEGER column by accident.
-- * Enum columns carry CHECK (… IN (…)) with the wire names from chorus-domain's `wire_enum!`
--   types; the store's tests insert every `ALL` value, so the schema can't fall behind the enum.
-- * Times are Unix milliseconds (INTEGER), matching chorus-domain's `UnixMs`.
-- * Names live in *_alias tables (Koito's pattern): exactly one primary per entity, enforced by a
--   partial unique index, mirroring chorus-domain's `Aliases`.
-- * Artist credits are ordered parts (MusicBrainz's model); the display string is never stored.
-- * The files on disk are the library's truth. Everything in the "library index" section can be
--   rebuilt by a rescan; user data (listens, likes, playlists, in later migrations) cannot.

-- ───────────────────────────── users ─────────────────────────────

CREATE TABLE user (
    id             INTEGER PRIMARY KEY,
    name           TEXT    NOT NULL UNIQUE CHECK (length(trim(name)) > 0),
    created_at     INTEGER NOT NULL,
    is_admin       INTEGER NOT NULL DEFAULT 0 CHECK (is_admin IN (0, 1)),
    -- A local password (docs/design/AUTH.md §Password login), as an argon2id PHC string
    -- (`$argon2id$v=19$m=…,t=…,p=…$salt$hash`): the parameters travel with the hash, so they can
    -- be raised without a migration. NULL = no password (OIDC, proxy or device keys only).
    -- chorus-auth hashes and verifies; the store never sees a plaintext password.
    password_hash  TEXT    CHECK (password_hash IS NULL OR password_hash LIKE '$argon2id$%'),
    -- Part of every URL signed for this user's browser sessions. `chorusd user logout` bumps it,
    -- so those URLs die with the sessions (as a device's do with its generation).
    generation     INTEGER NOT NULL DEFAULT 1 CHECK (generation >= 1)
) STRICT;

-- ───────────────────────────── library index ─────────────────────────────

CREATE TABLE artist (
    id          INTEGER PRIMARY KEY,
    mbid        TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    -- How the artist sorts ("Beatles, The"); NULL = sort by the primary alias.
    sort_name   TEXT,
    created_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE artist_alias (
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    text        TEXT    NOT NULL CHECK (length(trim(text)) > 0),
    source      TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','scrobble')),
    is_primary  INTEGER NOT NULL CHECK (is_primary IN (0, 1)),
    PRIMARY KEY (artist_id, text)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX artist_alias_one_primary ON artist_alias(artist_id) WHERE is_primary = 1;
-- Resolving a tag's artist name to an existing artist is the scanner's hottest lookup.
CREATE INDEX artist_alias_by_text ON artist_alias(text COLLATE NOCASE);

-- The abstract album (all editions). Optional: a release without MusicBrainz data has none yet.
CREATE TABLE release_group (
    id          INTEGER PRIMARY KEY,
    mbid        TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    created_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE release (
    id                INTEGER PRIMARY KEY,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE SET NULL,
    mbid              TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    year              INTEGER CHECK (year IS NULL OR year BETWEEN 1000 AND 9999),
    -- Identity of a release found only through tags: normalised (album artist credit, title).
    -- Two files with the same tag album + album artist are the same release. Matching on
    -- MusicBrainz later merges these into the MBID's release.
    tag_key           TEXT UNIQUE,
    created_at        INTEGER NOT NULL
) STRICT;

CREATE TABLE release_alias (
    release_id  INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    text        TEXT    NOT NULL CHECK (length(trim(text)) > 0),
    source      TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','scrobble')),
    is_primary  INTEGER NOT NULL CHECK (is_primary IN (0, 1)),
    PRIMARY KEY (release_id, text)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX release_alias_one_primary ON release_alias(release_id) WHERE is_primary = 1;

CREATE TABLE release_credit (
    release_id   INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    position     INTEGER NOT NULL CHECK (position >= 0),
    artist_id    INTEGER NOT NULL REFERENCES artist(id),
    credited_as  TEXT    NOT NULL,
    join_phrase  TEXT    NOT NULL DEFAULT '',
    PRIMARY KEY (release_id, position)
) STRICT, WITHOUT ROWID;
CREATE INDEX release_credit_by_artist ON release_credit(artist_id);

-- Indexes for the browse lists, found by the perf harness at 100k tracks (docs/design/PERF.md).
-- Album pages select their 50 ids first, straight from an index, and only then compute the
-- per-album columns (credit, track count, duration).

-- "newest" order: created_at DESC, id DESC, read backwards.
CREATE INDEX release_by_created ON release(created_at, id);

-- "name" order: the primary alias, case-insensitively (the same collation the query sorts by).
CREATE INDEX release_alias_primary_by_text ON release_alias(text COLLATE NOCASE, release_id) WHERE is_primary = 1;

-- "artist" order: the first credited artist as it reads. Every release has one (the store
-- refuses files that credit no album artist).
CREATE INDEX release_credit_first_by_name ON release_credit(credited_as COLLATE NOCASE, release_id) WHERE position = 0;

CREATE TABLE recording (
    id           INTEGER PRIMARY KEY,
    mbid         TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    isrc         TEXT CHECK (isrc IS NULL OR length(isrc) = 12),
    duration_ms  INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    -- Same idea as release.tag_key: normalised (artist credit, title, release key) for
    -- recordings known only from tags.
    tag_key      TEXT UNIQUE,
    created_at   INTEGER NOT NULL
) STRICT;
CREATE INDEX recording_by_isrc ON recording(isrc) WHERE isrc IS NOT NULL;

CREATE TABLE recording_alias (
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    text          TEXT    NOT NULL CHECK (length(trim(text)) > 0),
    source        TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','scrobble')),
    is_primary    INTEGER NOT NULL CHECK (is_primary IN (0, 1)),
    PRIMARY KEY (recording_id, text)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX recording_alias_one_primary ON recording_alias(recording_id) WHERE is_primary = 1;

CREATE TABLE recording_credit (
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL CHECK (position >= 0),
    artist_id     INTEGER NOT NULL REFERENCES artist(id),
    credited_as   TEXT    NOT NULL,
    join_phrase   TEXT    NOT NULL DEFAULT '',
    PRIMARY KEY (recording_id, position)
) STRICT, WITHOUT ROWID;
CREATE INDEX recording_credit_by_artist ON recording_credit(artist_id);

-- A recording as it appears on a release. Numbers are nullable and not unique: messy legacy
-- tags repeat or omit them, and the index must still hold every file (fixed in triage, later).
CREATE TABLE track (
    id            INTEGER PRIMARY KEY,
    release_id    INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    disc          INTEGER CHECK (disc IS NULL OR disc >= 0),
    number        INTEGER CHECK (number IS NULL OR number >= 0),
    UNIQUE (release_id, recording_id)
) STRICT;
CREATE INDEX track_by_recording ON track(recording_id);

-- A local audio file: one `Asset::LocalFile`. `path` is a `LibPath` (relative to the library
-- root, first component = the tree). size + mtime are the scanner's fast path: unchanged → the
-- tags are not re-read.
CREATE TABLE local_file (
    id             INTEGER PRIMARY KEY,
    path           TEXT    NOT NULL UNIQUE CHECK (length(path) > 0 AND substr(path, 1, 1) <> '/'),
    tree           TEXT    CHECK (tree IS NULL OR tree IN ('ORIGINALS','Sync','SORT','Discover')),
    track_id       INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE,
    codec          TEXT    NOT NULL CHECK (codec IN ('flac','alac','wav','aiff','wavpack','ape','mp3','aac','opus','vorbis','other')),
    size           INTEGER NOT NULL CHECK (size >= 0),
    mtime_ms       INTEGER NOT NULL,
    duration_ms    INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    bitrate_kbps   INTEGER CHECK (bitrate_kbps IS NULL OR bitrate_kbps >= 0),
    sample_rate    INTEGER CHECK (sample_rate IS NULL OR sample_rate > 0),
    channels       INTEGER CHECK (channels IS NULL OR channels > 0),
    has_lrc        INTEGER NOT NULL DEFAULT 0 CHECK (has_lrc IN (0, 1)),
    -- The scan generation that last saw this file; files not seen by a finished scan are gone.
    seen_scan      INTEGER NOT NULL,
    scanned_at     INTEGER NOT NULL
) STRICT;
CREATE INDEX local_file_by_track ON local_file(track_id);
CREATE INDEX local_file_by_seen ON local_file(seen_scan);

-- ───────────────────────────── the change log ─────────────────────────────
-- Every write appends here in the same transaction (chorus-store's `WriteTx`). Clients sync with
-- `GET /api/sync?since=<seq>`. AUTOINCREMENT on purpose: a seq is never reused, even after the
-- newest rows are deleted by compaction, so a client cursor can never point at a different change.
CREATE TABLE change (
    seq       INTEGER PRIMARY KEY AUTOINCREMENT,
    at        INTEGER NOT NULL,
    -- NULL = shared (every user sees it); otherwise private to this user (`Change::visibility`).
    user_id   INTEGER REFERENCES user(id) ON DELETE CASCADE,
    entity    TEXT    NOT NULL,
    -- The serialised `chorus_domain::change::Change`.
    body      TEXT    NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE INDEX change_by_user ON change(user_id, seq);

-- Scanner runs: progress, counts, and the generation number used by `local_file.seen_scan`.
CREATE TABLE scan (
    id           INTEGER PRIMARY KEY,
    started_at   INTEGER NOT NULL,
    finished_at  INTEGER,
    state        TEXT    NOT NULL CHECK (state IN ('running','finished','failed')),
    files_seen   INTEGER NOT NULL DEFAULT 0,
    files_read   INTEGER NOT NULL DEFAULT 0,
    files_new    INTEGER NOT NULL DEFAULT 0,
    files_gone   INTEGER NOT NULL DEFAULT 0,
    errors       INTEGER NOT NULL DEFAULT 0,
    note         TEXT
) STRICT;

-- ───────────────────────────── devices and credentials ─────────────────────────────
-- docs/design/AUTH.md.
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
-- One identity per issuer per user: a second subject of the same IdP can never be linked to an
-- account that already has one, even if two first logins race (session-004 review, finding 3).
CREATE UNIQUE INDEX oidc_identity_one_per_issuer ON oidc_identity(user_id, issuer);

-- ───────────────────────────── browser sessions ─────────────────────────────
-- docs/design/AUTH.md §Sessions.
--
-- A session is created by an OIDC login or a local password login. The cookie carries a
-- 256-bit random token; only its blake3 hash is stored, so a database leak can't be replayed as
-- a login. Sessions slide: each use (at most once a minute) pushes `expires_at` forward, up to an absolute
-- lifetime enforced by the session query.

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

-- ───────────────────────────── the play queue ─────────────────────────────
-- Chorus Connect. One per user (the owner's choice:
-- Spotify's model). Stored as one JSON document: a queue is read and written whole, never
-- queried inside, and one row keeps every edit atomic. `chorus_domain::queue::Queue` re-validates
-- its invariants when the body is read back. `version` mirrors the body's version so a stale
-- edit can be refused without parsing.
CREATE TABLE play_queue (
    user_id      INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
    version      INTEGER NOT NULL,
    body         TEXT    NOT NULL CHECK (json_valid(body)),
    -- Where the player was in the current entry, for handing off and resuming. Reported by the
    -- active player; not part of the version (position moves constantly, edits don't).
    position_ms  INTEGER NOT NULL DEFAULT 0,
    updated_at   INTEGER NOT NULL
) STRICT;
