-- The whole track list of an album here, looked up once and kept: which songs it has, in which places,
-- whatever part of them is here. A row without `songs` says nobody knew it.
CREATE TABLE album_list (
    release_id    INTEGER PRIMARY KEY REFERENCES release(id) ON DELETE CASCADE,
    -- Who said it, and the album's id there.
    source        TEXT    CHECK (length(source) > 0),
    album         TEXT    CHECK (length(album) > 0),
    songs         TEXT    CHECK (songs IS NULL OR json_valid(songs)),
    -- The songs here when it was looked up, and when their numbers were read from it.
    asked_with    TEXT    NOT NULL,
    numbered_with TEXT,
    misses        INTEGER NOT NULL DEFAULT 0 CHECK (misses >= 0),
    looked_up_at  INTEGER NOT NULL,
    check_again_at INTEGER,
    CHECK ((songs IS NULL) = (source IS NULL))
) STRICT;
