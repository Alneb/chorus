-- A song's or an album's genres set by hand (docs/design/GENRES.md) are an override like an artist's
-- (`user_override('recording', id, 'genre', '["ska","punk"]')`) [G-331]. A song's stand before everything. An album's
-- stand before what any source says of its songs too: nearly every file names a genre, so they would do nothing else.
DROP VIEW track_genre;
CREATE VIEW track_genre (track_id, genre_id, weight) AS
    -- By hand: of the song, of its album, of its main artist.
    SELECT t.id, g.id, 1.0 / (1 + j.key)
      FROM track t
      JOIN user_override o ON o.entity = 'recording' AND o.id = t.recording_id AND o.field = 'genre'
      JOIN json_each(o.value) j
      JOIN genre g ON g.name = j.value
    UNION ALL
    SELECT t.id, g.id, 1.0 / (1 + j.key)
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN user_override o ON o.entity = 'release_group' AND o.id = r.release_group_id AND o.field = 'genre'
      JOIN json_each(o.value) j
      JOIN genre g ON g.name = j.value
     WHERE NOT EXISTS (SELECT 1 FROM user_override x WHERE x.entity = 'recording' AND x.id = t.recording_id AND x.field = 'genre')
    UNION ALL
    SELECT t.id, g.id, 1.0 / (1 + j.key)
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
      JOIN user_override o ON o.entity = 'artist' AND o.id = p.artist_id AND o.field = 'genre'
      JOIN json_each(o.value) j
      JOIN genre g ON g.name = j.value
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.release_group_id = r.release_group_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM user_override x WHERE x.entity = 'recording' AND x.id = t.recording_id AND x.field = 'genre')
       AND NOT EXISTS (SELECT 1 FROM user_override x WHERE x.entity = 'release_group' AND x.id = r.release_group_id AND x.field = 'genre')
    UNION ALL
    -- By the sources, in the same order.
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN entity_tag e ON e.recording_id = t.recording_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
     WHERE NOT EXISTS (SELECT 1 FROM user_override x WHERE x.entity = 'recording' AND x.id = t.recording_id AND x.field = 'genre')
       AND NOT EXISTS (SELECT 1 FROM release r JOIN user_override x ON x.entity = 'release_group' AND x.id = r.release_group_id AND x.field = 'genre'
                        WHERE r.id = t.release_id)
    UNION ALL
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN entity_tag e ON e.release_group_id = r.release_group_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM user_override x WHERE x.entity = 'recording' AND x.id = t.recording_id AND x.field = 'genre')
       AND NOT EXISTS (SELECT 1 FROM user_override x WHERE x.entity = 'release_group' AND x.id = r.release_group_id AND x.field = 'genre')
    UNION ALL
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
      JOIN entity_tag e ON e.artist_id = p.artist_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.release_group_id = r.release_group_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM user_override x WHERE x.entity = 'recording' AND x.id = t.recording_id AND x.field = 'genre')
       AND NOT EXISTS (SELECT 1 FROM user_override x WHERE x.entity = 'release_group' AND x.id = r.release_group_id AND x.field = 'genre')
       AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'artist' AND o.id = p.artist_id AND o.field = 'genre');
