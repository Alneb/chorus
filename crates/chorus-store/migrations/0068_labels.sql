-- The labels albums came out on, each once however it is spelled, and the editions on each [G-057]
-- (docs/design/STORE.md, "Labels"). Both tables stood ready since 0001 and nothing ever wrote them, so they are made
-- anew in the shape their use needs. Derived: the editions' label claims are what is said, and `labels.rs` writes
-- these from them (at the first start after this, for all there are).
DROP TABLE release_label;
DROP TABLE label;

CREATE TABLE label (
    id    INTEGER PRIMARY KEY,
    -- What two spellings of one label have in common; no other label has it.
    key   TEXT NOT NULL UNIQUE CHECK (length(key) > 0),
    -- The spelling met first.
    name  TEXT NOT NULL CHECK (length(trim(name)) > 0)
) STRICT;

-- An edition's labels in the order its source names them (`id`). An id is never used twice: the undo of a merge
-- moves rows back by it.
CREATE TABLE release_label (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    release_id  INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    label_id    INTEGER NOT NULL REFERENCES label(id) ON DELETE CASCADE
) STRICT;
CREATE INDEX release_label_by_release ON release_label(release_id);
CREATE INDEX release_label_by_label ON release_label(label_id);

-- The editions whose label somebody states: every start looks for one whose rows aren't written.
CREATE INDEX claim_of_label ON claim(release_id) WHERE field = 'label' AND superseded_at IS NULL;
