-- Audio CDs copied into the library by the server itself [G-483] (docs/design/DISCOVERY.md, "Audio CDs").

CREATE TABLE disc (
    id            INTEGER PRIMARY KEY,
    -- MusicBrainz's: worked out from where the songs begin, so the same pressing always has the same one.
    disc_id       TEXT    NOT NULL UNIQUE CHECK (length(disc_id) = 28),
    -- `waiting`: somebody wants it copied again, when it is next in a drive.
    state         TEXT    NOT NULL CHECK (state IN ('waiting','copying','done','failed')),
    title         TEXT    NOT NULL CHECK (length(trim(title)) > 0),
    artist        TEXT    NOT NULL CHECK (length(trim(artist)) > 0),
    -- The album it is; NULL: MusicBrainz didn't know it.
    release_mbid  TEXT    CHECK (length(release_mbid) = 36),
    -- Where a person can tell MusicBrainz what it is.
    link          TEXT,
    tracks        INTEGER NOT NULL CHECK (tracks > 0),
    trouble       TEXT,
    started_at    INTEGER NOT NULL,
    finished_at   INTEGER
) STRICT;

-- The file made of each of its songs.
CREATE TABLE disc_file (
    disc      INTEGER NOT NULL REFERENCES disc(id) ON DELETE CASCADE,
    track     INTEGER NOT NULL CHECK (track > 0),
    -- Where it was put, as a scan names it.
    dir_id    INTEGER NOT NULL REFERENCES library_dir(id) ON DELETE CASCADE,
    path      TEXT    NOT NULL CHECK (length(path) > 0),
    -- Other people's copies of the disc have the very same sound (AccurateRip).
    verified  INTEGER NOT NULL CHECK (verified IN (0, 1)),
    -- Places the drive couldn't read well.
    errors    INTEGER NOT NULL DEFAULT 0 CHECK (errors >= 0),
    -- A scan has seen it; `file_id` then follows it when it is moved.
    known     INTEGER NOT NULL DEFAULT 0 CHECK (known IN (0, 1)),
    file_id   INTEGER REFERENCES file(id) ON DELETE SET NULL,
    PRIMARY KEY (disc, track)
) STRICT, WITHOUT ROWID;
CREATE INDEX disc_file_by_file ON disc_file(file_id) WHERE file_id IS NOT NULL;
CREATE INDEX disc_file_by_dir ON disc_file(dir_id);

-- How many samples a kind of drive reads too early or too late, once it was found out.
CREATE TABLE disc_drive (
    model   TEXT    PRIMARY KEY CHECK (length(model) > 0),
    samples INTEGER NOT NULL
) STRICT;
