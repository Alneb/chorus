-- chorus schema: users, the library index, the change log, devices and credentials, sessions,
-- the play queue, scrobbles, likes and link management.
--
-- One file on purpose, until the first deployment: migrations 0001–0010 of M1 were squashed here in
-- session 004 (old files in git history up to a04f3ec), and 0002–0006 of M2 were folded in during
-- session 005 (old files in git history up to the commit before "fold 0002–0006"), written as their
-- final state. The base schema refactor (docs/REFACTOR-base-schema.md) keeps editing this file until
-- the first deploy (after phase C, docs/ROADMAP.md); from then on migrations are permanent: add
-- 0002_… instead. Old dev databases must be deleted and rescanned.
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
    -- AUTOINCREMENT: a user id is never reused, because ids are written into text (`event.actor`
    -- = 'user:<id>', journal payloads, `sink_job.subject`); a new user must not inherit a deleted
    -- user's journal (design/SCHEMA-AUDIT.md §M1).
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Public id (UUIDv7): the API names users by it, never by name or row id (owner, session 007).
    uuid           TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    -- Unique case-insensitively (the named index `user_name` below, so it can become unique per
    -- (name, domain) if users from other servers ever get rows). No `@`: a local name must never
    -- look like a user on another server.
    name           TEXT    NOT NULL CHECK (length(trim(name)) > 0 AND instr(name, '@') = 0),
    created_at     INTEGER NOT NULL,
    is_admin       INTEGER NOT NULL DEFAULT 0 CHECK (is_admin IN (0, 1)),
    -- Granted the `curate` scope by an admin (owner, session 006: admins curate, and an admin can
    -- grant it to another user). Admins curate without it. design/API-CURATION.md §Who curates.
    curator        INTEGER NOT NULL DEFAULT 0 CHECK (curator IN (0, 1)),
    -- A local password (docs/design/AUTH.md §Password login), as an argon2id PHC string
    -- (`$argon2id$v=19$m=…,t=…,p=…$salt$hash`): the parameters travel with the hash, so they can
    -- be raised without a migration. NULL = no password (OIDC, proxy or device keys only).
    -- chorus-auth hashes and verifies; the store never sees a plaintext password.
    password_hash  TEXT    CHECK (password_hash IS NULL OR password_hash LIKE '$argon2id$%'),
    -- Part of every URL signed for this user's browser sessions. `chorusd user logout` bumps it,
    -- so those URLs die with the sessions (as a device's do with its generation).
    generation     INTEGER NOT NULL DEFAULT 1 CHECK (generation >= 1),
    -- When an admin disabled the account (owner, session 007: disabled now, deleted later). A
    -- disabled user can't sign in any way; disabling also ends their sessions and revokes their
    -- devices. Their data stays. NULL = enabled.
    disabled_at    INTEGER
) STRICT;
CREATE UNIQUE INDEX user_name ON user(name COLLATE NOCASE);

-- ───────────────────────────── library index ─────────────────────────────

CREATE TABLE artist (
    id          INTEGER PRIMARY KEY,
    -- Public id (UUIDv7, text): sync, exports, ids made offline. Never reused, never derived.
    uuid        TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    mbid        TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    -- How the artist sorts ("Beatles, The"); NULL = sort by the primary alias.
    sort_name   TEXT,
    kind        TEXT CHECK (kind IN ('person','group','orchestra','choir','character','other')),
    -- Tells two artists of one name apart ("Nirvana (US grunge)"); never merged on the name alone.
    disambiguation TEXT CHECK (disambiguation IS NULL OR length(trim(disambiguation)) > 0),
    -- 1 when a person hid every release that credits it (`WriteTx::settle_library`).
    hidden      INTEGER NOT NULL DEFAULT 0 CHECK (hidden IN (0, 1)),
    -- 1 while an owned release credits it: the library's artist list (as `recording.owned`).
    owned       INTEGER NOT NULL DEFAULT 0 CHECK (owned IN (0, 1)),
    -- Which source each shown value came from: {"date": "file_tag", …}, written with the value by
    -- the consensus (`claim.rs`); `user` when an override holds it. Clients mirror it (METADATA.md §11).
    sources     TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(sources)),
    created_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE artist_alias (
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    text        TEXT    NOT NULL CHECK (length(trim(text)) > 0),
    -- `NameKey::artist(text)` (chorus-domain key.rs): "King Gizzard & the Lizard Wizard" and
    -- "King Gizzard And The Lizard Wizard" share it. Artist lookup matches on this, never on text.
    key         TEXT    NOT NULL CHECK (length(key) > 0),
    -- `sort_key(text, Artist)`: the key without accents. From the romanised alias when one exists.
    sort_key    TEXT    NOT NULL,
    kind        TEXT    NOT NULL DEFAULT 'name' CHECK (kind IN ('name','legal','search_hint','credited_as','romanised')),
    source      TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','scrobble','inferred')),
    is_primary  INTEGER NOT NULL CHECK (is_primary IN (0, 1)),
    PRIMARY KEY (artist_id, text)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX artist_alias_one_primary ON artist_alias(artist_id) WHERE is_primary = 1;
-- Resolving a tag's artist name to an existing artist is the scanner's hottest lookup.
CREATE INDEX artist_alias_by_key ON artist_alias(key);
-- The artist list's order.
CREATE INDEX artist_alias_primary_by_sort ON artist_alias(sort_key, artist_id) WHERE is_primary = 1;

-- An artist credit as printed ("Simon & Garfunkel", "Burial feat. Kode9"): shared rows, as in
-- MusicBrainz. Releases and recordings (later release groups and tracks) point at one. `key` is
-- the canonical content (`library.rs::credit_key`), so the same credit is stored once. The
-- display string is derived from the parts, never stored.
CREATE TABLE artist_credit (
    id    INTEGER PRIMARY KEY,
    uuid  TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    key   TEXT    NOT NULL UNIQUE
) STRICT;

CREATE TABLE artist_credit_part (
    credit_id    INTEGER NOT NULL REFERENCES artist_credit(id) ON DELETE CASCADE,
    position     INTEGER NOT NULL CHECK (position >= 0),
    artist_id    INTEGER NOT NULL REFERENCES artist(id),
    -- The name as this credit prints it; the artist's main name may differ.
    credited_as  TEXT    NOT NULL,
    join_phrase  TEXT    NOT NULL DEFAULT '',
    PRIMARY KEY (credit_id, position)
) STRICT, WITHOUT ROWID;
CREATE INDEX artist_credit_part_by_artist ON artist_credit_part(artist_id);

-- The abstract album: every edition of it (REFACTOR-base-schema.md §5.5). Every release belongs
-- to one. Today a group is created per release (or shared through a release group MBID); A3
-- groups editions by title, album artist and shared recordings, decided per folder.
CREATE TABLE release_group (
    id                  INTEGER PRIMARY KEY,
    -- Public id (UUIDv7, text): sync, exports, ids made offline. Never reused, never derived.
    uuid                TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    mbid                TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    credit_id           INTEGER NOT NULL REFERENCES artist_credit(id),
    -- MusicBrainz vocabularies (chorus-domain `release.rs`); NULL when no source said.
    primary_type        TEXT CHECK (primary_type IN ('album','single','ep','broadcast','other')),
    -- JSON array of secondary type wire names, e.g. ["soundtrack","live"].
    secondary_types     TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(secondary_types) AND json_type(secondary_types) = 'array'),
    -- When the album first came out (`YYYY`, `YYYY-MM` or `YYYY-MM-DD`), as a source says. Shown for an
    -- edition without a date of its own, such as a streamed one whose edition nobody can tell.
    first_date          TEXT CHECK (first_date GLOB '[0-9][0-9][0-9][0-9]*'),
    -- The edition shown by default: owned lossless, then most present copies, then most tracks
    -- (maintained by `settle_library` unless pinned by the owner).
    default_release_id  INTEGER REFERENCES release(id) ON DELETE SET NULL,
    default_pinned      INTEGER NOT NULL DEFAULT 0 CHECK (default_pinned IN (0, 1)),
    -- As `artist.sources`.
    sources TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(sources)),
    created_at          INTEGER NOT NULL
) STRICT;
CREATE INDEX release_group_by_credit ON release_group(credit_id);
CREATE INDEX release_group_by_default ON release_group(default_release_id) WHERE default_release_id IS NOT NULL;

-- One edition of an album, as MusicBrainz models it.
CREATE TABLE release (
    id                INTEGER PRIMARY KEY,
    uuid              TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    release_group_id  INTEGER NOT NULL REFERENCES release_group(id),
    mbid              TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    credit_id         INTEGER NOT NULL REFERENCES artist_credit(id),
    -- A partial date: a month needs a year, a day needs a month.
    date_year         INTEGER CHECK (date_year IS NULL OR date_year BETWEEN 1000 AND 9999),
    date_month        INTEGER CHECK (date_month IS NULL OR (date_month BETWEEN 1 AND 12 AND date_year IS NOT NULL)),
    date_day          INTEGER CHECK (date_day IS NULL OR (date_day BETWEEN 1 AND 31 AND date_month IS NOT NULL)),
    -- MusicBrainz's full list (withdrawn, expunged and cancelled included).
    status            TEXT CHECK (status IN ('official','promotion','bootleg','pseudo','withdrawn','expunged','cancelled')),
    -- ISO 3166-1 alpha-2, or MusicBrainz's XW (worldwide) / XE (Europe).
    country           TEXT CHECK (country IS NULL OR (length(country) = 2 AND country = upper(country))),
    barcode           TEXT CHECK (barcode IS NULL OR length(trim(barcode)) > 0),
    packaging         TEXT CHECK (packaging IS NULL OR length(trim(packaging)) > 0),
    -- What tells this edition apart in the picker ("Deluxe", "2011 remaster").
    disambiguation    TEXT CHECK (disambiguation IS NULL OR length(trim(disambiguation)) > 0),
    -- Evidence, not identity: normalised (album artist credit, title) from the tags. Files with
    -- the same key are grouped into one release today; A3 makes it one input of the grouping.
    tag_key           TEXT,
    -- 1 when a person hid all its recordings (`WriteTx::settle_library`).
    hidden            INTEGER NOT NULL DEFAULT 0 CHECK (hidden IN (0, 1)),
    -- 1 while a file of one of its tracks is here: the library's album lists (as `recording.owned`).
    owned             INTEGER NOT NULL DEFAULT 0 CHECK (owned IN (0, 1)),
    -- As `artist.sources`.
    sources TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(sources)),
    created_at        INTEGER NOT NULL
) STRICT;
CREATE INDEX release_by_tag_key ON release(tag_key) WHERE tag_key IS NOT NULL;
CREATE INDEX release_by_group ON release(release_group_id);

CREATE TABLE release_alias (
    release_id  INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    text        TEXT    NOT NULL CHECK (length(trim(text)) > 0),
    source      TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','scrobble','inferred')),
    is_primary  INTEGER NOT NULL CHECK (is_primary IN (0, 1)),
    PRIMARY KEY (release_id, text)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX release_alias_one_primary ON release_alias(release_id) WHERE is_primary = 1;


-- Indexes for the browse lists, found by the perf harness at 100k tracks (docs/design/PERF.md).
-- Album pages select their 50 ids first, straight from an index, and only then compute the
-- per-album columns (credit, track count, duration).

-- "newest" order: created_at DESC, id DESC, read backwards.
CREATE INDEX release_by_created ON release(created_at, id) WHERE owned = 1 AND hidden = 0;
CREATE INDEX release_by_credit ON release(credit_id, id);

-- "name" order: the primary alias, case-insensitively (the same collation the query sorts by).
CREATE INDEX release_alias_primary_by_text ON release_alias(text COLLATE NOCASE, release_id) WHERE is_primary = 1;

-- "artist" order: the first credited artist as it reads, then the releases of that credit.
-- Every release has a credit with a first part (the store refuses files that credit no album artist).
CREATE INDEX artist_credit_part_first_by_name ON artist_credit_part(credited_as COLLATE NOCASE, credit_id) WHERE position = 0;

CREATE TABLE recording (
    id           INTEGER PRIMARY KEY,
    uuid         TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    mbid         TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    credit_id    INTEGER NOT NULL REFERENCES artist_credit(id),
    -- The first ISRC seen, a cache for lookups: a recording may have several, and `external_id`
    -- (namespace `isrc`) holds them all (REFACTOR-base-schema.md §13).
    isrc         TEXT CHECK (isrc IS NULL OR length(isrc) = 12),
    duration_ms  INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    -- Remasters are the same recording, so `remaster` is not a version (owner + MusicBrainz).
    -- `dj_mix`: a whole mix or concert as one recording, related to its parts by `dj_mix_of`.
    version      TEXT CHECK (version IN ('original','live','edit','remix','demo','re_recording','acoustic','instrumental','a_cappella','karaoke','dj_mix','other','cover','unknown')),
    -- Same idea as release.tag_key: normalised (artist credit, title, release key) for
    -- recordings known only from tags.
    tag_key      TEXT,
    -- A person hid it, and nothing else ever does (DISCOVERY.md §Reachable, owned, hidden): it
    -- reads as deleted to everyone who doesn't show hidden rows.
    hidden       INTEGER NOT NULL DEFAULT 0 CHECK (hidden IN (0, 1)),
    -- 1 while a file of it is here; kept by `WriteTx::settle_library`. The library's lists read
    -- it. A song only streamed, or whose file is gone, still has its page, history and playlists.
    owned        INTEGER NOT NULL DEFAULT 0 CHECK (owned IN (0, 1)),
    created_at   INTEGER NOT NULL
) STRICT;
CREATE INDEX recording_by_tag_key ON recording(tag_key) WHERE tag_key IS NOT NULL;
CREATE INDEX recording_by_isrc ON recording(isrc) WHERE isrc IS NOT NULL;
CREATE INDEX recording_by_credit ON recording(credit_id);

-- Tag keys of recordings merged into this one (A3): rescanning a merged-away file finds the
-- survivor instead of recreating the old recording. `recording.tag_key` stays the first key.
CREATE TABLE recording_key (
    key           TEXT    NOT NULL,
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    PRIMARY KEY (key, recording_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX recording_key_by_recording ON recording_key(recording_id);

CREATE TABLE recording_alias (
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    text          TEXT    NOT NULL CHECK (length(trim(text)) > 0),
    source        TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','scrobble','inferred')),
    is_primary    INTEGER NOT NULL CHECK (is_primary IN (0, 1)),
    PRIMARY KEY (recording_id, text)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX recording_alias_one_primary ON recording_alias(recording_id) WHERE is_primary = 1;


-- One disc (or side set, or file set) of a release. Tags without a disc number land on medium 1.
CREATE TABLE medium (
    id          INTEGER PRIMARY KEY,
    release_id  INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL CHECK (position >= 0),
    format      TEXT CHECK (format IN ('cd','vinyl','digital','bluray','dvd','cassette','other')),
    -- The disc's own title ("Live at Leeds", DISCSUBTITLE).
    title       TEXT CHECK (title IS NULL OR length(trim(title)) > 0),
    -- MusicBrainz disc id of a CD's table of contents (M13, CD playback).
    disc_id     TEXT CHECK (disc_id IS NULL OR length(disc_id) = 28),
    UNIQUE (release_id, position),
    -- Target of track's composite key, so a track's medium is always on the track's release.
    UNIQUE (id, release_id)
) STRICT;

-- A recording as printed on one medium of a release: its own title and credit ("Tubular Bells –
-- Part One" vs the recording's "Tubular Bells, Part One"), as in MusicBrainz. `release_id` is
-- kept next to `medium_id` for the many per-release queries; the composite foreign key makes the
-- two agree. Positions are nullable and not unique: messy legacy tags repeat or omit them, and
-- the index must still hold every file (fixed in triage, later).
CREATE TABLE track (
    id            INTEGER PRIMARY KEY,
    uuid          TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    release_id    INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    medium_id     INTEGER NOT NULL,
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    -- Order on the medium (the tag's track number).
    position      INTEGER CHECK (position IS NULL OR position >= 0),
    -- As printed: "3", "A1", "12b".
    number        TEXT CHECK (number IS NULL OR length(trim(number)) > 0),
    title         TEXT    NOT NULL CHECK (length(trim(title)) > 0),
    credit_id     INTEGER NOT NULL REFERENCES artist_credit(id),
    duration_ms   INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    UNIQUE (release_id, recording_id),
    FOREIGN KEY (medium_id, release_id) REFERENCES medium(id, release_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX track_by_recording ON track(recording_id);
CREATE INDEX track_by_medium ON track(medium_id, position);
CREATE INDEX track_by_credit ON track(credit_id);

-- ───────────────────────────── files and copies (REFACTOR-base-schema.md §3, §4) ─────────────

-- A library directory (REFACTOR-library-dirs.md): an absolute folder on the server, scanned on
-- its own. `kind` says what the location is; only `path` (a server path) exists, and web/WebDAV
-- locations may come later without reshaping the table (owner, session 008). Every directory is
-- visible to every user; per-user access will be one join table (`user_library_dir`).
CREATE TABLE library_dir (
    id          INTEGER PRIMARY KEY,
    uuid        TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    kind        TEXT    NOT NULL DEFAULT 'path' CHECK (kind IN ('path')),
    -- What the folder is for. Only `library` folders are music: browsed, reorganised, holding
    -- playlists. `stream_cache` holds cached streams (copy kind `cached`), `staging` holds
    -- arrivals (M5 downloads, uploads) until they are identified and placed.
    role        TEXT    NOT NULL DEFAULT 'library' CHECK (role IN ('library','stream_cache','staging')),
    -- An absolute server path while `kind` is `path`; other kinds will say what they hold.
    path        TEXT    NOT NULL UNIQUE CHECK (kind <> 'path' OR (substr(path, 1, 1) = '/' AND length(path) > 1)),
    label       TEXT    NOT NULL,
    enabled     INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at  INTEGER NOT NULL
) STRICT;

-- A top-level folder of the library (`ORIGINALS`, `Sync`, …), created by the scanner the first
-- time it sees one. Matching is case-insensitive: `Originals` and `ORIGINALS` are one root
-- (research/08: the case mismatch left 368 files without a tree). `default_provenance` is what a
-- copy found under it is assumed to be; `scan_rules` holds sub-path rules (`Sync/Spotify` →
-- download from Spotify), filled later.
CREATE TABLE library_root (
    id                  INTEGER PRIMARY KEY,
    dir_id              INTEGER NOT NULL REFERENCES library_dir(id) ON DELETE CASCADE,
    path                TEXT    NOT NULL COLLATE NOCASE CHECK (length(path) > 0 AND instr(path, '/') = 0),
    label               TEXT    NOT NULL,
    default_provenance  TEXT    NOT NULL CHECK (default_provenance IN ('rip','rip_verified','transcode','download','purchase','stream_cache','stream','upload','capture','unknown')),
    scan_rules          TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(scan_rules)),
    UNIQUE (dir_id, path)
) STRICT;

-- Every file chorus knows. `path` is a `LibPath` (relative to the library directory); `root_id`
-- is NULL for a file lying directly in it. size + mtime are the scanner's fast path: unchanged →
-- the tags are not re-read. `audio_hash`: SHA-256 of the first audio stream's encoded packets,
-- unchanged by a retag (see `audio_check`). `content_hash` is filled by a later step.
CREATE TABLE file (
    id             INTEGER PRIMARY KEY,
    -- The library directory it lies in; `path` is relative to that directory.
    dir_id         INTEGER NOT NULL REFERENCES library_dir(id),
    root_id        INTEGER REFERENCES library_root(id),
    path           TEXT    NOT NULL CHECK (length(path) > 0 AND substr(path, 1, 1) <> '/'),
    -- `cue`: a CUE sheet (segments); `log`: a rip log (EAC/XLD, evidence for `rip_verified`).
    kind           TEXT    NOT NULL CHECK (kind IN ('audio','video','playlist','lyrics','image','cue','log','other')),
    size           INTEGER NOT NULL CHECK (size >= 0),
    mtime_ms       INTEGER NOT NULL,
    content_hash   BLOB,
    audio_hash     BLOB,
    -- The scan generation that last saw this file; files not seen by a finished scan are gone.
    seen_scan      INTEGER NOT NULL,
    missing_since  INTEGER,
    scanned_at     INTEGER NOT NULL,
    UNIQUE (dir_id, path)
) STRICT;
CREATE INDEX file_by_seen ON file(seen_scan);
CREATE INDEX file_by_audio_hash ON file(audio_hash) WHERE audio_hash IS NOT NULL;

-- Every version of a file's raw tags ever seen (owner): a new row only when `tags_hash` changes,
-- whoever changed them. `tags` is the structured JSON of REFACTOR-base-schema.md §3.1.
CREATE TABLE file_tags (
    file_id    INTEGER NOT NULL REFERENCES file(id) ON DELETE CASCADE,
    seen_at    INTEGER NOT NULL,
    tags_hash  BLOB    NOT NULL,
    tags       TEXT    NOT NULL CHECK (json_valid(tags)),
    PRIMARY KEY (file_id, seen_at)
) STRICT, WITHOUT ROWID;

-- Pictures (covers, artist photos, embedded art), stored once by content hash.
CREATE TABLE image (
    hash    BLOB    PRIMARY KEY,
    mime    TEXT    NOT NULL,
    width   INTEGER CHECK (width IS NULL OR width > 0),
    height  INTEGER CHECK (height IS NULL OR height > 0),
    accent  TEXT    CHECK (accent IS NULL OR json_valid(accent)),
    -- A fetched picture's page, author and licence, shown with it.
    page    TEXT,
    credit  TEXT,
    licence TEXT
) STRICT, WITHOUT ROWID;

-- One playable source of a recording (`Asset`): a library file, a cached or remote stream, a CD
-- track, or a time range of a file (a CUE-sheet album, a DJ mix, a Blu-ray chapter). Listens,
-- likes and playlists point at the recording, never here: a copy can be replaced or lost.
-- `track_id` is the track the file's tags named (where it was found; album pages and cover art
-- use it), NULL for copies that came from no release.
CREATE TABLE copy (
    id                INTEGER PRIMARY KEY,
    uuid              TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    recording_id      INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    track_id          INTEGER REFERENCES track(id) ON DELETE SET NULL,
    media             TEXT    NOT NULL DEFAULT 'audio' CHECK (media IN ('audio','video')),
    kind              TEXT    NOT NULL CHECK (kind IN ('local','cached','remote','cd')),
    file_id           INTEGER REFERENCES file(id) ON DELETE CASCADE,
    -- Both NULL: the whole file or stream. Else a range within it; NULL end = to the end. A
    -- streamed file can be cut too (a YouTube "full album", a Mixcloud set with a tracklist).
    segment_start_ms  INTEGER CHECK (segment_start_ms IS NULL OR segment_start_ms >= 0),
    segment_end_ms    INTEGER,
    -- The audio stream within the file (a Blu-ray title's stereo LPCM and 5.1 DTS-HD tracks);
    -- NULL = the file's default audio stream.
    stream_index      INTEGER CHECK (stream_index IS NULL OR stream_index >= 0),
    -- Where a remote or CD copy plays from (`StreamProvider`), and its id there. A CD copy's
    -- ref is `<disc id>:<track>`.
    provider          TEXT    CHECK (provider IS NULL OR provider IN ('ytmusic','youtube','bandcamp','soundcloud','mixcloud','chorus','cd')),
    provider_ref      TEXT,
    -- `stream`: played from a provider, nothing stored; `upload`: sent by a client.
    provenance        TEXT    NOT NULL CHECK (provenance IN ('rip','rip_verified','transcode','download','purchase','stream_cache','stream','upload','capture','unknown')),
    -- The copy this one was transcoded from.
    provenance_of     INTEGER REFERENCES copy(id) ON DELETE SET NULL,
    -- Blu-ray codecs (pcm, truehd, dts_hd_ma, dts, ac3, eac3) are here for concert videos.
    codec             TEXT    NOT NULL CHECK (codec IN ('flac','alac','wav','aiff','wavpack','ape','tta','pcm','truehd','dts_hd_ma','dsd','wma_lossless','mp3','mp2','aac','opus','vorbis','mpc','wma','ac3','eac3','dts','other')),
    -- Derived, never set by hand (the same list as `Codec::class`).
    lossless          INTEGER GENERATED ALWAYS AS (codec IN ('flac','alac','wav','aiff','wavpack','ape','tta','pcm','truehd','dts_hd_ma','dsd','wma_lossless')) VIRTUAL,
    bitrate_kbps      INTEGER CHECK (bitrate_kbps IS NULL OR bitrate_kbps >= 0),
    sample_rate       INTEGER CHECK (sample_rate IS NULL OR sample_rate > 0),
    bit_depth         INTEGER CHECK (bit_depth IS NULL OR bit_depth > 0),
    channels          INTEGER CHECK (channels IS NULL OR channels > 0),
    -- The default pick's rank, higher is better (owner, session 007: lossless first, then bit
    -- depth, sample rate, bitrate; a missing tag counts 0, so a lossless file without a bitrate
    -- still beats any lossy one). Every "which copy plays" query orders by it: one definition.
    -- An owned file always beats a stream, whatever its quality (owner: streams fill gaps, 2^52).
    -- Fields: local × 2^52 + lossless × 2^50 + bit depth (< 2^7) × 2^40 + sample rate (< 2^20) × 2^20 + kbps.
    -- DSD (2.8 MHz and up) is clamped at 2^20 − 1 Hz, so it ranks like 1 MHz PCM: acceptable.
    pick_rank         INTEGER GENERATED ALWAYS AS (
                          (kind = 'local') * 4503599627370496 +
                          (codec IN ('flac','alac','wav','aiff','wavpack','ape','tta','pcm','truehd','dts_hd_ma','dsd','wma_lossless')) * 1125899906842624
                          + min(coalesce(bit_depth, 0), 127) * 1099511627776
                          + min(coalesce(sample_rate, 0), 1048575) * 1048576
                          + min(coalesce(bitrate_kbps, 0), 1048575)) VIRTUAL,
    -- Whether chorus can play this copy now: a whole local file or a provider's stream (cached
    -- copies, segments and discs join as they are built). Every "can it play" query reads this.
    playable          INTEGER GENERATED ALWAYS AS (
                          status = 'present' AND segment_start_ms IS NULL AND kind IN ('local','remote')) VIRTUAL,
    duration_ms       INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    -- ReplayGain/R128 track and album gain and peak, per copy (a FLAC and its Opus differ).
    loudness          TEXT    CHECK (loudness IS NULL OR json_valid(loudness)),
    -- Raw Chromaprint data (research/09 A3), filled by M4/M5.
    fingerprint       BLOB,
    -- Measured "true quality" (a fake FLAC's spectral cutoff), later.
    quality           TEXT    CHECK (quality IS NULL OR json_valid(quality)),
    -- A sidecar `.lrc` next to the file. Moves to `file` rows of kind `lyrics` with lyrics (A6+).
    has_lrc           INTEGER NOT NULL DEFAULT 0 CHECK (has_lrc IN (0, 1)),
    status            TEXT    NOT NULL DEFAULT 'present' CHECK (status IN ('present','missing','retired')),
    added_at          INTEGER NOT NULL,
    CHECK (segment_end_ms IS NULL OR (segment_start_ms IS NOT NULL AND segment_end_ms > segment_start_ms)),
    CHECK (kind NOT IN ('local','cached') OR file_id IS NOT NULL),
    CHECK (kind <> 'remote' OR (provider IS NOT NULL AND provider_ref IS NOT NULL)),
    -- A disc in a drive: named by its disc id and track, never by a file.
    CHECK (kind <> 'cd' OR (provider = 'cd' AND provider_ref IS NOT NULL)),
    CHECK (stream_index IS NULL OR file_id IS NOT NULL)
) STRICT;
CREATE INDEX copy_by_recording ON copy(recording_id);
CREATE INDEX copy_by_track ON copy(track_id) WHERE track_id IS NOT NULL;
CREATE INDEX copy_by_stream ON copy(recording_id) WHERE kind = 'remote';
-- One copy per (file, segment, audio stream); the whole file and the default stream count as -1.
CREATE UNIQUE INDEX copy_one_per_segment ON copy(file_id, ifnull(segment_start_ms, -1), ifnull(stream_index, -1)) WHERE file_id IS NOT NULL;
-- One copy per stream (and segment): playing the same video twice never makes two copies.
CREATE UNIQUE INDEX copy_one_per_stream ON copy(provider, provider_ref, ifnull(segment_start_ms, -1)) WHERE file_id IS NULL;
-- Deleting a copy sets `provenance_of` to NULL in the copies made from it.
CREATE INDEX copy_by_source ON copy(provenance_of) WHERE provenance_of IS NOT NULL;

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
    body      TEXT    NOT NULL CHECK (json_valid(body)),
    -- The public uuid of the library entity the change is about (NULL for per-user rows with
    -- none: listens, devices, the queue). Filled at commit, so a delete still names it.
    uid       TEXT CHECK (uid IS NULL OR length(uid) = 36)
) STRICT;
CREATE INDEX change_by_user ON change(user_id, seq);
-- Only the shared library changes: `library_generation` (the search index's freshness check, run
-- after every commit burst and every 5 s) reads one entry here instead of walking back over every
-- listen, like and queue change (research/16 finding 5; session 013).
CREATE INDEX change_library ON change(seq) WHERE entity IN ('artist', 'release', 'recording', 'assets');

-- Scanner runs: progress, counts, and the generation number used by `file.seen_scan`.
CREATE TABLE scan (
    id           INTEGER PRIMARY KEY,
    -- The directory this scan walks: it may only see, add or mark missing that directory's files.
    dir_id       INTEGER NOT NULL REFERENCES library_dir(id) ON DELETE CASCADE,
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
    -- Public id (UUIDv7): the API and the change log name devices by it (owner, session 007).
    uuid          TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    name          TEXT    NOT NULL CHECK (length(trim(name)) > 0),
    -- `jellyfin_app`: a client of the Jellyfin API subset (M14); `server`: a peer chorus server.
    kind          TEXT    NOT NULL CHECK (kind IN ('chorus_app','subsonic_app','scrobbler','capture','jellyfin_app','server')),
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

-- A device's own overrides of its user's settings (owner, session 009, audit answer 6): today only
-- `stream_quality` (a phone that always wants Opus). Keys are checked in Rust, like
-- `user_setting`'s; a missing row means the user's setting applies.
CREATE TABLE device_setting (
    device_id   INTEGER NOT NULL REFERENCES device(id) ON DELETE CASCADE,
    key         TEXT    NOT NULL CHECK (length(key) > 0),
    value       TEXT    NOT NULL CHECK (json_valid(value)),
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (device_id, key)
) STRICT, WITHOUT ROWID;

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

-- ═════════════════════ scrobbles (was 0002) ═════════════════════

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
    -- The copy actually heard (the one the stream served), and its recording. Both are kept apart
    -- because a copy can go (a rescan, a replaced file) while the recording stays: the play then
    -- still counts for the song. A merge moves `recording_id`; SET NULL only if a row is purged.
    copy_id          INTEGER REFERENCES copy(id) ON DELETE SET NULL,
    recording_id     INTEGER REFERENCES recording(id) ON DELETE SET NULL,
    -- The copy's length when the play started (the rule needs it; the file may change later).
    duration_ms      INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    started_at       INTEGER NOT NULL,
    heard_ms         INTEGER NOT NULL DEFAULT 0 CHECK (heard_ms >= 0),
    ended            TEXT    CHECK (ended IS NULL OR ended IN ('completed','skipped','stopped','error')),
    listens_emitted  INTEGER NOT NULL DEFAULT 0 CHECK (listens_emitted >= 0),
    updated_at       INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX play_by_user_time ON play(user_id, started_at);
CREATE INDEX play_by_copy ON play(copy_id);
CREATE INDEX play_by_recording ON play(recording_id);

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
    -- Public id (UUIDv7): the API names listens by it, and an export or a second server carries it
    -- (idempotent re-imports). The row id never leaves the server.
    uuid             TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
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
    -- A JSON array of artist MBIDs, as submitted. Discovery reads the first (artist_graph.rs).
    artist_mbids     TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(artist_mbids) AND json_type(artist_mbids) = 'array'),
    isrc             TEXT    CHECK (isrc IS NULL OR length(isrc) = 12),
    -- ListenBrainz's id for this listen's text (MSID), learnt from LB: a love sent for a listen
    -- without an MBID names it by MSID (SCROBBLES.md Q12).
    lb_msid          TEXT    CHECK (lb_msid IS NULL OR length(lb_msid) = 36),
    -- The submitting software as it names itself, for display.
    client           TEXT,
    -- `ListenOrigin`: played/external name their device, imported names its source, never both.
    origin           TEXT    NOT NULL CHECK (origin IN ('played','external','imported')),
    device_id        INTEGER REFERENCES device(id),
    import_source    TEXT    CHECK (import_source IS NULL OR import_source IN ('listenbrainz','lastfm','librefm','maloja','koito','navidrome','jellyfin','youtube_music','spotify','chorus','csv')),
    -- The play it was counted from (origin `played`).
    play_id          TEXT    REFERENCES play(id) ON DELETE SET NULL,
    created_at       INTEGER NOT NULL,
    CHECK ((origin = 'imported') = (import_source IS NOT NULL)),
    CHECK ((origin = 'imported') = (device_id IS NULL))
) STRICT;
CREATE INDEX listen_by_user_time ON listen(user_id, listened_at);
-- The time is in the index so the unlinked report reads it from the index alone (PERF.md §Scrobbles at 100k).
CREATE INDEX listen_by_user_key_time ON listen(user_id, messy_key, listened_at);
CREATE INDEX listen_by_play ON listen(play_id) WHERE play_id IS NOT NULL;
-- A deleted listen's uuid stays nameable, so its `delete` change can carry it (as for the library).
CREATE TRIGGER listen_retire AFTER DELETE ON listen BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('listen', OLD.id, OLD.uuid);
END;

-- A deleted listen's mark (SCROBBLES.md Q15, owner: "keep tombstones, key + time; resubmits
-- ignored"): a listen submitted again by a client or an import (the same user, the same text key
-- or artist + title, within `SAME_LISTEN_WINDOW_MS`) is ignored instead of stored again. The rule
-- is `chorus_domain::listen::buried`. Kept forever: a few dozen bytes per deleted listen.
CREATE TABLE listen_tombstone (
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    listened_at  INTEGER NOT NULL,
    -- `MessyKey` of (artist, title, release), and of (artist, title) alone (`title_key`).
    messy_key    TEXT    NOT NULL CHECK (length(messy_key) = 32),
    title_key    TEXT    NOT NULL CHECK (length(title_key) = 32),
    deleted_at   INTEGER NOT NULL,
    PRIMARY KEY (user_id, listened_at, messy_key)
) STRICT, WITHOUT ROWID;

-- MessyKey → recording, per user (a manual link is that user's choice). Every listen with the key
-- follows the link, so relinking one key relinks them all (Alistral's MSID idea).
CREATE TABLE listen_link (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    messy_key     TEXT    NOT NULL CHECK (length(messy_key) = 32),
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    -- `acoustid`: an audio fingerprint matched it; `provider`: a provider's own id did.
    method        TEXT    NOT NULL CHECK (method IN ('manual','library','mbid','isrc','acoustid','library_text','provider','musicbrainz')),
    confidence    REAL    NOT NULL CHECK (confidence BETWEEN 0.0 AND 1.0),
    why           TEXT    NOT NULL CHECK (length(trim(why)) > 0),
    linked_at     INTEGER NOT NULL,
    PRIMARY KEY (user_id, messy_key)
) STRICT, WITHOUT ROWID;
CREATE INDEX listen_link_by_recording ON listen_link(recording_id);

-- ───────────────────────────── the outbox ─────────────────────────────

-- Where a user forwards listens (docs/REFACTOR-scrobble-accounts.md): any number of accounts,
-- each a protocol at an address. `listenbrainz` covers listenbrainz.org, Koito, Maloja and a
-- self-hosted LB; `lastfm` covers last.fm and Libre.fm (owner, session 009). Named services are
-- UI presets that fill in `base_url`. One account per (user, protocol, server).
--
-- `enabled` is the user's switch: listens are queued and claimed only while it is on. The
-- credential is **sealed** (XChaCha20-Poly1305 under a key derived from server.key, chorus-auth
-- `Sealer`), its AAD bound to (user, protocol, base_url), so a copy of the database alone reveals
-- no token and a sealed value copied onto another row does not open.
-- A listen-history import (design/API-ADMIN.md §Resumable imports, owner 2026-12-11: imports
-- continue after a restart). The unit of resumption is the file: importing a file is idempotent
-- (listens already stored are counted, deleted ones stay deleted), so an interrupted file is
-- simply read again. The uploads wait in the spool (`<spool>/import-<uuid>/<ordinal>`) until the
-- job ends.
CREATE TABLE import_job (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid        TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- `chorus_domain::listen::ImportFormat`.
    format      TEXT    NOT NULL,
    state       TEXT    NOT NULL DEFAULT 'running' CHECK (state IN ('running','done','failed')),
    error       TEXT,
    started_at  INTEGER NOT NULL,
    finished_at INTEGER,
    CHECK ((state = 'running') = (finished_at IS NULL)),
    CHECK ((state = 'failed') = (error IS NOT NULL))
) STRICT;
-- One running import per user (the API refuses a second); and the user's list, newest first.
CREATE UNIQUE INDEX import_job_running ON import_job(user_id) WHERE state = 'running';
CREATE INDEX import_job_by_user ON import_job(user_id, id);

-- The files of an import, in upload order. `report` (an `ImportFileReport`, JSON) is set when the
-- file has been read: a file without one is still to do.
CREATE TABLE import_file (
    job_id   INTEGER NOT NULL REFERENCES import_job(id) ON DELETE CASCADE,
    ordinal  INTEGER NOT NULL CHECK (ordinal >= 0),
    -- The uploaded name: a label only, never a path.
    name     TEXT    NOT NULL,
    report   TEXT    CHECK (report IS NULL OR json_valid(report)),
    PRIMARY KEY (job_id, ordinal)
) STRICT, WITHOUT ROWID;

CREATE TABLE scrobble_account (
    -- AUTOINCREMENT: a reused id would hand a removed account's late answers to a new one.
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid             TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    user_id          INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    protocol         TEXT    NOT NULL CHECK (protocol IN ('listenbrainz','lastfm')),
    -- The API root, without a trailing slash (`https://api.listenbrainz.org`, `https://koito.example`).
    base_url         TEXT    NOT NULL CHECK ((base_url LIKE 'https://_%' OR base_url LIKE 'http://_%')
                                             AND substr(base_url, -1) <> '/'),
    enabled          INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    -- The account's name at the service (LB `user_name` from validate-token, Last.fm session
    -- name), for display and for reading LB's listens back.
    account_name     TEXT    NOT NULL CHECK (length(trim(account_name)) > 0),
    -- version byte ‖ 24-byte nonce ‖ ciphertext+tag.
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
    UNIQUE (user_id, protocol, base_url)
) STRICT;

-- One delivery per (listen, account): `chorus_domain::outbox::Delivery`. `next_at` exists only
-- while pending, `reason` only when failed. A worker claims due rows by pushing `next_at` out by
-- a lease, so a crash mid-send retries after the lease instead of never.
CREATE TABLE outbox (
    listen_id   INTEGER NOT NULL REFERENCES listen(id) ON DELETE CASCADE,
    -- Removing an account drops its queue; disabling it keeps the queue waiting.
    account_id  INTEGER NOT NULL REFERENCES scrobble_account(id) ON DELETE CASCADE,
    state       TEXT    NOT NULL CHECK (state IN ('pending','sent','failed','held')),
    attempts    INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_at     INTEGER,
    last_error  TEXT    CHECK (last_error IS NULL OR last_error IN ('transient','permanent','auth','rate_limited')),
    reason      TEXT,
    updated_at  INTEGER NOT NULL,
    CHECK ((state = 'pending') = (next_at IS NOT NULL)),
    CHECK ((state = 'failed') = (reason IS NOT NULL)),
    PRIMARY KEY (listen_id, account_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX outbox_due ON outbox(next_at, account_id) WHERE state = 'pending';
CREATE INDEX outbox_by_account ON outbox(account_id, state);

-- The services' acknowledgements. Written in the same transaction that marks a delivery sent,
-- and checked again when claiming: a listen with an acknowledgement is never submitted again.
CREATE TABLE sink_ack (
    listen_id   INTEGER NOT NULL REFERENCES listen(id) ON DELETE CASCADE,
    account_id  INTEGER NOT NULL REFERENCES scrobble_account(id) ON DELETE CASCADE,
    acked_at    INTEGER NOT NULL,
    -- What the service said about it, if anything (Last.fm's corrected text, say).
    note        TEXT,
    PRIMARY KEY (listen_id, account_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX sink_ack_by_account ON sink_ack(account_id);

-- ═════════════════════ likes (was 0004) ═════════════════════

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
-- Purging a recording sets `liked.recording_id` to NULL across every user.
CREATE INDEX liked_by_recording_any_user ON liked(recording_id) WHERE recording_id IS NOT NULL;
CREATE INDEX liked_by_key ON liked(user_id, messy_key) WHERE recording_id IS NULL AND messy_key IS NOT NULL;
CREATE INDEX liked_by_mbid ON liked(user_id, recording_mbid) WHERE recording_id IS NULL AND recording_mbid IS NOT NULL;

-- Stars on albums and artists (Subsonic `star?albumId` / `star?artistId`; REFACTOR-base-schema.md
-- §9). An album is a release group: starring any edition stars the group, so a star survives a
-- rescan that recreates an edition and a merge of two groups (the merge moves it). Not forwarded:
-- neither service has album or artist loves.
CREATE TABLE star (
    user_id           INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE CASCADE,
    artist_id         INTEGER REFERENCES artist(id) ON DELETE CASCADE,
    starred_at        INTEGER NOT NULL,
    CHECK ((release_group_id IS NOT NULL) + (artist_id IS NOT NULL) = 1)
) STRICT;
CREATE UNIQUE INDEX star_one_per_target ON star(user_id, ifnull(release_group_id, 0), ifnull(artist_id, 0));
CREATE INDEX star_by_group ON star(release_group_id) WHERE release_group_id IS NOT NULL;
CREATE INDEX star_by_artist ON star(artist_id) WHERE artist_id IS NOT NULL;

-- Saved albums whose songs are still looked for at the providers (`album_save.rs`).
CREATE TABLE album_save (
    user_id   INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- The album's address: `chorus:<uuid>`, `ytmusic:<id>`, `catalogue:<id>`, `musicbrainz:<id>`.
    at        TEXT    NOT NULL CHECK (length(at) > 0),
    -- `nothing`: everyone answered and no song was sure, so nothing was saved.
    state     TEXT    NOT NULL CHECK (state IN ('looking','nothing')),
    attempts  INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_at   INTEGER,
    PRIMARY KEY (user_id, at),
    CHECK ((state = 'looking') = (next_at IS NOT NULL))
) STRICT, WITHOUT ROWID;
CREATE INDEX album_save_due ON album_save(next_at) WHERE state = 'looking';

-- Streamed songs somebody wants as files (`download.rs`). One per song: the library is shared.
CREATE TABLE download (
    id            INTEGER PRIMARY KEY,
    recording_id  INTEGER NOT NULL UNIQUE REFERENCES recording(id) ON DELETE CASCADE,
    user_id       INTEGER REFERENCES user(id) ON DELETE SET NULL,
    -- `filed`: the file is in its folder, and a scan adds it to the library.
    state         TEXT    NOT NULL CHECK (state IN ('waiting','filed','done','failed')),
    -- Where it was filed (absolute), until the library has it.
    path          TEXT,
    attempts      INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_at       INTEGER,
    reason        TEXT,
    asked_at      INTEGER NOT NULL,
    CHECK ((state = 'waiting') = (next_at IS NOT NULL)),
    CHECK ((state = 'filed') = (path IS NOT NULL))
) STRICT;
CREATE INDEX download_due ON download(next_at) WHERE state = 'waiting';
CREATE INDEX download_by_user ON download(user_id) WHERE user_id IS NOT NULL;

-- Outbox jobs other than listens (`chorus_domain::outbox::Job`), on the same state machine as
-- `outbox` (`Delivery`; same states, CHECKs and lease). A separate table because a job must not
-- depend on a listen row: a delete job outlives the listen it deletes, and `outbox` is keyed by
-- (listen, account) with a cascading foreign key. One job per account: each retries on its own.
--
-- `subject` names what the job is about ("recording:12", "text:<key>", "mbid:<uuid>",
-- "listen:40"). While a job is pending or held, a newer wish for the same subject replaces its
-- body and bumps `version` instead of queueing another one (love, unlove, love → one request).
-- A worker settles only the version it sent; a body changed meanwhile stays pending and goes next.
-- A `sent` job is final and never sent again.
CREATE TABLE sink_job (
    id          INTEGER PRIMARY KEY,
    account_id  INTEGER NOT NULL REFERENCES scrobble_account(id) ON DELETE CASCADE,
    -- The account's protocol, copied so the CHECK below can see it (accounts never change protocol).
    protocol    TEXT    NOT NULL CHECK (protocol IN ('listenbrainz','lastfm')),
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
    CHECK (NOT (protocol = 'lastfm' AND kind = 'delete_listen')),
    CHECK ((state = 'pending') = (next_at IS NOT NULL)),
    CHECK ((state = 'failed') = (reason IS NOT NULL))
) STRICT;
CREATE INDEX sink_job_due ON sink_job(protocol, next_at) WHERE state = 'pending';
CREATE INDEX sink_job_open ON sink_job(account_id, subject) WHERE state IN ('pending','held');

-- ═════════════════════ link management (was 0005) ═════════════════════

-- M2: MusicBrainz in the resolver, and link management (docs/design/SCROBBLES.md §Matching and
-- §Link management). Conventions as in 0001 (STRICT, wire-name CHECKs, Unix milliseconds).

-- ───────────────────── a person's "leave this unlinked" ─────────────────────

-- A key a person unlinked on purpose (the link was wrong and there is no right one in the
-- library). The resolver skips it, so the wrong link doesn't come back on the next sweep; a manual
-- link removes the row. Separate from listen_link so a link always names a recording.
CREATE TABLE listen_link_block (
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    messy_key   TEXT    NOT NULL CHECK (length(messy_key) = 32),
    decided_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, messy_key)
) STRICT, WITHOUT ROWID;

-- ───────────────────── the MusicBrainz lookup cache ─────────────────────

-- What MusicBrainz said about a text (a MessyKey), so the same text is never looked up twice:
-- `matched` keeps the accepted recording (as JSON, `chorus_domain::matching::MbRecording`, so the
-- library can be matched against it again after a scan without asking MusicBrainz), `no_match`
-- keeps when to ask again (ListenBrainz's backoff: a day, doubling, at most 32 days; MusicBrainz
-- grows). Failures (network, 503) are never stored: tuna's lesson, a transient error is not an
-- answer. Not per user: MusicBrainz's answer about a text is the same for everyone.
CREATE TABLE mb_lookup (
    messy_key       TEXT    PRIMARY KEY CHECK (length(messy_key) = 32),
    outcome         TEXT    NOT NULL CHECK (outcome IN ('matched','no_match')),
    recording_mbid  TEXT    CHECK (recording_mbid IS NULL OR length(recording_mbid) = 36),
    hit             TEXT    CHECK (hit IS NULL OR json_valid(hit)),
    score           REAL    CHECK (score IS NULL OR score BETWEEN 0.0 AND 1.0),
    why             TEXT,
    -- How many lookups found nothing in a row (the backoff doubles with each).
    misses          INTEGER NOT NULL DEFAULT 0 CHECK (misses >= 0),
    looked_up_at    INTEGER NOT NULL,
    check_again_at  INTEGER,
    CHECK ((outcome = 'matched') = (recording_mbid IS NOT NULL AND hit IS NOT NULL AND score IS NOT NULL AND why IS NOT NULL)),
    CHECK ((outcome = 'no_match') = (check_again_at IS NOT NULL))
) STRICT, WITHOUT ROWID;
CREATE INDEX mb_lookup_due ON mb_lookup(check_again_at) WHERE outcome = 'no_match';

-- ═════════════════════ tables only (A2 slice 6; REFACTOR-base-schema.md §5–§11) ═════════════════════
-- Nothing reads or writes these yet. Each feature that fills one adds its chorus-domain enum and
-- extends the enum-value test, which keeps the CHECK lists below honest from then on. "Exactly one
-- target" columns use CHECK ((a IS NOT NULL) + (b IS NOT NULL) + … = 1).

-- ───────────── identity: relations between artists and recordings (§5.1, §5.4) ─────────────

-- Families (GY!BE ↔ A Silver Mt. Zion) are computed from shared members, never stored.
CREATE TABLE artist_relation (
    id           INTEGER PRIMARY KEY,
    from_artist  INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    to_artist    INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('member_of','subgroup_of','renamed_to','founder_of','supporting_musician_of',
                                                  'tribute_to','collaboration','is_person','spin_off')),
    -- Partial dates as MusicBrainz writes them: `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
    begin_date   TEXT    CHECK (begin_date IS NULL OR begin_date GLOB '[0-9][0-9][0-9][0-9]' OR begin_date GLOB '[0-9][0-9][0-9][0-9]-[01][0-9]' OR begin_date GLOB '[0-9][0-9][0-9][0-9]-[01][0-9]-[0-3][0-9]'),
    end_date     TEXT    CHECK (end_date IS NULL OR end_date GLOB '[0-9][0-9][0-9][0-9]' OR end_date GLOB '[0-9][0-9][0-9][0-9]-[01][0-9]' OR end_date GLOB '[0-9][0-9][0-9][0-9]-[01][0-9]-[0-3][0-9]'),
    -- e.g. {"instruments": ["guitar"], "original": true}
    attributes   TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(attributes)),
    source       TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider')),
    CHECK (from_artist <> to_artist)
) STRICT;
-- A relation is stated once (curation adds and removes them; duplicates would double the profile).
CREATE UNIQUE INDEX artist_relation_once ON artist_relation(from_artist, to_artist, kind);
CREATE INDEX artist_relation_from ON artist_relation(from_artist, kind);
CREATE INDEX artist_relation_to ON artist_relation(to_artist, kind);

CREATE TABLE recording_relation (
    from_recording  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    to_recording    INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    kind            TEXT    NOT NULL CHECK (kind IN ('edit_of','remix_of','instrumental_of','a_cappella_of','karaoke_of','samples','dj_mix_of','mashup_of')),
    source          TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','auto')),
    confidence      REAL    CHECK (confidence IS NULL OR confidence BETWEEN 0.0 AND 1.0),
    PRIMARY KEY (from_recording, to_recording, kind),
    CHECK (from_recording <> to_recording)
) STRICT, WITHOUT ROWID;
CREATE INDEX recording_relation_to ON recording_relation(to_recording);

-- ───────────── who did what, works, series, labels (§5.2, §5.3, §5.5) ─────────────

-- "Who did what" (composer, producer, conductor…); `artist_credit` stays the display credit.
CREATE TABLE credit_role (
    id            INTEGER PRIMARY KEY,
    artist_id     INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    role          TEXT    NOT NULL CHECK (role IN ('composer','lyricist','writer','librettist','arranger','orchestrator','producer',
                                                   'engineer','mixer','mastering','remixer','conductor','performer','orchestra','choir',
                                                   'featured','dj_mixer','compiler','other')),
    -- e.g. {"instrument": "piano"} or {"vocal": "lead"}
    attributes    TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(attributes)),
    credited_as   TEXT,
    source        TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider')),
    recording_id  INTEGER REFERENCES recording(id) ON DELETE CASCADE,
    track_id      INTEGER REFERENCES track(id) ON DELETE CASCADE,
    release_id    INTEGER REFERENCES release(id) ON DELETE CASCADE,
    work_id       INTEGER REFERENCES work(id) ON DELETE CASCADE,
    CHECK ((recording_id IS NOT NULL) + (track_id IS NOT NULL) + (release_id IS NOT NULL) + (work_id IS NOT NULL) = 1)
) STRICT;
CREATE INDEX credit_role_by_artist ON credit_role(artist_id, role);
CREATE INDEX credit_role_by_recording ON credit_role(recording_id) WHERE recording_id IS NOT NULL;
CREATE INDEX credit_role_by_work ON credit_role(work_id) WHERE work_id IS NOT NULL;
-- Without these, every track or release a scan deletes scans the whole table for the cascade.
CREATE INDEX credit_role_by_track ON credit_role(track_id) WHERE track_id IS NOT NULL;
CREATE INDEX credit_role_by_release ON credit_role(release_id) WHERE release_id IS NOT NULL;

-- A composition; a movement points at its parent work.
CREATE TABLE work (
    id              INTEGER PRIMARY KEY,
    uuid            TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    mbid            TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    -- MusicBrainz's work types, in snake case (classical included), plus `instrumental` and `movement`.
    kind            TEXT CHECK (kind IN ('song','instrumental','aria','ballet','cantata','concerto','etude','incidental_music',
                                         'madrigal','mass','motet','movement','musical','opera','operetta','oratorio','overture',
                                         'partita','quartet','sonata','song_cycle','soundtrack','suite','symphonic_poem','symphony',
                                         'zarzuela','other')),
    parent_work_id  INTEGER REFERENCES work(id) ON DELETE SET NULL,
    part_number     INTEGER CHECK (part_number IS NULL OR part_number >= 0),
    -- A BCP 47 tag ("en", "pt-BR").
    language        TEXT    CHECK (language IS NULL OR length(language) BETWEEN 2 AND 12),
    created_at      INTEGER NOT NULL
) STRICT;

CREATE TABLE work_alias (
    work_id     INTEGER NOT NULL REFERENCES work(id) ON DELETE CASCADE,
    text        TEXT    NOT NULL CHECK (length(trim(text)) > 0),
    key         TEXT    NOT NULL,
    sort_key    TEXT    NOT NULL,
    kind        TEXT    NOT NULL DEFAULT 'name' CHECK (kind IN ('name','legal','search_hint','credited_as','romanised')),
    locale      TEXT,
    source      TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','scrobble','inferred')),
    is_primary  INTEGER NOT NULL CHECK (is_primary IN (0, 1)),
    PRIMARY KEY (work_id, text)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX work_alias_one_primary ON work_alias(work_id) WHERE is_primary = 1;
CREATE INDEX work_alias_by_key ON work_alias(key);

-- Covers are linked through their work, never grouped with the original (owner).
CREATE TABLE recording_work (
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    work_id       INTEGER NOT NULL REFERENCES work(id) ON DELETE CASCADE,
    kind          TEXT    NOT NULL DEFAULT 'performance' CHECK (kind IN ('performance','partial','medley')),
    -- e.g. {"live": true, "cover": true, "instrumental": false}
    attributes    TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(attributes)),
    PRIMARY KEY (recording_id, work_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX recording_work_by_work ON recording_work(work_id);

-- The film, game or show an OST belongs to (OSTs are filed under the composer; owner); also a
-- concert tour, a festival, a radio show (a DJ mix's episode), a classical catalogue (BWV, K.) or
-- a release series ("Now That's What I Call Music").
CREATE TABLE series (
    id    INTEGER PRIMARY KEY,
    uuid  TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    mbid  TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    kind  TEXT    NOT NULL CHECK (kind IN ('film','tv','game','anime','musical','tour','festival','radio_show','catalogue',
                                          'release_series','other')),
    name  TEXT    NOT NULL CHECK (length(trim(name)) > 0)
) STRICT;

CREATE TABLE release_group_series (
    release_group_id  INTEGER NOT NULL REFERENCES release_group(id) ON DELETE CASCADE,
    series_id         INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE,
    position          TEXT,
    PRIMARY KEY (release_group_id, series_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE label (
    id    INTEGER PRIMARY KEY,
    uuid  TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    mbid  TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    name  TEXT    NOT NULL CHECK (length(trim(name)) > 0)
) STRICT;

CREATE TABLE release_label (
    release_id      INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    label_id        INTEGER REFERENCES label(id) ON DELETE CASCADE,
    catalog_number  TEXT,
    CHECK (label_id IS NOT NULL OR catalog_number IS NOT NULL)
) STRICT;
CREATE INDEX release_label_by_release ON release_label(release_id);

-- ───────────── external ids (§5.6) ─────────────

-- ISRC is many-to-many and one-way: the same ISRC means the same recording, a different one
-- proves nothing. The same id on two entities is a merge signal, not an insert error.
CREATE TABLE external_id (
    id                INTEGER PRIMARY KEY,
    namespace         TEXT    NOT NULL CHECK (namespace IN ('mb','isrc','iswc','isni','acoustid','lb_msid','discogs_master','discogs_release',
                                                            'discogs_artist','discogs_label','spotify','deezer','itunes','tidal','qobuz',
                                                            'amazon','beatport','youtube','youtube_video','ytmusic','bandcamp',
                                                            'soundcloud','mixcloud','wikidata','lastfm','genius','musixmatch',
                                                            'setlistfm','1001tracklists','imdb','tmdb','igdb','upc')),
    value             TEXT    NOT NULL CHECK (length(trim(value)) > 0),
    source            TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','file_tag','provider','auto')),
    artist_id         INTEGER REFERENCES artist(id) ON DELETE CASCADE,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE CASCADE,
    release_id        INTEGER REFERENCES release(id) ON DELETE CASCADE,
    recording_id      INTEGER REFERENCES recording(id) ON DELETE CASCADE,
    work_id           INTEGER REFERENCES work(id) ON DELETE CASCADE,
    label_id          INTEGER REFERENCES label(id) ON DELETE CASCADE,
    series_id         INTEGER REFERENCES series(id) ON DELETE CASCADE,
    CHECK ((artist_id IS NOT NULL) + (release_group_id IS NOT NULL) + (release_id IS NOT NULL) + (recording_id IS NOT NULL)
           + (work_id IS NOT NULL) + (label_id IS NOT NULL) + (series_id IS NOT NULL) = 1)
) STRICT;
CREATE UNIQUE INDEX external_id_unique ON external_id(namespace, value, ifnull(artist_id, 0), ifnull(release_group_id, 0),
    ifnull(release_id, 0), ifnull(recording_id, 0), ifnull(work_id, 0), ifnull(label_id, 0), ifnull(series_id, 0));
CREATE INDEX external_id_by_recording ON external_id(recording_id) WHERE recording_id IS NOT NULL;
CREATE INDEX external_id_by_release ON external_id(release_id) WHERE release_id IS NOT NULL;
CREATE INDEX external_id_by_artist ON external_id(artist_id) WHERE artist_id IS NOT NULL;
CREATE INDEX external_id_by_release_group ON external_id(release_group_id) WHERE release_group_id IS NOT NULL;
CREATE INDEX external_id_by_work ON external_id(work_id) WHERE work_id IS NOT NULL;

-- MusicBrainz's own merges: an old MBID now means this one.
CREATE TABLE mb_redirect (
    namespace  TEXT NOT NULL CHECK (namespace IN ('artist','release_group','release','recording','work','label','series')),
    old_mbid   TEXT NOT NULL CHECK (length(old_mbid) = 36),
    new_mbid   TEXT NOT NULL CHECK (length(new_mbid) = 36),
    PRIMARY KEY (namespace, old_mbid)
) STRICT, WITHOUT ROWID;

-- ───────────── pictures and video (§3, §4) ─────────────

CREATE TABLE release_image (
    release_id  INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    image_hash  BLOB    NOT NULL REFERENCES image(hash),
    -- The Cover Art Archive's types.
    kind        TEXT    NOT NULL CHECK (kind IN ('front','back','booklet','medium','tray','spine','obi','liner','sticker','poster',
                                                 'track','matrix','raw','other')),
    -- A song that is only a stream has its provider's cover.
    source      TEXT    NOT NULL CHECK (source IN ('embedded','folder','musicbrainz','provider','user','coverart_archive','fanart','wikidata',
                                                 'ytmusic','youtube','soundcloud','bandcamp_stream')),
    PRIMARY KEY (release_id, image_hash)
) STRICT, WITHOUT ROWID;

CREATE TABLE artist_image (
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    image_hash  BLOB    NOT NULL REFERENCES image(hash),
    source      TEXT    NOT NULL CHECK (source IN ('folder','musicbrainz','provider','user','coverart_archive','fanart','wikidata')),
    PRIMARY KEY (artist_id, image_hash)
) STRICT, WITHOUT ROWID;

-- The one edition that stands for its album in lists: an owned one, the default first, else the oldest.
CREATE VIEW album_front AS
    SELECT g.id AS release_group_id,
           (SELECT r.id FROM release r WHERE r.release_group_id = g.id AND r.hidden = 0
            ORDER BY r.owned DESC, r.id IS g.default_release_id DESC, r.id LIMIT 1) AS release_id
    FROM release_group g;

-- The year an edition is listed under: its own, else its album's first.
CREATE VIEW release_year AS
    SELECT r.id AS release_id,
           ifnull(r.date_year, (SELECT CAST(substr(g.first_date, 1, 4) AS INTEGER)
                                FROM release_group g WHERE g.id = r.release_group_id)) AS year
    FROM release r;

-- A concert video (Blu-ray) tied to its live release; each chapter becomes a `copy` with
-- media = 'video' and a segment (owner: full playback, lowest priority).
CREATE TABLE release_video (
    release_id  INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    file_id     INTEGER NOT NULL REFERENCES file(id) ON DELETE CASCADE,
    PRIMARY KEY (release_id, file_id)
) STRICT, WITHOUT ROWID;

-- ───────────── the journal, redirects and review (§6) ─────────────

-- Every change to identity, by anyone, with its evidence and how to undo it. The tagger's file
-- writes (M5) land here too: one undo mechanism for everything.
CREATE TABLE event (
    id          INTEGER PRIMARY KEY,
    uuid        TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    at          INTEGER NOT NULL,
    -- 'user:<id>', 'scan', 'auto' or 'provider:<name>'.
    actor       TEXT    NOT NULL CHECK (actor IN ('scan','auto') OR actor LIKE 'user:%' OR actor LIKE 'provider:%'),
    kind        TEXT    NOT NULL CHECK (kind IN ('merge','split','rename','relink','tag_write','set_override','relation_add',
                                                 'relation_remove','copy_retire','copy_add','credit_rule','mark','setting',
                                                 'library_dir','file_move','acquire','playlist','separate','link_source')),
    payload     TEXT    NOT NULL CHECK (json_valid(payload)),
    evidence    TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(evidence)),
    -- The learned scorer's hooks (decisions_owner.md, Organiser AI).
    features    TEXT    CHECK (features IS NULL OR json_valid(features)),
    scorer      TEXT,
    confidence  REAL    CHECK (confidence IS NULL OR confidence BETWEEN 0.0 AND 1.0),
    undo        TEXT    CHECK (undo IS NULL OR json_valid(undo)),
    undone_by   INTEGER REFERENCES event(id)
) STRICT;
CREATE INDEX event_by_at ON event(at);
-- The per-user journal (`GET /api/me/journal`).
CREATE INDEX event_by_actor ON event(actor, id);

-- Merged-away ids keep resolving: every lookup by id or uuid follows these.
CREATE TABLE redirect (
    entity    TEXT    NOT NULL CHECK (entity IN ('artist','release_group','release','recording','work','label','series','track',
                                               'genre','copy')),
    old_id    INTEGER NOT NULL,
    new_id    INTEGER NOT NULL,
    old_uuid  TEXT    NOT NULL CHECK (length(old_uuid) = 36),
    event_id  INTEGER NOT NULL REFERENCES event(id),
    PRIMARY KEY (entity, old_id),
    CHECK (old_id <> new_id)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX redirect_by_uuid ON redirect(old_uuid);

-- The uuids of deleted rows the change log can name (docs/REFACTOR-public-ids.md): a client
-- holds the uuid, so a `delete` must carry it after the row is gone. Kept by the triggers below.
-- A reused row id (SQLite may reuse the highest one) replaces the old entry.
CREATE TABLE retired_uid (
    entity  TEXT    NOT NULL,
    id      INTEGER NOT NULL,
    uuid    TEXT    NOT NULL CHECK (length(uuid) = 36),
    PRIMARY KEY (entity, id)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER artist_retire AFTER DELETE ON artist BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('artist', OLD.id, OLD.uuid);
END;
CREATE TRIGGER release_group_retire AFTER DELETE ON release_group BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('release_group', OLD.id, OLD.uuid);
END;
CREATE TRIGGER release_retire AFTER DELETE ON release BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('release', OLD.id, OLD.uuid);
END;
CREATE TRIGGER recording_retire AFTER DELETE ON recording BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('recording', OLD.id, OLD.uuid);
END;

-- The quiet inbox (owner): what chorus wasn't sure enough to decide alone.
CREATE TABLE review_item (
    id          INTEGER PRIMARY KEY,
    -- Public id (UUIDv7): the curation API names items by it (design/API-CURATION.md).
    uuid        TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    kind        TEXT    NOT NULL CHECK (kind IN ('merge_recordings','merge_releases','group_editions','merge_artists','split_credit',
                                                 'link_listen','match_mb','tag_write','tag_conflict','identify_file',
                                                 'acquire_match','move_file','retire_copy','relate_artists','map_genre',
                                                 'link_playlist_entry')),
    subjects    TEXT    NOT NULL CHECK (json_valid(subjects)),
    evidence    TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(evidence)),
    features    TEXT    CHECK (features IS NULL OR json_valid(features)),
    scorer      TEXT,
    confidence  REAL    CHECK (confidence IS NULL OR confidence BETWEEN 0.0 AND 1.0),
    state       TEXT    NOT NULL DEFAULT 'open' CHECK (state IN ('open','accepted','rejected','expired')),
    created_at  INTEGER NOT NULL,
    decided_at  INTEGER,
    event_id    INTEGER REFERENCES event(id),
    CHECK ((state = 'open') = (decided_at IS NULL))
) STRICT;
CREATE INDEX review_item_open ON review_item(kind, created_at) WHERE state = 'open';
-- identify's "is this pair already up for review?" check (`kind` + `subjects`) on every scan, which
-- otherwise scans every review item of its kind (research/16 finding 3; session 013).
CREATE INDEX review_item_by_subjects ON review_item(kind, subjects);

-- Training data for the learned scorer: every decision, every undone automatic merge (a negative)
-- and the hand-labelled holdout (never trained on).
CREATE TABLE match_label (
    id          INTEGER PRIMARY KEY,
    kind        TEXT    NOT NULL,
    subjects    TEXT    NOT NULL CHECK (json_valid(subjects)),
    features    TEXT    NOT NULL CHECK (json_valid(features)),
    label       INTEGER NOT NULL CHECK (label IN (0, 1)),
    source      TEXT    NOT NULL CHECK (source IN ('review','undo','holdout','user')),
    created_at  INTEGER NOT NULL
) STRICT;

-- The owner's corrections to scalar fields, applied on every read and recomputation.
CREATE TABLE user_override (
    entity    TEXT    NOT NULL CHECK (entity IN ('artist','release_group','release','recording','track','work','medium','copy',
                                               'label','series','genre')),
    id        INTEGER NOT NULL,
    field     TEXT    NOT NULL,
    value     TEXT    NOT NULL CHECK (json_valid(value)),
    event_id  INTEGER REFERENCES event(id),
    PRIMARY KEY (entity, id, field)
) STRICT, WITHOUT ROWID;

-- The owner's reading of a printed credit (MANUAL-EDITS.md, "credit rules"): wherever `text` is
-- printed as a run of a credit, it means `parts` ([{"name", "join"}], spelling `text` exactly).
-- One name made several ("Burial & Four Tet") or several made one ("Bob / Alice" the band).
-- Applied to the library when written and by the store on every scan.
CREATE TABLE credit_rule (
    text      TEXT    PRIMARY KEY CHECK (length(trim(text)) > 0),
    parts     TEXT    NOT NULL CHECK (json_valid(parts) AND json_array_length(parts) > 0),
    event_id  INTEGER REFERENCES event(id)
) STRICT, WITHOUT ROWID;

-- ───────────── per-user data (§9) ─────────────

-- The server's runtime settings (design/SETTINGS.md): admin-edited, journaled (`event_id`: the
-- change that wrote the value; NULL for the first-start seed from the command line).
-- `key` is a `chorus_domain::settings::ServerSettingKey`, checked by the program, not here: a new
-- setting needs no schema change (owner, session 009).
CREATE TABLE server_setting (
    key         TEXT    PRIMARY KEY CHECK (length(key) > 0),
    value       TEXT    NOT NULL CHECK (json_valid(value)),
    updated_at  INTEGER NOT NULL,
    event_id    INTEGER REFERENCES event(id)
) STRICT, WITHOUT ROWID;

-- The start flags that hold a server setting (`chorus_domain::settings::SettingLock`, checked by
-- the program): rewritten by every `chorusd serve` start, so a lock lasts until a start without
-- its flag (owner, session 012). A table of its own, not a column of `server_setting`: undoing a
-- setting's first write deletes that row, and the lock must not go with it.
CREATE TABLE server_setting_lock (
    lock        TEXT    PRIMARY KEY CHECK (length(lock) > 0),
    since       INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- A user's own settings (design/SETTINGS.md): one row per key, a missing row is the default.
-- `key` is a `chorus_domain::settings::SettingKey`, checked by the program (as server settings).
CREATE TABLE user_setting (
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    key         TEXT    NOT NULL CHECK (length(key) > 0),
    value       TEXT    NOT NULL CHECK (json_valid(value)),
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, key)
) STRICT, WITHOUT ROWID;

CREATE TABLE rating (
    user_id           INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    stars             INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5),
    recording_id      INTEGER REFERENCES recording(id) ON DELETE CASCADE,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE CASCADE,
    artist_id         INTEGER REFERENCES artist(id) ON DELETE CASCADE,
    rated_at          INTEGER NOT NULL,
    CHECK ((recording_id IS NOT NULL) + (release_group_id IS NOT NULL) + (artist_id IS NOT NULL) = 1)
) STRICT;
CREATE UNIQUE INDEX rating_one_per_target ON rating(user_id, ifnull(recording_id, 0), ifnull(release_group_id, 0), ifnull(artist_id, 0));
CREATE INDEX rating_by_recording ON rating(recording_id) WHERE recording_id IS NOT NULL;
CREATE INDEX rating_by_group ON rating(release_group_id) WHERE release_group_id IS NOT NULL;
CREATE INDEX rating_by_artist ON rating(artist_id) WHERE artist_id IS NOT NULL;

CREATE TABLE exclusion (
    user_id           INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    scope             TEXT    NOT NULL CHECK (scope IN ('shuffle_radio','recommendations','release_radar')),
    recording_id      INTEGER REFERENCES recording(id) ON DELETE CASCADE,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE CASCADE,
    artist_id         INTEGER REFERENCES artist(id) ON DELETE CASCADE,
    created_at        INTEGER NOT NULL,
    CHECK ((recording_id IS NOT NULL) + (release_group_id IS NOT NULL) + (artist_id IS NOT NULL) = 1)
) STRICT;
CREATE UNIQUE INDEX exclusion_one_per_target ON exclusion(user_id, scope, ifnull(recording_id, 0), ifnull(release_group_id, 0), ifnull(artist_id, 0));
CREATE INDEX exclusion_by_recording ON exclusion(recording_id) WHERE recording_id IS NOT NULL;
CREATE INDEX exclusion_by_group ON exclusion(release_group_id) WHERE release_group_id IS NOT NULL;
CREATE INDEX exclusion_by_artist ON exclusion(artist_id) WHERE artist_id IS NOT NULL;

-- A song pin: this exact copy plays for this user (design/COPY-RULES.md; beats every rule).
-- `release_id` NULL: on every edition; set: only when the song plays from that edition, where it
-- beats the every-edition pin. One pin per (user, recording, edition).
CREATE TABLE copy_preference (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    release_id    INTEGER REFERENCES release(id) ON DELETE CASCADE,
    copy_id       INTEGER NOT NULL REFERENCES copy(id) ON DELETE CASCADE
) STRICT;
CREATE UNIQUE INDEX copy_preference_one_per_edition ON copy_preference(user_id, recording_id, ifnull(release_id, 0));
CREATE INDEX copy_preference_by_copy ON copy_preference(copy_id);

-- A user's rule for which copy plays (design/COPY-RULES.md): at one level (an edition, an album,
-- an artist, or everything; narrower wins), on one network ('any' = whatever the client is on),
-- preferring a codec, lossless, the smallest, an origin (provenance), or a stream. Never a folder:
-- folders move when the library is reorganised, a copy's origin doesn't (owner, session 009).
CREATE TABLE copy_rule (
    id                INTEGER PRIMARY KEY,
    uuid              TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    user_id           INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    level             TEXT    NOT NULL CHECK (level IN ('edition','album','artist','all')),
    release_id        INTEGER REFERENCES release(id) ON DELETE CASCADE,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE CASCADE,
    artist_id         INTEGER REFERENCES artist(id) ON DELETE CASCADE,
    network           TEXT    NOT NULL CHECK (network IN ('any','wifi','mobile')),
    prefer            TEXT    NOT NULL CHECK (prefer IN ('codec','lossless','smallest','provenance','stream')),
    codec             TEXT    CHECK (codec IS NULL OR codec IN ('flac','alac','wav','aiff','wavpack','ape','tta','pcm','truehd','dts_hd_ma','dsd','wma_lossless','mp3','mp2','aac','opus','vorbis','mpc','wma','ac3','eac3','dts','other')),
    provenance        TEXT    CHECK (provenance IS NULL OR provenance IN ('rip','rip_verified','transcode','download','purchase','stream_cache','stream','upload','capture','unknown')),
    created_at        INTEGER NOT NULL,
    CHECK ((release_id IS NOT NULL) = (level = 'edition')
       AND (release_group_id IS NOT NULL) = (level = 'album')
       AND (artist_id IS NOT NULL) = (level = 'artist')),
    CHECK ((codec IS NOT NULL) = (prefer = 'codec')
       AND (provenance IS NOT NULL) = (prefer = 'provenance'))
) STRICT;
CREATE UNIQUE INDEX copy_rule_one_per_target ON copy_rule(user_id, level, ifnull(release_id, 0), ifnull(release_group_id, 0), ifnull(artist_id, 0), network);

-- ───────────── playlists (§10; filled in A5) ─────────────

CREATE TABLE playlist_folder (
    id         INTEGER PRIMARY KEY,
    uuid       TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    owner_id   INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    parent_id  INTEGER REFERENCES playlist_folder(id) ON DELETE CASCADE,
    name       TEXT    NOT NULL CHECK (length(trim(name)) > 0 AND instr(name, '/') = 0)
) STRICT;
-- Sibling names are unique, at the top level too: a plain UNIQUE (owner_id, parent_id, name)
-- would let two top-level folders share a name (NULLs are all distinct to SQLite).
CREATE UNIQUE INDEX playlist_folder_name ON playlist_folder(owner_id, ifnull(parent_id, 0), name);

CREATE TABLE playlist (
    id          INTEGER PRIMARY KEY,
    uuid        TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    owner_id    INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    folder_id   INTEGER REFERENCES playlist_folder(id) ON DELETE SET NULL,
    name        TEXT    NOT NULL CHECK (length(trim(name)) > 0),
    -- `generated`: made and refreshed by chorus (Release Radar, Captured, daily mixes); read-only,
    -- "save a copy" makes a static one (owner, session 009). `generator` says which.
    kind        TEXT    NOT NULL DEFAULT 'static' CHECK (kind IN ('static','smart','external','generated')),
    generator   TEXT    CHECK (generator IS NULL OR generator IN ('captured','release_radar','daily_mix','discover')),
    rules       TEXT    CHECK (rules IS NULL OR json_valid(rules)),
    -- Where an external playlist comes from (a ListenBrainz "created for" URI), refreshed.
    source_uri  TEXT,
    -- When it leaves the lists (a week's playlist of ListenBrainz), and whether it did. Its entries
    -- stay, and its page still opens.
    retire_at   INTEGER,
    retired     INTEGER NOT NULL DEFAULT 0 CHECK (retired IN (0,1)),
    -- Bumped by every change of name, folder or entries; a mirror file is current when it was
    -- written (or read) at this revision.
    revision    INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    CHECK ((kind = 'smart') = (rules IS NOT NULL)),
    CHECK ((kind = 'external') = (source_uri IS NOT NULL)),
    CHECK ((kind = 'generated') = (generator IS NOT NULL))
) STRICT;
CREATE TRIGGER playlist_retire AFTER DELETE ON playlist BEGIN
    INSERT OR REPLACE INTO retired_uid (entity, id, uuid) VALUES ('playlist', OLD.id, OLD.uuid);
END;
CREATE INDEX playlist_by_owner ON playlist(owner_id, folder_id);

-- The files mirroring a playlist (DB = truth, files = a two-way mirror, §10): normally
-- Playlists/<owner>/<folders>/<name>.m3u8 and .xspf; an imported one keeps its own file where it
-- was found (a ListenBrainz .jspf in Sync/). `hash` is blake3 of the bytes last written or read,
-- so a scan tells an outside edit (different hash) from our own write. `revision` is the
-- playlist's revision those bytes hold.
-- Where the file is: relative to the playlist folder (chorus' own files), to a named library
-- folder (an imported source in the music), or absolute. Never "relative to the first folder":
-- that changed meaning when folders were added or removed (SCHEMA-AUDIT.md §Places).
CREATE TABLE playlist_file (
    id           INTEGER PRIMARY KEY,
    place        TEXT    NOT NULL CHECK (place IN ('playlist_dir','library_dir','absolute')),
    dir_id       INTEGER REFERENCES library_dir(id) ON DELETE CASCADE,
    path         TEXT    NOT NULL CHECK (length(path) > 0),
    playlist_id  INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
    format       TEXT    NOT NULL CHECK (format IN ('m3u8','xspf','jspf')),
    hash         BLOB    NOT NULL CHECK (length(hash) = 32),
    revision     INTEGER NOT NULL CHECK (revision >= 0),
    synced_at    INTEGER NOT NULL,
    CHECK ((place = 'library_dir') = (dir_id IS NOT NULL)),
    CHECK ((place = 'absolute') = (substr(path, 1, 1) = '/'))
) STRICT;
CREATE UNIQUE INDEX playlist_file_at ON playlist_file(place, ifnull(dir_id, 0), path);
-- Two playlists whose names differ only in case would collide on a case-folding phone.
CREATE INDEX playlist_file_nocase ON playlist_file(place, path COLLATE NOCASE);
CREATE INDEX playlist_file_by_playlist ON playlist_file(playlist_id);
CREATE INDEX playlist_file_by_dir ON playlist_file(dir_id) WHERE dir_id IS NOT NULL;

-- An entry points at the song, never a file; one that can't be matched is kept and shown.
CREATE TABLE playlist_entry (
    id              INTEGER PRIMARY KEY,
    uuid            TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    playlist_id     INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
    -- A fractional index: a reorder writes one row.
    sort_key        TEXT    NOT NULL,
    recording_id    INTEGER REFERENCES recording(id) ON DELETE SET NULL,
    pinned_copy_id  INTEGER REFERENCES copy(id) ON DELETE SET NULL,
    -- What the entry said: title, credit, album, duration, MBID, ISRC, provider URL.
    hints           TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(hints)),
    resolution      TEXT    NOT NULL CHECK (resolution IN ('resolved','unresolved','ambiguous')),
    added_at        INTEGER NOT NULL,
    added_by        INTEGER REFERENCES user(id) ON DELETE SET NULL,
    CHECK ((resolution = 'resolved') = (recording_id IS NOT NULL))
) STRICT;
CREATE INDEX playlist_entry_order ON playlist_entry(playlist_id, sort_key);
CREATE INDEX playlist_entry_unresolved ON playlist_entry(playlist_id) WHERE resolution <> 'resolved';
CREATE INDEX playlist_entry_by_recording ON playlist_entry(recording_id) WHERE recording_id IS NOT NULL;
CREATE INDEX playlist_entry_by_pin ON playlist_entry(pinned_copy_id) WHERE pinned_copy_id IS NOT NULL;

-- An imported playlist its owner deleted (owner decision, session 006): its source (a file
-- path in the library, or an external playlist's source_uri) is remembered so a later import
-- doesn't bring it back. Deleting the row restores the import.
CREATE TABLE playlist_import_tombstone (
    owner_id    INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    source      TEXT    NOT NULL CHECK (length(source) > 0),
    name        TEXT    NOT NULL,
    deleted_at  INTEGER NOT NULL,
    PRIMARY KEY (owner_id, source)
) STRICT, WITHOUT ROWID;

CREATE TABLE playlist_member (
    playlist_id  INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    role         TEXT    NOT NULL CHECK (role IN ('editor','viewer')),
    -- When they joined: deleting the owner hands the playlist to the earliest editor.
    added_at     INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, user_id)
) STRICT, WITHOUT ROWID;
-- "Playlists shared with me".
CREATE INDEX playlist_member_by_user ON playlist_member(user_id);

-- Deleting a user hands each shared playlist they own to the member who joined first, editors
-- before viewers (owner, session 009, audit answer 3); the new owner stops being a member, the
-- playlist leaves the old owner's folders, and its revision moves (its files are renamed under
-- the new owner). Private playlists go with the user (owner_id CASCADE). In the schema, so no
-- way of deleting a user can skip it.
CREATE TRIGGER user_hands_over_playlists BEFORE DELETE ON user BEGIN
    UPDATE playlist SET
        owner_id = (SELECT m.user_id FROM playlist_member m
                    WHERE m.playlist_id = playlist.id AND m.user_id <> OLD.id
                    ORDER BY m.role = 'editor' DESC, m.added_at, m.user_id LIMIT 1),
        folder_id = NULL,
        revision = revision + 1,
        updated_at = CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE owner_id = OLD.id
      AND EXISTS (SELECT 1 FROM playlist_member m WHERE m.playlist_id = playlist.id AND m.user_id <> OLD.id);
    DELETE FROM playlist_member
    WHERE EXISTS (SELECT 1 FROM playlist p WHERE p.id = playlist_member.playlist_id AND p.owner_id = playlist_member.user_id);
END;

-- ───────────── genres and lyrics (§11) ─────────────

-- Raw tags from every source, kept apart; `genre` is the curated tree they map onto.
CREATE TABLE tag (
    id    INTEGER PRIMARY KEY,
    name  TEXT    NOT NULL CHECK (length(trim(name)) > 0),
    key   TEXT    NOT NULL UNIQUE
) STRICT;

CREATE TABLE entity_tag (
    -- AUTOINCREMENT: the rows are rebuilt from claims, and a merge's undo names them by id: a reused
    -- one would move another song's tag.
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    tag_id            INTEGER NOT NULL REFERENCES tag(id) ON DELETE CASCADE,
    weight            REAL    NOT NULL DEFAULT 1.0 CHECK (weight >= 0.0),
    -- Each service apart (not folded into `provider`): the curated genre mapping weighs them.
    source            TEXT    NOT NULL CHECK (source IN ('user','musicbrainz','listenbrainz','file_tag','lastfm','discogs','bandcamp',
                                                         'spotify','provider')),
    user_id           INTEGER REFERENCES user(id) ON DELETE CASCADE,
    recording_id      INTEGER REFERENCES recording(id) ON DELETE CASCADE,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE CASCADE,
    artist_id         INTEGER REFERENCES artist(id) ON DELETE CASCADE,
    CHECK ((recording_id IS NOT NULL) + (release_group_id IS NOT NULL) + (artist_id IS NOT NULL) = 1),
    CHECK ((source = 'user') = (user_id IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX entity_tag_unique ON entity_tag(tag_id, source, ifnull(user_id, 0), ifnull(recording_id, 0),
    ifnull(release_group_id, 0), ifnull(artist_id, 0));
CREATE INDEX entity_tag_by_recording ON entity_tag(recording_id) WHERE recording_id IS NOT NULL;
CREATE INDEX entity_tag_by_group ON entity_tag(release_group_id) WHERE release_group_id IS NOT NULL;
CREATE INDEX entity_tag_by_artist ON entity_tag(artist_id) WHERE artist_id IS NOT NULL;

CREATE TABLE genre (
    id         INTEGER PRIMARY KEY,
    uuid       TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    name       TEXT    NOT NULL UNIQUE CHECK (length(trim(name)) > 0),
    mbid       TEXT UNIQUE CHECK (mbid IS NULL OR length(mbid) = 36),
    parent_id  INTEGER REFERENCES genre(id) ON DELETE SET NULL,
    -- Hidden or renamed by the owner.
    hidden     INTEGER NOT NULL DEFAULT 0 CHECK (hidden IN (0, 1))
) STRICT;

CREATE TABLE tag_genre (
    tag_id    INTEGER NOT NULL REFERENCES tag(id) ON DELETE CASCADE,
    genre_id  INTEGER NOT NULL REFERENCES genre(id) ON DELETE CASCADE,
    PRIMARY KEY (tag_id, genre_id)
) STRICT, WITHOUT ROWID;

-- Several per song (owner): the original, translations, romanisations; plain, line- or
-- word-synced (PLAN §9: word-synced lyrics as TTML or enhanced LRC). `source` names the service,
-- because each can be turned off and the UI says which one gave the text.
CREATE TABLE lyrics (
    id            INTEGER PRIMARY KEY,
    -- Public id: a client picks a version, a user may prefer one.
    uuid          TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    -- A BCP 47 tag.
    language      TEXT    CHECK (language IS NULL OR length(language) BETWEEN 2 AND 12),
    kind          TEXT    NOT NULL CHECK (kind IN ('original','translation','romanised')),
    sync          TEXT    NOT NULL CHECK (sync IN ('none','line','word')),
    format        TEXT    NOT NULL CHECK (format IN ('plain','lrc','enhanced_lrc','ttml')),
    body          TEXT    NOT NULL CHECK (length(body) > 0),
    offset_ms     INTEGER NOT NULL DEFAULT 0,
    source        TEXT    NOT NULL CHECK (source IN ('file','embedded','lrclib','musixmatch','genius','netease','qq','user')),
    file_id       INTEGER REFERENCES file(id) ON DELETE CASCADE,
    fetched_at    INTEGER NOT NULL,
    CHECK (sync = 'none' OR format <> 'plain'),
    CHECK ((source IN ('file','embedded')) = (file_id IS NOT NULL))
) STRICT;
CREATE INDEX lyrics_by_recording ON lyrics(recording_id, kind);
-- Each file read clears its old versions first; the cascade from `file` uses it too.
CREATE INDEX lyrics_by_file ON lyrics(file_id) WHERE file_id IS NOT NULL;
-- A refetch replaces a version instead of adding one.
CREATE UNIQUE INDEX lyrics_one_per_version ON lyrics(recording_id, source, kind, ifnull(language, ''), ifnull(file_id, 0));

-- What a lyrics provider answered about a recording (LYRICS.md §8), so a song is not asked about
-- again for a while: one row per (recording, provider), replaced by each answer. `found` also
-- wrote `lyrics` rows. Failures (network, 429) are never stored: a transient error is not an
-- answer (the MusicBrainz cache's rule).
CREATE TABLE lyrics_lookup (
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    source        TEXT    NOT NULL CHECK (source IN ('lrclib','musixmatch','genius','netease','qq')),
    outcome       TEXT    NOT NULL CHECK (outcome IN ('found','instrumental','not_found')),
    looked_up_at  INTEGER NOT NULL,
    PRIMARY KEY (recording_id, source)
) STRICT, WITHOUT ROWID;

-- ═════════════════════ metadata: who says what (docs/design/METADATA.md §5, §10) ═════════════════════

-- A source's own record, kept as the source sent it (deflated JSON): claims are derived again when
-- the rules change without asking the source twice, and the sources view can open it.
CREATE TABLE source_record (
    id           INTEGER PRIMARY KEY,
    source       TEXT    NOT NULL CHECK (source IN ('user','file_tag','file_path','sidecar','audio','cd','musicbrainz','discogs',
                                                 'wikidata','catalogue','spotify','deezer','itunes','bandcamp','acoustid','songrec',
                                                 'listenbrainz','lastfm','scrobble','ytmusic','youtube','soundcloud',
                                                 'bandcamp_stream','mixcloud','soulseek','chorus_peer','lrclib','musixmatch','genius',
                                                 'netease','qq','coverart_archive','fanart','provider','inferred','auto')),
    kind         TEXT    NOT NULL CHECK (kind IN ('artist','release_group','release','recording','work','track','album','file_version','stream_row')),
    -- The source's stable id (an MBID, a Spotify id), never a snapshot's rowid.
    external_id  TEXT    NOT NULL CHECK (length(trim(external_id)) > 0),
    payload      BLOB    NOT NULL,
    fetched_at   INTEGER NOT NULL,
    UNIQUE (source, kind, external_id)
) STRICT;

-- An artist's neighbours as a kept artist record states them: an index of `source_record`, written and
-- dropped with it. Both ends are MusicBrainz ids (the record's own is its `external_id`), because most
-- neighbours aren't in the library. REFACTOR-discovery-unified.md §4.
CREATE TABLE artist_edge (
    record_id    INTEGER NOT NULL REFERENCES source_record(id) ON DELETE CASCADE,
    -- What the neighbour is to the record's artist.
    relation     TEXT    NOT NULL CHECK (relation IN ('member','member_of','similar','shared_songs')),
    to_mbid      TEXT    NOT NULL CHECK (length(to_mbid) = 36),
    name         TEXT    NOT NULL,
    -- 1 for a plain statement or the list's nearest, less for the others.
    share        REAL    NOT NULL CHECK (share > 0 AND share <= 1),
    PRIMARY KEY (record_id, relation, to_mbid)
) STRICT, WITHOUT ROWID;

-- Artists a user doesn't want suggested; by MusicBrainz id, as most aren't in the library (one that is
-- can also be excluded: `exclusion`).
CREATE TABLE dismissed_artist (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    mbid          TEXT    NOT NULL CHECK (length(mbid) = 36),
    dismissed_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, mbid)
) STRICT, WITHOUT ROWID;

-- What was suggested to a user on a day (`suggestion.rs`): prepared in the background, so the Discover
-- home waits for no source. Old days stay a while, so the next ones bring something else and the sources'
-- weights can be judged by what became of it.
CREATE TABLE suggestion (
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('album','song')),
    -- Days since 1970.
    day          INTEGER NOT NULL,
    place        INTEGER NOT NULL CHECK (place >= 0),
    -- An album's page address; a song's MusicBrainz recording.
    item         TEXT    NOT NULL CHECK (length(item) > 0),
    artist_mbid  TEXT    CHECK (length(artist_mbid) = 36),
    -- Everything a shelf shows of it (`chorus_services::suggestions`).
    shown        TEXT    NOT NULL CHECK (json_valid(shown)),
    -- Who proposed it, a JSON list.
    sources      TEXT    NOT NULL CHECK (json_valid(sources)),
    PRIMARY KEY (user_id, kind, day, place)
) STRICT, WITHOUT ROWID;

-- One field's value as one source states it about one of our entities. The shown value is the
-- consensus of the current claims by the field's policy (`chorus_metadata::consensus`), written into
-- the entity's column when the transaction commits; `user_override` beats it. An index, not a primary
-- fact: rebuilt from the files' tags and `source_record`. Fields and entity names are typed in
-- `chorus_metadata::model::FieldId`, checked by the program.
CREATE TABLE claim (
    id                INTEGER PRIMARY KEY,
    artist_id         INTEGER REFERENCES artist(id) ON DELETE CASCADE,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE CASCADE,
    release_id        INTEGER REFERENCES release(id) ON DELETE CASCADE,
    recording_id      INTEGER REFERENCES recording(id) ON DELETE CASCADE,
    track_id          INTEGER REFERENCES track(id) ON DELETE CASCADE,
    field             TEXT    NOT NULL CHECK (length(field) > 0),
    value             TEXT    NOT NULL CHECK (length(value) > 0),
    source            TEXT    NOT NULL CHECK (source IN ('user','file_tag','file_path','sidecar','audio','cd','musicbrainz','discogs',
                                                       'wikidata','catalogue','spotify','deezer','itunes','bandcamp','acoustid','songrec',
                                                       'listenbrainz','lastfm','scrobble','ytmusic','youtube','soundcloud',
                                                       'bandcamp_stream','mixcloud','soulseek','chorus_peer','lrclib','musixmatch','genius',
                                                       'netease','qq','coverart_archive','fanart','provider','inferred','auto')),
    -- Where it was read: a library file (its latest tags at `observed_at`), or a source's record.
    file_id           INTEGER REFERENCES file(id) ON DELETE CASCADE,
    record_id         INTEGER REFERENCES source_record(id) ON DELETE CASCADE,
    confidence        REAL    NOT NULL DEFAULT 1.0 CHECK (confidence BETWEEN 0.0 AND 1.0),
    observed_at       INTEGER NOT NULL,
    -- Set when the same file or record later said something else ("MusicBrainz said X until June").
    superseded_at     INTEGER,
    CHECK ((artist_id IS NOT NULL) + (release_group_id IS NOT NULL) + (release_id IS NOT NULL) + (recording_id IS NOT NULL)
           + (track_id IS NOT NULL) = 1),
    CHECK ((file_id IS NOT NULL) + (record_id IS NOT NULL) = 1)
) STRICT;
CREATE INDEX claim_by_artist ON claim(artist_id, field) WHERE artist_id IS NOT NULL;
CREATE INDEX claim_by_group ON claim(release_group_id, field) WHERE release_group_id IS NOT NULL;
CREATE INDEX claim_by_release ON claim(release_id, field) WHERE release_id IS NOT NULL;
CREATE INDEX claim_by_recording ON claim(recording_id, field) WHERE recording_id IS NOT NULL;
CREATE INDEX claim_by_track ON claim(track_id, field) WHERE track_id IS NOT NULL;
CREATE INDEX claim_by_file ON claim(file_id) WHERE file_id IS NOT NULL;
CREATE INDEX claim_by_record ON claim(record_id) WHERE record_id IS NOT NULL;

-- Which of a source's records is one of our entities (MusicBrainz releases, catalogue tracks…), how
-- sure, and by whom. `blocked`: a person said it is not (or undid the link): no rule links the pair
-- again. One source may hold several records of one recording (Spotify has a track per album).
CREATE TABLE source_link (
    id                INTEGER PRIMARY KEY,
    artist_id         INTEGER REFERENCES artist(id) ON DELETE CASCADE,
    release_group_id  INTEGER REFERENCES release_group(id) ON DELETE CASCADE,
    release_id        INTEGER REFERENCES release(id) ON DELETE CASCADE,
    recording_id      INTEGER REFERENCES recording(id) ON DELETE CASCADE,
    source            TEXT    NOT NULL CHECK (source IN ('user','file_tag','file_path','sidecar','audio','cd','musicbrainz','discogs',
                                                       'wikidata','catalogue','spotify','deezer','itunes','bandcamp','acoustid','songrec',
                                                       'listenbrainz','lastfm','scrobble','ytmusic','youtube','soundcloud',
                                                       'bandcamp_stream','mixcloud','soulseek','chorus_peer','lrclib','musixmatch','genius',
                                                       'netease','qq','coverart_archive','fanart','provider','inferred','auto')),
    kind              TEXT    NOT NULL CHECK (kind IN ('artist','release_group','release','recording','work','track','album','file_version','stream_row')),
    external_id       TEXT    NOT NULL CHECK (length(trim(external_id)) > 0),
    state             TEXT    NOT NULL CHECK (state IN ('linked','blocked')),
    method            TEXT    NOT NULL CHECK (method IN ('tag_id','isrc','barcode','alignment','text','record','user')),
    confidence        REAL    NOT NULL CHECK (confidence BETWEEN 0.0 AND 1.0),
    -- What was compared (`chorus_metadata::rules::Features`).
    features          TEXT    CHECK (features IS NULL OR json_valid(features)),
    -- The journaled decision; NULL for the catalogue's bulk links (a rebuild makes them again).
    event_id          INTEGER REFERENCES event(id),
    decided_at        INTEGER NOT NULL,
    CHECK ((artist_id IS NOT NULL) + (release_group_id IS NOT NULL) + (release_id IS NOT NULL) + (recording_id IS NOT NULL) = 1)
) STRICT;
CREATE UNIQUE INDEX source_link_once ON source_link(source, kind, external_id, ifnull(artist_id, 0),
    ifnull(release_group_id, 0), ifnull(release_id, 0), ifnull(recording_id, 0));
CREATE INDEX source_link_by_artist ON source_link(artist_id) WHERE artist_id IS NOT NULL;
CREATE INDEX source_link_by_group ON source_link(release_group_id) WHERE release_group_id IS NOT NULL;
CREATE INDEX source_link_by_release ON source_link(release_id) WHERE release_id IS NOT NULL;
CREATE INDEX source_link_by_recording ON source_link(recording_id) WHERE recording_id IS NOT NULL;

-- What a source answered to a question, so it isn't asked again until `check_again_at`. `query_key`
-- is a hash of the question, so a changed question (an album that gained tracks) is a new one.
-- Failures are never stored: a transient error is not an answer. `mb_lookup` and `lyrics_lookup`
-- move in here on C-day (METADATA.md §10).
CREATE TABLE lookup_cache (
    source          TEXT    NOT NULL CHECK (source IN ('user','file_tag','file_path','sidecar','audio','cd','musicbrainz','discogs',
                                                    'wikidata','catalogue','spotify','deezer','itunes','bandcamp','acoustid','songrec',
                                                    'listenbrainz','lastfm','scrobble','ytmusic','youtube','soundcloud',
                                                    'bandcamp_stream','mixcloud','soulseek','chorus_peer','lrclib','musixmatch','genius',
                                                    'netease','qq','coverart_archive','fanart','provider','inferred','auto')),
    query_key       TEXT    NOT NULL CHECK (length(query_key) > 0),
    outcome         TEXT    NOT NULL CHECK (outcome IN ('linked','review','not_found')),
    -- How many times in a row nothing was found (the wait doubles with each).
    misses          INTEGER NOT NULL DEFAULT 0 CHECK (misses >= 0),
    looked_up_at    INTEGER NOT NULL,
    check_again_at  INTEGER,
    PRIMARY KEY (source, query_key)
) STRICT, WITHOUT ROWID;

-- The extractor's update state (DISCOVERY.md §5, G-161; owner, 2026-12-11: "in the DB, no separate
-- update.json"). The `current`/`previous` links under `<data>/extract/` are what runs; these rows
-- mirror them and keep what the disk can't say: which sets failed (never retried until a newer
-- one exists), the canary's verdict, the hold and the named-stage history. `chorusd extract …`
-- writes them without a running server, and the server reads them on every update run.
CREATE TABLE extractor_env (
    name          TEXT    PRIMARY KEY CHECK (length(name) BETWEEN 1 AND 130),
    yt_dlp        TEXT,
    ytmusicapi    TEXT,
    yt_dlp_ejs    TEXT,
    state         TEXT    NOT NULL CHECK (state IN ('candidate','active','previous','failed','retired')),
    -- The last canary's one-line summary.
    canary        TEXT,
    installed_at  INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX extractor_env_one_active ON extractor_env(state) WHERE state = 'active';

-- An admin's pin: no automatic update while the row exists (one row at most).
CREATE TABLE extractor_hold (
    id        INTEGER PRIMARY KEY CHECK (id = 1),
    env       TEXT,
    held_by   TEXT    NOT NULL,
    reason    TEXT,
    held_at   INTEGER NOT NULL
) STRICT;

-- Every named stage an update logged (check, download, verify, install, canary, swap, watch,
-- rollback, prune, hold, release), oldest first; trimmed to the newest 200 on each write.
CREATE TABLE extractor_step (
    id      INTEGER PRIMARY KEY,
    at      INTEGER NOT NULL,
    stage   TEXT    NOT NULL CHECK (stage IN ('check','download','verify','install','canary','swap','watch','rollback','prune','hold','release')),
    env     TEXT,
    ok      INTEGER NOT NULL CHECK (ok IN (0, 1)),
    detail  TEXT    NOT NULL
) STRICT;

-- ═════════════════════ metadata branch (session 017): genres, images, files ═════════════════════

-- Songs of a genre (docs/design/GENRES.md).
CREATE INDEX tag_genre_by_genre ON tag_genre(genre_id);

-- Which genres a track has, and how strongly: what is said of its recording; only when nothing is,
-- what is said of its album; only when that is silent too, of its main artist. A person's own tags
-- (`user`) are theirs, not the library's. No aggregate here, so a genre or a track given by the
-- caller reaches the indexes of each arm: several sources give one genre several rows.
CREATE VIEW track_genre (track_id, genre_id, weight) AS
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN entity_tag e ON e.recording_id = t.recording_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
    UNION ALL
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN entity_tag e ON e.release_group_id = r.release_group_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
    UNION ALL
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
      JOIN entity_tag e ON e.artist_id = p.artist_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.release_group_id = r.release_group_id AND x.source <> 'user');

-- An album's picture, whatever the edition: it stands for editions without one of their own
-- (docs/design/COVER-ART.md §Fetched pictures).
CREATE TABLE release_group_image (
    release_group_id  INTEGER NOT NULL REFERENCES release_group(id) ON DELETE CASCADE,
    image_hash        BLOB    NOT NULL REFERENCES image(hash),
    source            TEXT    NOT NULL CHECK (source IN ('folder','provider','user','coverart_archive','fanart','wikidata')),
    PRIMARY KEY (release_group_id, image_hash)
) STRICT, WITHOUT ROWID;

-- The version of a file whose audio was last read (docs/design/FINGERPRINTS.md): its
-- `file.audio_hash` and `copy.fingerprint` are about this size and mtime. A file that couldn't be
-- read has a row too, so it isn't tried again until it changes.
CREATE TABLE audio_check (
    file_id        INTEGER PRIMARY KEY REFERENCES file(id) ON DELETE CASCADE,
    size           INTEGER NOT NULL,
    mtime_ms       INTEGER NOT NULL,
    -- Whether a fingerprinter was there too.
    fingerprinted  INTEGER NOT NULL CHECK (fingerprinted IN (0, 1)),
    checked_at     INTEGER NOT NULL
) STRICT;
