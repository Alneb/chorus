-- Credentials of the installation itself, each sealed under the server key (chorus-auth `seal`):
-- `lastfm_app` is the Last.fm API account an administrator entered (docs/design/SCROBBLES.md
-- §"The Last.fm API account"). Not `server_setting`: settings are listed, journaled and undone.
CREATE TABLE server_secret (
    name        TEXT    PRIMARY KEY CHECK (length(name) > 0),
    sealed      BLOB    NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
