-- The songs most people play of an artist, as ListenBrainz has them (docs/design/SUBSONIC.md) [G-248], for servers
-- without a map of music. An artist an app asks about is wanted until the answer is here; the last one stands meanwhile.
CREATE TABLE artist_top (
    artist_mbid TEXT    PRIMARY KEY CHECK (length(artist_mbid) = 36),
    -- Titles as a JSON list, the most played first.
    titles      TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(titles)),
    wanted_at   INTEGER,
    answered_at INTEGER
) STRICT, WITHOUT ROWID;
CREATE INDEX artist_top_wanted ON artist_top(wanted_at) WHERE wanted_at IS NOT NULL;
