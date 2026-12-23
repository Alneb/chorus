-- What an app keeps for listening without the server, as it last said: the public ids of songs,
-- albums and artists, as a JSON list. A streamed song on somebody's phone is theirs, though nothing else names it
-- [G-312].
CREATE TABLE device_keep (
    device_id  INTEGER PRIMARY KEY REFERENCES device(id) ON DELETE CASCADE,
    kept       TEXT    NOT NULL CHECK (json_valid(kept)),
    told_at    INTEGER NOT NULL
) STRICT;
