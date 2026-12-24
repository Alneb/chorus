-- The artists suggested on a day are kept too, so others follow the next day [G-184]. SQLite can't widen a CHECK, so the
-- table is made again.
CREATE TABLE suggestion_new (
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('album','song','release','coming','artist')),
    -- Days since 1970.
    day          INTEGER NOT NULL,
    place        INTEGER NOT NULL CHECK (place >= 0),
    -- An album's or a new release's page address; a song's MusicBrainz recording; an artist's MusicBrainz id.
    item         TEXT    NOT NULL CHECK (length(item) > 0),
    artist_mbid  TEXT    CHECK (length(artist_mbid) = 36),
    -- Everything a shelf shows of it (`chorus_services::suggestions`).
    shown        TEXT    NOT NULL CHECK (json_valid(shown)),
    -- Who proposed it, a JSON list.
    sources      TEXT    NOT NULL CHECK (json_valid(sources)),
    PRIMARY KEY (user_id, kind, day, place)
) STRICT, WITHOUT ROWID;
INSERT INTO suggestion_new SELECT user_id, kind, day, place, item, artist_mbid, shown, sources FROM suggestion;
DROP TABLE suggestion;
-- As in 0027: a rename re-parses every view, and album_front trips that parser.
PRAGMA legacy_alter_table = ON;
ALTER TABLE suggestion_new RENAME TO suggestion;
PRAGMA legacy_alter_table = OFF;
