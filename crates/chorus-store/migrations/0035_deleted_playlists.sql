-- A playlist its owner deleted, kept whole for a while so that it can come back (`playlist_deleted.rs`). `kept` is
-- the playlist, its entries, members and files as JSON; songs, copies and folders go by uuid, as rows are merged
-- and deleted meanwhile.
CREATE TABLE playlist_deleted (
    uuid        TEXT    PRIMARY KEY CHECK (length(uuid) = 36),
    -- The row it had: its history names it. Taken again when it is still free.
    id          INTEGER NOT NULL,
    owner_id    INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    name        TEXT    NOT NULL,
    entries     INTEGER NOT NULL CHECK (entries >= 0),
    deleted_at  INTEGER NOT NULL,
    kept        TEXT    NOT NULL CHECK (json_valid(kept))
) STRICT;
CREATE INDEX playlist_deleted_by_owner ON playlist_deleted(owner_id, deleted_at);
