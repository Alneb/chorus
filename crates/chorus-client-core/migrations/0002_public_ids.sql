-- Public ids (docs/REFACTOR-public-ids.md): the server names library entities by uuid, so the
-- mirror keys its rows by uuid text. The mirrored rows are a cache: they are dropped and the
-- next sync takes a fresh snapshot (cursor reset). Unsent play events name tracks by the old
-- row ids, which the server no longer accepts: they move to the refused table with the reason,
-- so nothing disappears silently.

DROP TABLE track;
DROP TABLE album;
DROP TABLE artist;
DROP TABLE liked;
DELETE FROM queue;
UPDATE sync_state SET cursor = NULL, snapshot_from = NULL;

CREATE TABLE artist (
    id           TEXT    PRIMARY KEY CHECK (length(id) = 36),
    name         TEXT    NOT NULL,
    album_count  INTEGER NOT NULL,
    snap         INTEGER NOT NULL
) STRICT;

CREATE TABLE album (
    id           TEXT    PRIMARY KEY CHECK (length(id) = 36),
    name         TEXT    NOT NULL,
    artist       TEXT    NOT NULL,
    artist_id    TEXT,
    year         INTEGER,
    track_count  INTEGER NOT NULL,
    duration_ms  INTEGER NOT NULL,
    snap         INTEGER NOT NULL
) STRICT;
CREATE INDEX album_by_artist ON album(artist_id);

CREATE TABLE track (
    id            TEXT    PRIMARY KEY CHECK (length(id) = 36),
    album_id      TEXT    NOT NULL REFERENCES album(id) ON DELETE CASCADE,
    recording_id  TEXT    NOT NULL,
    title         TEXT    NOT NULL,
    artist        TEXT    NOT NULL,
    artist_id     TEXT,
    disc          INTEGER,
    number        INTEGER,
    year          INTEGER,
    duration_ms   INTEGER,
    codec         TEXT    NOT NULL,
    bitrate_kbps  INTEGER,
    snap          INTEGER NOT NULL
) STRICT;
CREATE INDEX track_by_album ON track(album_id);
CREATE INDEX track_by_recording ON track(recording_id);

CREATE TABLE liked (
    recording_id  TEXT    PRIMARY KEY CHECK (length(recording_id) = 36),
    feeling       TEXT    NOT NULL CHECK (feeling IN ('love', 'hate'))
) STRICT;

CREATE TABLE play_outbox_refused_new (
    play         TEXT    NOT NULL,
    seq          INTEGER NOT NULL,
    track        TEXT    NOT NULL,
    at           INTEGER NOT NULL,
    event        TEXT    NOT NULL,
    reason       TEXT    NOT NULL,
    refused_at   INTEGER NOT NULL,
    PRIMARY KEY (play, seq)
) STRICT;
INSERT INTO play_outbox_refused_new SELECT play, seq, CAST(track AS TEXT), at, event, reason, refused_at
    FROM play_outbox_refused;
INSERT OR IGNORE INTO play_outbox_refused_new
    SELECT play, seq, CAST(track AS TEXT), at, event,
           'recorded before the server named tracks by uuid; it can no longer be sent',
           CAST(unixepoch('subsec') * 1000 AS INTEGER)
    FROM play_outbox;
DROP TABLE play_outbox_refused;
ALTER TABLE play_outbox_refused_new RENAME TO play_outbox_refused;

DROP TABLE play_outbox;
CREATE TABLE play_outbox (
    play   TEXT    NOT NULL,
    seq    INTEGER NOT NULL,
    track  TEXT    NOT NULL CHECK (length(track) = 36),
    at     INTEGER NOT NULL,
    event  TEXT    NOT NULL,
    PRIMARY KEY (play, seq)
) STRICT;
