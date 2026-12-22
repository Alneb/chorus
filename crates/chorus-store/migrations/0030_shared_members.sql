-- Which bands share people (IDENTITY.md §5): from a person to the bands that name them, without reading
-- every band's members. Similar artists are most of the table and are never asked for this way.
CREATE INDEX artist_edge_members ON artist_edge(to_mbid, record_id) WHERE relation IN ('member','member_of');
