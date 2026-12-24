-- What a person wants to have [G-035] (docs/design/DISCOVERY.md, "Wanted").

-- An album to get. That it is here is told from the library whenever the list is read, never kept.
CREATE TABLE wanted (
    id        INTEGER PRIMARY KEY,
    user_id   INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- Its page (`AlbumAt`): chorus:…, musicbrainz:…, ytmusic:…
    at        TEXT    NOT NULL CHECK (length(at) > 0),
    -- 0: all of its songs. 1: they are here, in better quality.
    better    INTEGER NOT NULL CHECK (better IN (0, 1)),
    title     TEXT    NOT NULL CHECK (length(trim(title)) > 0),
    artist    TEXT    NOT NULL,
    date      TEXT,
    -- How many songs it has, where its list says so.
    songs     INTEGER CHECK (songs > 0),
    -- Where its picture is (`discover::cover::Picture`).
    picture   TEXT    CHECK (json_valid(picture)),
    -- It came by itself, from an artist they follow.
    followed  INTEGER NOT NULL DEFAULT 0 CHECK (followed IN (0, 1)),
    -- Such a one they took off: it must not come again.
    dropped   INTEGER NOT NULL DEFAULT 0 CHECK (dropped IN (0, 1)),
    added_at  INTEGER NOT NULL,
    UNIQUE (user_id, at),
    CHECK (dropped = 0 OR followed = 1)
) STRICT;

-- An artist whose new albums come to the list.
CREATE TABLE wanted_artist (
    id        INTEGER PRIMARY KEY,
    user_id   INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- Their MusicBrainz id, else the key of their name.
    who       TEXT    NOT NULL CHECK (length(who) > 0),
    name      TEXT    NOT NULL CHECK (length(trim(name)) > 0),
    mbid      TEXT    CHECK (length(mbid) = 36),
    added_at  INTEGER NOT NULL,
    UNIQUE (user_id, who)
) STRICT;
