-- Albums that music magazines praise [G-184]. Nothing here is about a person: whom somebody chose is a setting of
-- theirs (`user_setting`), and what fits them is worked out when they look.

-- How the last question for a magazine's list of reviews went.
CREATE TABLE reviewer (
    -- `chorus_domain::review::Reviewer`.
    name      TEXT    PRIMARY KEY,
    asked_at  INTEGER NOT NULL,
    -- Why it gave none; NULL: it gave them.
    trouble   TEXT
) STRICT, WITHOUT ROWID;

-- One album an article praises: a review has one, a column on a genre several.
CREATE TABLE review (
    reviewer      TEXT    NOT NULL,
    url           TEXT    NOT NULL,
    -- As the magazine names them.
    artist        TEXT    NOT NULL CHECK (length(artist) > 0),
    album         TEXT    NOT NULL CHECK (length(album) > 0),
    -- What the magazine files it under; NULL: it doesn't say.
    genre         TEXT,
    published_at  INTEGER NOT NULL,
    -- When the album was looked for; NULL: not yet.
    looked_at     INTEGER,
    -- The album that was found (`chorus_services::reviews`); NULL: none.
    found         TEXT    CHECK (json_valid(found)),
    PRIMARY KEY (reviewer, url, artist, album)
) STRICT, WITHOUT ROWID;
CREATE INDEX review_by_day ON review(published_at);
