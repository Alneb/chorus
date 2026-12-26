-- Who put a stream there, and the order of streams by it (owner, 2026-12-26: a stranger's mashup at SoundCloud played
-- as Mano Negra's own song, and SoundCloud came before YouTube Music because its bitrate was known).
--
-- What it costs: `pick_rank` is VIRTUAL, so dropping it and making it anew writes no row; the new columns are NULL in
-- old rows, which are read once to check them. An older chorus can't open the database afterwards, as with any migration.

-- `service`: the label's or the artist's own release there; `artist`: the artist's own channel or account; `other`:
-- somebody else's. NULL: a file, or not worked out yet (`chorus_domain::stream_match::Poster`).
ALTER TABLE copy ADD COLUMN poster TEXT CHECK (poster IS NULL OR poster IN ('service','artist','other'));
-- What an upload is called at its service and the channel it is on: the song's own names here are read from them, and
-- only these tell a cover or a mashup.
ALTER TABLE copy ADD COLUMN posted_as TEXT;
ALTER TABLE copy ADD COLUMN posted_by TEXT;

-- As in 0069, the views that a changed table trips step aside and come back as they were.
DROP VIEW album_front;
DROP VIEW track_copy;
ALTER TABLE copy DROP COLUMN pick_rank;
-- The default pick's rank, higher is better. A file here always beats a stream; streams go by how surely they are the
-- song: Bandcamp and YouTube Music, then the artist's own channel, then other videos, then SoundCloud. Within that:
-- lossless, bit depth, sample rate, bitrate, a missing one counting 0. Every "which copy plays" query orders by it.
-- Fields: local × 2^56 + stream's place (0 to 3) × 2^53 + lossless × 2^50 + bit depth (< 2^7) × 2^40
-- + sample rate (< 2^20) × 2^20 + kbps.
ALTER TABLE copy ADD COLUMN pick_rank INTEGER GENERATED ALWAYS AS (
    (kind = 'local') * 72057594037927936
    + (CASE WHEN kind = 'local' OR provider IS NULL THEN 0
            WHEN provider IN ('ytmusic','bandcamp') AND poster IS NOT 'other' THEN 3
            WHEN poster = 'artist' THEN 2
            WHEN provider IN ('ytmusic','bandcamp','youtube') THEN 1
            ELSE 0 END) * 9007199254740992
    + (codec IN ('flac','alac','wav','aiff','wavpack','ape','tta','pcm','truehd','dts_hd_ma','dsd','wma_lossless')) * 1125899906842624
    + min(coalesce(bit_depth, 0), 127) * 1099511627776
    + min(coalesce(sample_rate, 0), 1048575) * 1048576
    + min(coalesce(bitrate_kbps, 0), 1048575)) VIRTUAL;
CREATE VIEW track_copy (track_id, own, id, recording_id, kind, status, playable, pick_rank, provider, file_id) AS
    SELECT t.id, c.track_id IS t.id, c.id, c.recording_id, c.kind, c.status, c.playable, c.pick_rank, c.provider, c.file_id
      FROM track t JOIN copy c ON c.recording_id = t.recording_id;
CREATE VIEW album_front AS
    SELECT g.id AS release_group_id,
           (SELECT r.id FROM release r WHERE r.release_group_id = g.id AND r.hidden = 0
            ORDER BY r.owned DESC, r.id IS g.default_release_id DESC, r.id LIMIT 1) AS release_id
    FROM release_group g;

-- What old uploads were called was kept beside the guesses …
WITH said AS MATERIALIZED (
    SELECT h.value ->> '$.s' AS stream, min(h.value ->> '$.t') AS title, min(h.value ->> '$.a[0]') AS channel
      FROM (SELECT others FROM text_guess UNION ALL SELECT others FROM entry_guess) g, json_each(g.others) h
     WHERE h.value ->> '$.k' <> 'song' GROUP BY 1)
UPDATE copy SET posted_as = said.title, posted_by = said.channel FROM said
 WHERE copy.kind = 'remote' AND said.stream = copy.provider || ':' || copy.provider_ref;
-- … and in the reason of a listen's link, which means the song's only stream.
UPDATE copy SET posted_as = substr(l.why, 30, instr(l.why, '” by ') - 30), posted_by = substr(l.why, instr(l.why, '” by ') + 5)
  FROM (SELECT recording_id, min(why) AS why FROM listen_link
         WHERE method = 'provider' AND why LIKE 'found at a stream provider: “%” by %'
         GROUP BY recording_id HAVING count(DISTINCT why) = 1) l
 WHERE copy.recording_id = l.recording_id AND copy.kind = 'remote' AND copy.provider IN ('youtube', 'soundcloud')
   AND copy.posted_as IS NULL
   AND (SELECT count(*) FROM copy o WHERE o.recording_id = copy.recording_id AND o.kind = 'remote') = 1;
