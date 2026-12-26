-- Which artists and albums name a Wikidata item (`wikidata_named`) was read from every claim there is: 14 to 24 s on a
-- server whose disk is busy, to find nothing new (2026-12-26). The conditions are the query's own, word for word:
-- SQLite uses the index only then.
CREATE INDEX claim_naming_wikidata ON claim(artist_id, release_group_id)
 WHERE field = 'link' AND superseded_at IS NULL AND value LIKE 'wikidata %';
