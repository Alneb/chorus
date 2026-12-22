-- `shape`, for each kind of document by itself (`MirrorShapes`, as a JSON list): an upgrade that gives
-- albums a new field copies the albums again, not the library. NULL: `shape` still says it for all.
ALTER TABLE sync_state ADD COLUMN shapes TEXT;
