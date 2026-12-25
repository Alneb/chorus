-- Where each artist somebody plays stands on their map [G-486] (docs/design/TASTE-MAP.md).

CREATE TABLE taste_map (
    user_id  INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
    made_at  INTEGER NOT NULL,
    -- The places and areas (`chorus_services::taste_map`). How often each was played is counted when it is shown.
    map      TEXT    NOT NULL CHECK (json_valid(map))
) STRICT;
