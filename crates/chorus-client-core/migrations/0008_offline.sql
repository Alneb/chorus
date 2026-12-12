-- The offline manager (G-012; CLIENT-CORE.md §Offline manager): what the person keeps on this
-- device, and the audio files already here. Not mirrored data: a re-copy of the catalogue never
-- touches these tables.

-- What to keep: `kind` is `offline::PinKind`, `id` the entity's uuid ('' for loved songs).
CREATE TABLE offline_pin (
    kind      TEXT    NOT NULL,
    id        TEXT    NOT NULL,
    pinned_at INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
) STRICT, WITHOUT ROWID;

-- One downloaded track: `<files dir>/<track>.audio`. `pinned` = a pin wants it (never evicted);
-- else it belongs to the smart cache, whose least recently used files go first.
CREATE TABLE offline_file (
    track       TEXT    PRIMARY KEY,
    bytes       INTEGER NOT NULL,
    quality     TEXT    NOT NULL,
    pinned      INTEGER NOT NULL,
    duration_ms INTEGER,
    -- The stream's parts that aren't music, as JSON (`SkipDto`s), so skipping works offline.
    skips       TEXT    NOT NULL DEFAULT '[]',
    -- Its loudness and place on its album, as JSON (`audio::sound::TrackSound`).
    sound       TEXT    NOT NULL,
    used_at     INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- One row: how this device keeps music.
CREATE TABLE offline_setting (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    quality     TEXT    NOT NULL,
    smart       INTEGER NOT NULL,
    smart_bytes INTEGER NOT NULL
) STRICT;
