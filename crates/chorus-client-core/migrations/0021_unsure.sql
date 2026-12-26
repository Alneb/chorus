-- What is shown here of the person's own and the server hasn't confirmed: a write it took or refused, or a page it
-- failed at. Read again with every pass until an answer asked for after `since` is here. `since` counts the readings
-- of one run of the app (`writes::Sent`); every start sets it to 0, before any reading of that run.
CREATE TABLE doc_unsure (
    kind   TEXT    NOT NULL,
    id     TEXT    NOT NULL,
    since  INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
) STRICT, WITHOUT ROWID;

-- Names one write to the server, however often it is sent (`x-chorus-write`).
ALTER TABLE write_outbox ADD COLUMN uid TEXT;
UPDATE write_outbox SET uid = lower(hex(randomblob(16)));
-- Whether it was ever sent: then the server may have done it, though it still waits here.
ALTER TABLE write_outbox ADD COLUMN tried INTEGER NOT NULL DEFAULT 0;
UPDATE write_outbox SET tried = 1;
