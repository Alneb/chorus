-- client-core's local mirror (docs/design/CLIENT-CORE.md §Mirror). One file per server and user.
-- Rows are copies of what the server answered; the server stays the truth. Signed URLs are never
-- stored (they expire). `snap` marks rows seen by the current snapshot generation, so a snapshot
-- after a reset can sweep away rows the server no longer has.

CREATE TABLE sync_state (
    id             INTEGER PRIMARY KEY CHECK (id = 1),
    server         TEXT    NOT NULL,
    user_name      TEXT    NOT NULL,
    -- The last change seq applied; NULL before the first snapshot finished.
    cursor         INTEGER,
    -- The cursor a snapshot in progress will continue from (NULL when none is in progress).
    snapshot_from  INTEGER,
    snap           INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE artist (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL,
    album_count  INTEGER NOT NULL,
    snap         INTEGER NOT NULL
) STRICT;

CREATE TABLE album (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL,
    artist       TEXT    NOT NULL,
    artist_id    INTEGER,
    year         INTEGER,
    track_count  INTEGER NOT NULL,
    duration_ms  INTEGER NOT NULL,
    -- 1 once this album's tracks were fetched (album pages carry them; album lists don't).
    tracks_known INTEGER NOT NULL DEFAULT 0 CHECK (tracks_known IN (0, 1)),
    snap         INTEGER NOT NULL
) STRICT;
CREATE INDEX album_by_artist ON album(artist_id);

CREATE TABLE track (
    id            INTEGER PRIMARY KEY,
    album_id      INTEGER NOT NULL REFERENCES album(id) ON DELETE CASCADE,
    recording_id  INTEGER NOT NULL,
    title         TEXT    NOT NULL,
    artist        TEXT    NOT NULL,
    artist_id     INTEGER,
    disc          INTEGER,
    number        INTEGER,
    year          INTEGER,
    duration_ms   INTEGER,
    codec         TEXT    NOT NULL,
    bitrate_kbps  INTEGER,
    -- The position in the album page (disc/number order as the server sorted it).
    ord           INTEGER NOT NULL
) STRICT;
CREATE INDEX track_by_album ON track(album_id, ord);
CREATE INDEX track_by_recording ON track(recording_id);

CREATE TABLE liked (
    recording_id  INTEGER PRIMARY KEY,
    feeling       TEXT    NOT NULL CHECK (feeling IN ('love', 'hate'))
) STRICT;

-- The server's queue document as last fetched (CONNECT.md's QueueDto, JSON).
CREATE TABLE queue (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    body  TEXT    NOT NULL
) STRICT;

-- Play events not yet accepted by the server (SCROBBLES.md: keyed by play and seq, so a resend
-- is harmless). `event` is the PlayEventKind as JSON.
CREATE TABLE play_outbox (
    play   TEXT    NOT NULL,
    seq    INTEGER NOT NULL,
    track  INTEGER NOT NULL,
    at     INTEGER NOT NULL,
    event  TEXT    NOT NULL,
    PRIMARY KEY (play, seq)
) STRICT;

-- Events of plays the server refused (400/409…), set aside so they never block the others, and
-- kept with the reason so nothing disappears silently.
CREATE TABLE play_outbox_refused (
    play         TEXT    NOT NULL,
    seq          INTEGER NOT NULL,
    track        INTEGER NOT NULL,
    at           INTEGER NOT NULL,
    event        TEXT    NOT NULL,
    reason       TEXT    NOT NULL,
    refused_at   INTEGER NOT NULL,
    PRIMARY KEY (play, seq)
) STRICT;
