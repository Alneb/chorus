-- The write outbox (docs/design/MIRROR.md §Writes): the safe per-user writes made while the
-- server can't be reached (or before the next flush), in order. Each `op` is `writes::Op` as
-- JSON. It is applied to the mirror's documents when queued and re-applied after every sync
-- until the server has it, so the UI shows the user's own change at once.
CREATE TABLE write_outbox (
    seq         INTEGER PRIMARY KEY AUTOINCREMENT,
    op          TEXT    NOT NULL,
    created_at  INTEGER NOT NULL
) STRICT;

-- Ops the server refused (a 4xx other than auth), set aside with the reason: never dropped
-- silently, never blocking the ones behind them.
CREATE TABLE write_outbox_refused (
    seq         INTEGER PRIMARY KEY,
    op          TEXT    NOT NULL,
    created_at  INTEGER NOT NULL,
    reason      TEXT    NOT NULL,
    refused_at  INTEGER NOT NULL
) STRICT;
