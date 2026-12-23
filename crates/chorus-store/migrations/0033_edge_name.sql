-- An artist the library doesn't know is looked up among the neighbours of known ones by name, each time their page opens.
CREATE INDEX artist_edge_by_name ON artist_edge(name COLLATE NOCASE, to_mbid);
