-- The songs chorus itself put on another album: a stream that later says where it is from is asked about here
-- (crates/chorus-store/src/heard_album.rs) [G-362].
CREATE INDEX event_moved_by_itself ON event(json_extract(payload, '$.track'))
 WHERE kind = 'set_override' AND actor = 'auto' AND json_extract(payload, '$.track') IS NOT NULL;
