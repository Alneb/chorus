-- The radio a user's queue is playing (docs/design/RADIO.md): what it started from, its controls and the songs it
-- placed (`chorus_services::radio`). It means something only while the queue still holds a song it placed.
CREATE TABLE radio (
    user_id     INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
    body        TEXT    NOT NULL CHECK (json_valid(body)),
    updated_at  INTEGER NOT NULL
) STRICT;

-- What a user set by hand on the page of what was learned: an artist more (1) or less (-1), and from when on their
-- plays count again (0: all of them). Nothing here hides anybody: `exclusion` does.
CREATE TABLE artist_say (
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    artist_id    INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    say          INTEGER NOT NULL DEFAULT 0 CHECK (say IN (-1, 0, 1)),
    counts_from  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, artist_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX artist_say_by_artist ON artist_say(artist_id);

-- The same for a genre, by its name as shown.
CREATE TABLE genre_say (
    user_id  INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    genre    TEXT    NOT NULL CHECK (length(trim(genre)) > 0),
    say      INTEGER NOT NULL CHECK (say IN (-1, 1)),
    PRIMARY KEY (user_id, genre)
) STRICT, WITHOUT ROWID;
