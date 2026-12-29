-- The records of a source by when they were fetched, with what names them: the pass that fetches old ones again read
-- every record of the source, payloads and all, to find the oldest few (half a minute with a cold disk).
CREATE INDEX source_record_by_age ON source_record(source, fetched_at, kind, external_id);
-- Artists whose picture was looked for by their name alone: now their very page is asked, where a song of theirs told it.
DELETE FROM lookup_cache WHERE source = 'ytmusic' AND query_key LIKE 'face:%' AND outcome = 'not_found';
