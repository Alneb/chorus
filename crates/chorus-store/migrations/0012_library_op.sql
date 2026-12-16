-- The log of changes to the library's files [G-192].
-- A change to the library's files (docs/design/TAGS-AND-RENAMER.md): planned first (that is the
-- preview), applied only on a person's word, and the log a restart finishes from. Each item's row
-- is updated as its file is, so a crash loses at most the one being written.
CREATE TABLE library_op (
    id           INTEGER PRIMARY KEY,
    uuid         TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    kind         TEXT    NOT NULL CHECK (kind IN ('tag_write','file_move')),
    -- `stopped`: the server stopped while it ran; what it had done is done.
    state        TEXT    NOT NULL DEFAULT 'planned' CHECK (state IN ('planned','running','done','stopped')),
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    -- What the person saw: an apply names it, so nothing else can be applied.
    plan_hash    TEXT    NOT NULL CHECK (length(plan_hash) = 64),
    -- The operation this one takes back.
    undoes       INTEGER REFERENCES library_op(id) ON DELETE SET NULL,
    -- The journal event, once files were changed.
    event_id     INTEGER REFERENCES event(id),
    created_at   INTEGER NOT NULL,
    finished_at  INTEGER
) STRICT;
CREATE INDEX library_op_by_event ON library_op(event_id) WHERE event_id IS NOT NULL;
CREATE INDEX library_op_by_undoes ON library_op(undoes) WHERE undoes IS NOT NULL;

CREATE TABLE library_op_item (
    op_id            INTEGER NOT NULL REFERENCES library_op(id) ON DELETE CASCADE,
    seq              INTEGER NOT NULL CHECK (seq >= 0),
    file_id          INTEGER NOT NULL REFERENCES file(id) ON DELETE CASCADE,
    -- Where the file was when it was planned.
    dir_id           INTEGER NOT NULL REFERENCES library_dir(id),
    path             TEXT    NOT NULL CHECK (length(path) > 0),
    size             INTEGER NOT NULL CHECK (size >= 0),
    mtime_ms         INTEGER NOT NULL,
    tags_hash        BLOB    CHECK (tags_hash IS NULL OR length(tags_hash) = 32),
    -- `chorus_domain::library_op::ItemChange` as JSON.
    change           TEXT    NOT NULL CHECK (json_valid(change)),
    state            TEXT    NOT NULL CHECK (state IN ('planned','unchanged','refused','done','failed')),
    -- Why it was refused or failed.
    note             TEXT,
    -- The file afterwards: what an undo must find.
    after_size       INTEGER,
    after_mtime_ms   INTEGER,
    after_tags_hash  BLOB    CHECK (after_tags_hash IS NULL OR length(after_tags_hash) = 32),
    PRIMARY KEY (op_id, seq)
) STRICT, WITHOUT ROWID;
CREATE INDEX library_op_item_by_file ON library_op_item(file_id);
