-- An artist's genres set by hand (docs/design/GENRES.md) are an override like any other
-- (`user_override('artist', id, 'genre', '["ska","punk"]')`), and stand in the place of what the sources say
-- of the artist. What is said of a song or an album still comes first.
DROP VIEW track_genre;
CREATE VIEW track_genre (track_id, genre_id, weight) AS
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN entity_tag e ON e.recording_id = t.recording_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
    UNION ALL
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN entity_tag e ON e.release_group_id = r.release_group_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
    UNION ALL
    SELECT t.id, tg.genre_id, e.weight
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
      JOIN entity_tag e ON e.artist_id = p.artist_id AND e.source <> 'user'
      JOIN tag_genre tg ON tg.tag_id = e.tag_id
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.release_group_id = r.release_group_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'artist' AND o.id = p.artist_id AND o.field = 'genre')
    UNION ALL
    SELECT t.id, g.id, 1.0 / (1 + j.key)
      FROM track t
      JOIN release r ON r.id = t.release_id
      JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
      JOIN user_override o ON o.entity = 'artist' AND o.id = p.artist_id AND o.field = 'genre'
      JOIN json_each(o.value) j
      JOIN genre g ON g.name = j.value
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.release_group_id = r.release_group_id AND x.source <> 'user');
