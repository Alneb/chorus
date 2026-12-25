-- Several libraries on one server [G-041]: songs, albums and artists are shared rows, a file belongs to the library of
-- the folder it lies in. What a person sees of them is worked out while reading (chorus-store `own_library`).

CREATE TABLE library (
    id          INTEGER PRIMARY KEY,
    uuid        TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    name        TEXT    NOT NULL CHECK (length(trim(name)) > 0),
    created_at  INTEGER NOT NULL
) STRICT;

-- The library there was before there were several: everybody's until they get one of their own.
INSERT INTO library (id, uuid, name, created_at)
VALUES (1,
        lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' || substr(hex(randomblob(2)), 2) || '-'
              || substr('89ab', 1 + (random() & 3), 1) || substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))),
        'Library', CAST(unixepoch('subsec') * 1000 AS INTEGER));

-- Which library's music a folder holds; a folder of cached streams is nobody's.
ALTER TABLE library_dir ADD COLUMN library_id INTEGER REFERENCES library(id);
UPDATE library_dir SET library_id = 1 WHERE role = 'library';
CREATE INDEX library_dir_by_library ON library_dir(library_id);

-- Whose library somebody uses. NULL: the first one, or none for a guest.
ALTER TABLE user ADD COLUMN library_id INTEGER REFERENCES library(id);
CREATE INDEX user_by_library ON user(library_id) WHERE library_id IS NOT NULL;

-- Where a library's downloads go, and how they are named. NULL: its first folder, and the server's pattern. The first
-- library's are the server's settings.
ALTER TABLE library ADD COLUMN download_dir TEXT;
ALTER TABLE library ADD COLUMN download_pattern TEXT;

-- The bytes its songs may take before nothing more comes in. NULL: as many as fit on the disk.
ALTER TABLE library ADD COLUMN space_limit INTEGER CHECK (space_limit > 0);

-- A song may be on its way into several libraries.
CREATE TABLE download_new (
    id            INTEGER PRIMARY KEY,
    library_id    INTEGER NOT NULL DEFAULT 1 REFERENCES library(id) ON DELETE CASCADE,
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    user_id       INTEGER REFERENCES user(id) ON DELETE SET NULL,
    -- `filed`: the file is in its folder, and a scan adds it to the library.
    state         TEXT    NOT NULL CHECK (state IN ('waiting','filed','done','failed')),
    -- Where it was filed (absolute); kept once the library has it, for the history.
    path          TEXT,
    -- What the file is made as (`DownloadFormat`); NULL: the server's setting when its turn comes.
    format        TEXT    CHECK (format IN ('original','opus','m4a','mp3')),
    attempts      INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_at       INTEGER,
    reason        TEXT,
    asked_at      INTEGER NOT NULL,
    -- When its last try ended (filed, or failed).
    finished_at   INTEGER,
    -- What its audio is from. NULL: not known, or a copy of another library's file.
    service       TEXT
        CHECK (service IS NULL OR service IN ('spotify','ytmusic','youtube','soundcloud','bandcamp','deezer','tidal','qobuz','itunes')),
    -- Where the file is, as a scan names it.
    dir_id        INTEGER REFERENCES library_dir(id) ON DELETE SET NULL,
    file_path     TEXT,
    UNIQUE (library_id, recording_id),
    CHECK ((state = 'waiting') = (next_at IS NOT NULL)),
    CHECK (state <> 'filed' OR path IS NOT NULL)
) STRICT;
INSERT INTO download_new (id, recording_id, user_id, state, path, format, attempts, next_at, reason, asked_at, finished_at,
                          service, dir_id, file_path)
SELECT id, recording_id, user_id, state, path, format, attempts, next_at, reason, asked_at, finished_at, service, dir_id, file_path
FROM download;
DROP TABLE download;
PRAGMA legacy_alter_table = ON;
ALTER TABLE download_new RENAME TO download;
PRAGMA legacy_alter_table = OFF;
CREATE INDEX download_due ON download(next_at) WHERE state = 'waiting';
CREATE INDEX download_by_song ON download(recording_id);
CREATE INDEX download_by_user ON download(user_id) WHERE user_id IS NOT NULL;
CREATE INDEX download_file ON download(dir_id, file_path) WHERE file_path IS NOT NULL;
CREATE INDEX download_ended ON download(finished_at) WHERE finished_at IS NOT NULL;

-- The albums a guest saved, as the provider they found them at names them (docs/design/GUESTS.md) [G-041].
CREATE TABLE guest_album (
    user_id   INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- Where its page is: `ytmusic:<id>`, `catalogue:<id>`…
    at        TEXT    NOT NULL,
    title     TEXT    NOT NULL,
    -- Their names (JSON).
    artists   TEXT    NOT NULL,
    year      INTEGER,
    -- What its picture is asked for with (JSON of `Picture`).
    picture   TEXT,
    saved_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, at)
) STRICT, WITHOUT ROWID;
