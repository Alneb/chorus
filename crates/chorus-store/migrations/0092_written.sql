-- The writes that named themselves (`x-chorus-write`) and were done. An app sends one again when its answer was lost;
-- done a second time it would undo what somebody did in between. Dropped after two months (housekeeping).
CREATE TABLE written (
    uid  TEXT    PRIMARY KEY,
    at   INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX written_at ON written (at);
