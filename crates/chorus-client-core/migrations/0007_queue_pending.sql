-- The queue edits not yet confirmed by the server, kept across a restart (G-009; CLIENT-CORE.md
-- §Queue sync): the server queue they were made on (`base`) and the intents, in order, as JSON
-- (`player::PendingQueue`). One row; no row when nothing is pending.
CREATE TABLE queue_pending (
    id        INTEGER PRIMARY KEY CHECK (id = 1),
    body      TEXT    NOT NULL,
    saved_at  INTEGER NOT NULL
) STRICT;
