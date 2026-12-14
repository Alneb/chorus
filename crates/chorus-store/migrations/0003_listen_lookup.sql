-- When chorus last looked for a stream for an unlinked listen text, and what it found, so the
-- background lookup tries each text once and comes back only after a while
-- (docs/design/SCROBBLES.md §"Texts not in the library"). A linked text's row is harmless: the
-- lookup reads unlinked texts only.
CREATE TABLE listen_lookup (
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    messy_key   TEXT    NOT NULL CHECK (length(messy_key) = 32),
    tried_at    INTEGER NOT NULL,
    outcome     TEXT    NOT NULL CHECK (outcome IN ('found','unsure','no_result','failed')),
    PRIMARY KEY (user_id, messy_key)
) STRICT, WITHOUT ROWID;
