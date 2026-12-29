-- The records of a source by when they were fetched, with what names them: the pass that fetches old ones again read
-- every record of the source, payloads and all, to find the oldest few (half a minute with a cold disk).
CREATE INDEX source_record_by_age ON source_record(source, fetched_at, kind, external_id);
