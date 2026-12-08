-- chorus schema, part 1: users, the library index, the change log.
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
--   rebuilt by a rescan; user data (later migrations: listens, likes, playlists) cannot.

-- ───────────────────────────── users ─────────────────────────────

CREATE TABLE user (
    id          INTEGER PRIMARY KEY,
    name        TEXT    NOT NULL UNIQUE CHECK (length(trim(name)) > 0),
    created_at  INTEGER NOT NULL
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
