-- Playlists that are also at ListenBrainz, and those of others there that somebody follows [G-069]
-- (docs/design/SINKS-IMPORTS.md, "Playlists at ListenBrainz").

-- A playlist its owner put on ListenBrainz, and how it stands there. Gone with the account: then nothing can be
-- sent any more.
CREATE TABLE playlist_on_lb (
    playlist_id  INTEGER PRIMARY KEY REFERENCES playlist(id) ON DELETE CASCADE,
    account_id   INTEGER NOT NULL REFERENCES scrobble_account(id) ON DELETE CASCADE,
    -- Its id there.
    remote_id    TEXT    NOT NULL CHECK (length(remote_id) = 36),
    public       INTEGER NOT NULL CHECK (public IN (0, 1)),
    -- blake3 of the name and songs last sent: another one has to be sent.
    sent         BLOB    NOT NULL CHECK (length(sent) = 32),
    sent_at      INTEGER NOT NULL,
    songs        INTEGER NOT NULL CHECK (songs >= 0),
    -- Songs without a MusicBrainz recording, which it can't hold.
    left_out     INTEGER NOT NULL CHECK (left_out >= 0),
    -- It was deleted there: nothing is sent until its owner puts it there again.
    gone         INTEGER NOT NULL DEFAULT 0 CHECK (gone IN (0, 1)),
    -- Sending it failed this many times in a row, why, and when it is tried again.
    failures     INTEGER NOT NULL DEFAULT 0 CHECK (failures >= 0),
    failure      TEXT,
    due_at       INTEGER NOT NULL DEFAULT 0,
    CHECK ((failure IS NULL) = (failures = 0))
) STRICT;
CREATE INDEX playlist_on_lb_by_account ON playlist_on_lb(account_id);

-- Another owner has another account there: theirs isn't written to for somebody else.
CREATE TRIGGER playlist_on_lb_owner AFTER UPDATE OF owner_id ON playlist WHEN NEW.owner_id <> OLD.owner_id BEGIN
    DELETE FROM playlist_on_lb WHERE playlist_id = NEW.id;
END;

-- An external playlist that is read again from its `source_uri` now and then; nobody changes its songs here.
CREATE TABLE playlist_follow (
    playlist_id  INTEGER PRIMARY KEY REFERENCES playlist(id) ON DELETE CASCADE,
    -- Who made it there.
    creator      TEXT,
    -- It is no longer there, or no longer public: its songs stay as they were.
    gone         INTEGER NOT NULL DEFAULT 0 CHECK (gone IN (0, 1)),
    failures     INTEGER NOT NULL DEFAULT 0 CHECK (failures >= 0),
    due_at       INTEGER NOT NULL
) STRICT;
CREATE INDEX playlist_follow_due ON playlist_follow(due_at);
