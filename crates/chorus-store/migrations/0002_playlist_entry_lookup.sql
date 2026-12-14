-- When chorus last looked for a stream for an unmatched playlist entry, and what it found, so
-- the background lookup (chorusd's "playlist streams" sweep) tries each entry once and comes
-- back only after a while (docs/design/DISCOVERY.md §"Playlist songs not in the library").
-- A matched entry needs no row; its row goes with it.
CREATE TABLE playlist_entry_lookup (
    entry_id    INTEGER PRIMARY KEY REFERENCES playlist_entry(id) ON DELETE CASCADE,
    tried_at    INTEGER NOT NULL,
    outcome     TEXT    NOT NULL CHECK (outcome IN ('found','unsure','no_name','no_result','no_provider','failed'))
) STRICT;
