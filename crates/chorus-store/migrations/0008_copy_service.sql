-- Which service a downloaded or bought copy came from (`chorus_domain::asset::Service`), beside
-- how it came to be (`provenance`): the owner asked "have we set the origin flag in the database to
-- know where they are coming from?" (2026-12-14). A library file's service is read from its folder
-- (`Spotify/`, `YTMusic/`, `Bandcamp/`) every scan; a song chorus downloaded itself gets the
-- provider it streamed from (`download.service`, kept until the scan has the file). NULL: not
-- known, or not a download or a purchase. Filled for the files already there by the next scan.
ALTER TABLE copy ADD COLUMN service TEXT
    CHECK (service IS NULL OR service IN ('spotify','ytmusic','youtube','soundcloud','bandcamp','deezer','tidal','qobuz','itunes'));
ALTER TABLE download ADD COLUMN service TEXT
    CHECK (service IS NULL OR service IN ('spotify','ytmusic','youtube','soundcloud','bandcamp','deezer','tidal','qobuz','itunes'));
