-- The best guess for a song known only by name (a playlist line, a listen's text) when no stream
-- was sure (owner, 2026-12-14: the best guess plays, with a "?" that opens the alternatives). The
-- guess has its place like any stream (`recording_id`, materialised: cover, album, length);
-- `others` are the provider rows it was chosen from, the guess first (JSON, unsigned: signed again
-- on every read). A link or a match always wins over a guess; statistics and scrobbles follow links
-- only (docs/REFACTOR-one-catalogue.md §7).
CREATE TABLE entry_guess (
    entry_id     INTEGER PRIMARY KEY REFERENCES playlist_entry(id) ON DELETE CASCADE,
    recording_id INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    others       TEXT    NOT NULL CHECK (json_valid(others)),
    guessed_at   INTEGER NOT NULL
) STRICT;
CREATE INDEX entry_guess_by_recording ON entry_guess(recording_id);

CREATE TABLE text_guess (
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    messy_key    TEXT    NOT NULL CHECK (length(messy_key) = 32),
    recording_id INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    others       TEXT    NOT NULL CHECK (json_valid(others)),
    guessed_at   INTEGER NOT NULL,
    PRIMARY KEY (user_id, messy_key)
) STRICT, WITHOUT ROWID;
CREATE INDEX text_guess_by_recording ON text_guess(recording_id);
