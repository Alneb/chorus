-- Where a listen was heard, as its scrobbler says it (ListenBrainz's `origin_url` and
-- `music_service`), or the public page of the stream chorus played [G-257].
ALTER TABLE listen ADD COLUMN page TEXT CHECK (page IS NULL OR length(page) > 0);
ALTER TABLE listen ADD COLUMN service TEXT CHECK (service IS NULL OR length(service) > 0);
