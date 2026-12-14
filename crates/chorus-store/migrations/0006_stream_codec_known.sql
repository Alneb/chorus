-- A provider's usual codec is a guess until its stream first plays, and the songs must not show it
-- as a fact ("MP3" that becomes the real codec later; owner, 2026-12-14). `codec_known` is 0 for a
-- remote copy made from that guess and 1 once the played stream said what it sends; every other
-- copy read its codec from the file or the download. The web shows only the provider until then.
ALTER TABLE copy ADD COLUMN codec_known INTEGER NOT NULL DEFAULT 1 CHECK (codec_known IN (0, 1));

-- Copies made before this column: the ones still holding their provider's usual codec are the
-- guess (an observed stream that happens to send the same codec is indistinguishable; it stays
-- hidden until its next play).
UPDATE copy SET codec_known = 0
 WHERE kind = 'remote' AND (
       (provider IN ('ytmusic', 'youtube') AND codec = 'opus')
    OR (provider = 'soundcloud' AND codec = 'aac')
    OR (provider = 'bandcamp' AND codec = 'mp3')
 );
