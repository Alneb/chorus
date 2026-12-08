-- M2: scrobbles. Raw play events, counted listens, links from a listen's text to a recording,
-- and the outbox that forwards listens to ListenBrainz and Last.fm.
-- docs/design/SCROBBLES.md explains the model; chorus-domain `listen`, `link` and `outbox` hold
-- the rules. Conventions as in 0001 (STRICT, wire-name CHECKs, Unix milliseconds).
--
-- This is user data: none of it is rebuilt by a rescan. Listens never point at a recording
-- directly; they carry their text and a MessyKey, and `listen_link` maps keys to recordings. So
-- a rescan that drops a recording only unlinks its listens (the link row cascades away); the text
-- stays, and the resolver links it again when the recording comes back.

-- ───────────────────────────── plays and their raw events ─────────────────────────────

-- One playthrough of one track on one device (`chorus_domain::listen::PlayId`, a UUID the
-- client mints, so offline clients can send events later). The verdict columns cache the last
-- `judge` over its events; `listens_emitted` is how many listens it has produced, so judging the
-- same play again (more events, resent events) never makes extra listens.
CREATE TABLE play (
    id               TEXT    PRIMARY KEY CHECK (length(id) = 36),
    user_id          INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- No ON DELETE: devices are revoked, never deleted, and deleting one must not erase history.
    device_id        INTEGER NOT NULL REFERENCES device(id),
    -- The library track played. NULL once a rescan removed it (the events stay).
    track_id         INTEGER REFERENCES track(id) ON DELETE SET NULL,
    -- The track's length when the play started (the rule needs it; the file may change later).
    duration_ms      INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    started_at       INTEGER NOT NULL,
    heard_ms         INTEGER NOT NULL DEFAULT 0 CHECK (heard_ms >= 0),
    ended            TEXT    CHECK (ended IS NULL OR ended IN ('completed','skipped','stopped','error')),
    listens_emitted  INTEGER NOT NULL DEFAULT 0 CHECK (listens_emitted >= 0),
    updated_at       INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX play_by_user_time ON play(user_id, started_at);
CREATE INDEX play_by_track ON play(track_id);

-- Append-only. (play_id, seq) is the client's own numbering: a resent event is ignored.
-- `position_ms` is the event's position (`from` for a seek); `to_ms` exists only for seeks and
-- `reason` only for ends, which the CHECKs enforce like the domain enum's variants do.
CREATE TABLE play_event (
    play_id      TEXT    NOT NULL REFERENCES play(id) ON DELETE CASCADE,
    seq          INTEGER NOT NULL CHECK (seq >= 0),
    at           INTEGER NOT NULL,
    kind         TEXT    NOT NULL CHECK (kind IN ('started','paused','resumed','seeked','ended')),
    position_ms  INTEGER NOT NULL CHECK (position_ms >= 0),
    to_ms        INTEGER CHECK (to_ms IS NULL OR to_ms >= 0),
    reason       TEXT    CHECK (reason IS NULL OR reason IN ('completed','skipped','stopped','error')),
    CHECK ((kind = 'seeked') = (to_ms IS NOT NULL)),
    CHECK ((kind = 'ended') = (reason IS NOT NULL)),
    PRIMARY KEY (play_id, seq)
) STRICT, WITHOUT ROWID;

-- ───────────────────────────── listens ─────────────────────────────

-- A counted listen. Surrogate id: two different listens in the same second are never collapsed
-- (Koito's (track, time) key does that). Duplicates of one play are refused by the store inside
-- the write transaction (`same_listen`: same key or recording, within ±30 s, or within one track
-- length across different sources); a time window can't be a UNIQUE index, and the single
-- writer makes the check-then-insert atomic.
CREATE TABLE listen (
    id               INTEGER PRIMARY KEY,
    user_id          INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- When it started (ListenBrainz and Last.fm stamp the start).
    listened_at      INTEGER NOT NULL,
    -- blake3 of the normalised (artist, title, release): `chorus_domain::listen::MessyKey`.
    messy_key        TEXT    NOT NULL CHECK (length(messy_key) = 32),
    -- The text as submitted (trimmed), kept forever so a link can always be redone.
    artist           TEXT    NOT NULL CHECK (length(trim(artist)) > 0),
    title            TEXT    NOT NULL CHECK (length(trim(title)) > 0),
    release          TEXT,
    release_artist   TEXT,
    track_number     INTEGER CHECK (track_number IS NULL OR track_number >= 0),
    duration_ms      INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    recording_mbid   TEXT    CHECK (recording_mbid IS NULL OR length(recording_mbid) = 36),
    release_mbid     TEXT    CHECK (release_mbid IS NULL OR length(release_mbid) = 36),
    -- A JSON array of artist MBIDs, as submitted (never queried inside).
    artist_mbids     TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(artist_mbids) AND json_type(artist_mbids) = 'array'),
    isrc             TEXT    CHECK (isrc IS NULL OR length(isrc) = 12),
    -- The submitting software as it names itself, for display.
    client           TEXT,
    -- `ListenOrigin`: played/external name their device, imported names its source, never both.
    origin           TEXT    NOT NULL CHECK (origin IN ('played','external','imported')),
    device_id        INTEGER REFERENCES device(id),
    import_source    TEXT    CHECK (import_source IS NULL OR import_source IN ('listenbrainz','lastfm','maloja','spotify')),
    -- The play it was counted from (origin `played`).
    play_id          TEXT    REFERENCES play(id) ON DELETE SET NULL,
    created_at       INTEGER NOT NULL,
    CHECK ((origin = 'imported') = (import_source IS NOT NULL)),
    CHECK ((origin = 'imported') = (device_id IS NULL))
) STRICT;
CREATE INDEX listen_by_user_time ON listen(user_id, listened_at);
CREATE INDEX listen_by_user_key ON listen(user_id, messy_key);
CREATE INDEX listen_by_play ON listen(play_id) WHERE play_id IS NOT NULL;

-- MessyKey → recording, per user (a manual link is that user's choice). Every listen with the key
-- follows the link, so relinking one key relinks them all (Alistral's MSID idea).
CREATE TABLE listen_link (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    messy_key     TEXT    NOT NULL CHECK (length(messy_key) = 32),
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    method        TEXT    NOT NULL CHECK (method IN ('manual','library','mbid','isrc','library_text')),
    confidence    REAL    NOT NULL CHECK (confidence BETWEEN 0.0 AND 1.0),
    why           TEXT    NOT NULL CHECK (length(trim(why)) > 0),
    linked_at     INTEGER NOT NULL,
    PRIMARY KEY (user_id, messy_key)
) STRICT, WITHOUT ROWID;
CREATE INDEX listen_link_by_recording ON listen_link(recording_id);

-- ───────────────────────────── the outbox ─────────────────────────────

-- Which services a user forwards listens to. Credentials live with the sink clients
-- (chorus-providers); this only says "on" or "off". Listens are queued for enabled sinks when
-- they are stored; turning a sink on later does not replay history.
CREATE TABLE scrobble_sink (
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    sink        TEXT    NOT NULL CHECK (sink IN ('listenbrainz','lastfm')),
    enabled     INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, sink)
) STRICT, WITHOUT ROWID;

-- One delivery per (listen, sink): `chorus_domain::outbox::Delivery`. `next_at` exists only
-- while pending, `reason` only when failed. A worker claims due rows by pushing `next_at` out by
-- a lease, so a crash mid-send retries after the lease instead of never.
CREATE TABLE outbox (
    listen_id   INTEGER NOT NULL REFERENCES listen(id) ON DELETE CASCADE,
    sink        TEXT    NOT NULL CHECK (sink IN ('listenbrainz','lastfm')),
    state       TEXT    NOT NULL CHECK (state IN ('pending','sent','failed','held')),
    attempts    INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_at     INTEGER,
    last_error  TEXT    CHECK (last_error IS NULL OR last_error IN ('transient','permanent','auth','rate_limited')),
    reason      TEXT,
    updated_at  INTEGER NOT NULL,
    CHECK ((state = 'pending') = (next_at IS NOT NULL)),
    CHECK ((state = 'failed') = (reason IS NOT NULL)),
    PRIMARY KEY (listen_id, sink)
) STRICT, WITHOUT ROWID;
CREATE INDEX outbox_due ON outbox(sink, next_at) WHERE state = 'pending';

-- The services' acknowledgements. Written in the same transaction that marks a delivery sent,
-- and checked again when claiming: a listen with an acknowledgement is never submitted again.
CREATE TABLE sink_ack (
    listen_id   INTEGER NOT NULL REFERENCES listen(id) ON DELETE CASCADE,
    sink        TEXT    NOT NULL CHECK (sink IN ('listenbrainz','lastfm')),
    acked_at    INTEGER NOT NULL,
    -- What the service said about it, if anything (Last.fm's corrected text, say).
    note        TEXT,
    PRIMARY KEY (listen_id, sink)
) STRICT, WITHOUT ROWID;
