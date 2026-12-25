-- Who took part in an album and its songs, as Discogs' public file says [G-487]. Not `credit_role`: most of these
-- people are nobody else here, and as artists they would fill the search and every device's copy of the library.

-- The edition at Discogs that speaks for an album.
CREATE TABLE album_people (
    release_id  INTEGER PRIMARY KEY REFERENCES release(id) ON DELETE CASCADE,
    discogs_id  INTEGER NOT NULL,
    -- The day of the file it was read from ("20261201").
    file        TEXT    NOT NULL
) STRICT;

CREATE TABLE album_person (
    id            INTEGER PRIMARY KEY,
    release_id    INTEGER NOT NULL REFERENCES album_people(release_id) ON DELETE CASCADE ON UPDATE CASCADE,
    -- The song they did it on; NULL: said of the whole album.
    recording_id  INTEGER REFERENCES recording(id) ON DELETE CASCADE,
    -- Discogs' number of them; 0: none.
    discogs_id    INTEGER NOT NULL,
    name          TEXT    NOT NULL CHECK (length(trim(name)) > 0),
    credited_as   TEXT,
    role          TEXT    NOT NULL CHECK (role IN ('composer','lyricist','writer','librettist','arranger','orchestrator','producer',
                                                   'engineer','mixer','mastering','remixer','conductor','performer','orchestra','choir',
                                                   'featured','dj_mixer','compiler','other')),
    what          TEXT
) STRICT;
CREATE INDEX album_person_by_release ON album_person(release_id);
CREATE INDEX album_person_by_recording ON album_person(recording_id) WHERE recording_id IS NOT NULL;
