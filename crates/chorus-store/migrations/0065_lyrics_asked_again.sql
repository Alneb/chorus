-- LRCLIB was asked with the album chorus itself named after a lone song, and only for the exact length, so it knew
-- nothing of many songs it has: they are asked about again, at the usual pace (docs/design/LYRICS.md §8).
DELETE FROM lyrics_lookup WHERE source = 'lrclib' AND outcome = 'not_found';
