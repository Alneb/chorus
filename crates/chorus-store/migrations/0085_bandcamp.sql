-- What people bought on Bandcamp [G-219]: each person's own account there, and its sales.

CREATE TABLE bandcamp_account (
    user_id     INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
    -- The account's name in Bandcamp's addresses.
    fan         TEXT    NOT NULL CHECK (length(fan) > 0),
    -- The browser's sign-in, sealed with the server's key.
    sealed      BLOB    NOT NULL,
    -- What is bought from now on comes by itself.
    automatic   INTEGER NOT NULL DEFAULT 1 CHECK (automatic IN (0, 1)),
    -- When its list was last read.
    looked_at   INTEGER,
    -- When it is read again. NULL: not before the person connects it again.
    due_at      INTEGER,
    failure     TEXT
) STRICT;

CREATE TABLE bandcamp_sale (
    user_id     INTEGER NOT NULL REFERENCES bandcamp_account(user_id) ON DELETE CASCADE,
    -- Bandcamp's key of it ("p123").
    sale        TEXT    NOT NULL,
    artist      TEXT    NOT NULL,
    title       TEXT    NOT NULL,
    -- `there`: only listed. `done`: its songs are in the library.
    state       TEXT    NOT NULL CHECK (state IN ('there', 'waiting', 'done', 'failed')),
    attempts    INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_at     INTEGER,
    reason      TEXT,
    found_at    INTEGER NOT NULL,
    PRIMARY KEY (user_id, sale),
    CHECK ((state = 'waiting') = (next_at IS NOT NULL))
) STRICT, WITHOUT ROWID;
CREATE INDEX bandcamp_sale_due ON bandcamp_sale(next_at) WHERE state = 'waiting';
