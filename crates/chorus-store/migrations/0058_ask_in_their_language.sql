-- Songs in Japanese or Korean that no search was sure of were only looked for by their English names
-- (docs/design/DISCOVERY.md) [G-170]. They are due again once, at the usual pace: the jobs take a few an hour. The
-- three ranges are kana, Chinese characters and hangul.
UPDATE playlist_entry_lookup SET tried_at = 0
 WHERE outcome IN ('unsure', 'no_result')
   AND entry_id IN (SELECT id FROM playlist_entry WHERE resolution <> 'resolved' AND hints GLOB '*[ぁ-ヿ㐀-鿿가-힣]*');

UPDATE listen_lookup SET tried_at = 0
 WHERE outcome IN ('unsure', 'no_result')
   AND EXISTS (SELECT 1 FROM listen l WHERE l.user_id = listen_lookup.user_id AND l.messy_key = listen_lookup.messy_key
                 AND l.artist || ' ' || l.title GLOB '*[ぁ-ヿ㐀-鿿가-힣]*');
