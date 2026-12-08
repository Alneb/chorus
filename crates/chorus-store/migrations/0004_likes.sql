-- M2: likes (love/hate per user per recording), album and artist stars, and outbox jobs other
-- than listens (mirroring likes to ListenBrainz/Last.fm, deleting listens at ListenBrainz).
-- docs/design/SCROBBLES.md §Likes and §Deletes explain the model; conventions as in 0001.

-- How a user feels about a track (`chorus_domain::like`). No row = no feeling.
--
-- The target is a library recording when chorus knows it, else the text a client named (Last.fm
-- `track.love` of a track heard elsewhere) or only a recording MBID (ListenBrainz feedback). The
-- text is kept for every like, recording or not, so a like survives a rescan that drops its
-- recording (`ON DELETE SET NULL`, then relinked by text or MBID like a listen) instead of
-- vanishing with it: user data is never rebuilt by a rescan.
--
-- Uniqueness (one like per user and recording, or per text key / MBID while unlinked) is kept by
-- the store inside the write transaction, not by UNIQUE indexes: a rescan's SET NULL could make
-- two rows collide, and a constraint failing inside the scanner's delete would stop the scan.
CREATE TABLE liked (
    id              INTEGER PRIMARY KEY,
    user_id         INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    recording_id    INTEGER REFERENCES recording(id) ON DELETE SET NULL,
    -- `MessyKey` of (artist, title, release), with the text it was made from.
    messy_key       TEXT    CHECK (messy_key IS NULL OR length(messy_key) = 32),
    artist          TEXT    CHECK (artist IS NULL OR length(trim(artist)) > 0),
    title           TEXT    CHECK (title IS NULL OR length(trim(title)) > 0),
    release         TEXT,
    recording_mbid  TEXT    CHECK (recording_mbid IS NULL OR length(recording_mbid) = 36),
    feeling         TEXT    NOT NULL CHECK (feeling IN ('love','hate')),
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    CHECK ((artist IS NULL) = (title IS NULL)),
    CHECK ((messy_key IS NULL) = (artist IS NULL)),
    CHECK (recording_id IS NOT NULL OR messy_key IS NOT NULL OR recording_mbid IS NOT NULL)
) STRICT;
CREATE INDEX liked_by_recording ON liked(user_id, recording_id) WHERE recording_id IS NOT NULL;
CREATE INDEX liked_by_key ON liked(user_id, messy_key) WHERE recording_id IS NULL AND messy_key IS NOT NULL;
CREATE INDEX liked_by_mbid ON liked(user_id, recording_mbid) WHERE recording_id IS NULL AND recording_mbid IS NOT NULL;

-- Subsonic stars on albums and artists (not forwarded: neither service has album or artist loves).
-- Kept by id: a rescan that recreates an album drops its star (SCROBBLES.md, open questions).
CREATE TABLE album_star (
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    release_id  INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    starred_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, release_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE artist_star (
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    starred_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, artist_id)
) STRICT, WITHOUT ROWID;

-- Outbox jobs other than listens (`chorus_domain::outbox::Job`), on the same state machine as
-- `outbox` (`Delivery`; same states, CHECKs and lease). A separate table because a job must not
-- depend on a listen row: a delete job outlives the listen it deletes, and `outbox` is keyed by
-- (listen, sink) with a cascading foreign key.
--
-- `subject` names what the job is about ("recording:12", "text:<key>", "mbid:<uuid>",
-- "listen:40"). While a job is pending or held, a newer wish for the same subject replaces its
-- body and bumps `version` instead of queueing another one (love, unlove, love → one request).
-- A worker settles only the version it sent; a body changed meanwhile stays pending and goes next.
-- A `sent` job is final and never sent again.
CREATE TABLE sink_job (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    sink        TEXT    NOT NULL CHECK (sink IN ('listenbrainz','lastfm')),
    kind        TEXT    NOT NULL CHECK (kind IN ('feedback','delete_listen')),
    subject     TEXT    NOT NULL CHECK (length(subject) > 0),
    body        TEXT    NOT NULL CHECK (json_valid(body) AND json_extract(body, '$.kind') = kind),
    version     INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    state       TEXT    NOT NULL CHECK (state IN ('pending','sent','failed','held')),
    attempts    INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_at     INTEGER,
    last_error  TEXT    CHECK (last_error IS NULL OR last_error IN ('transient','permanent','auth','rate_limited')),
    reason      TEXT,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    -- Last.fm can't delete a scrobble: such a job can't exist.
    CHECK (NOT (sink = 'lastfm' AND kind = 'delete_listen')),
    CHECK ((state = 'pending') = (next_at IS NOT NULL)),
    CHECK ((state = 'failed') = (reason IS NOT NULL))
) STRICT;
CREATE INDEX sink_job_due ON sink_job(sink, next_at) WHERE state = 'pending';
CREATE INDEX sink_job_open ON sink_job(user_id, sink, subject) WHERE state IN ('pending','held');
