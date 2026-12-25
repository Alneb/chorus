-- A guest has everybody's library, with nothing in it but what they love, save, play and list (docs/design/GUESTS.md)
-- [G-442]. The songs they reached need no list of their own any more.
DROP TABLE guest_song;

-- The albums they saved are looked for as any saved album. A row leaves `guest_album` once its album has its place.
INSERT INTO album_save (user_id, at, state, attempts, next_at)
SELECT user_id, at, 'looking', 0, CAST(unixepoch('subsec') * 1000 AS INTEGER) FROM guest_album WHERE true
ON CONFLICT (user_id, at) DO NOTHING;
