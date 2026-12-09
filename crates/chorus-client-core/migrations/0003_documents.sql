-- The mirror redesigned (docs/design/MIRROR.md): what each GET route answered, stored as the
-- DTO's JSON (`doc`), and which entities each document shows (`doc_ref`), so a change to one
-- entity refetches every document that embeds it. The hand-made album/track tables of M3 go;
-- the mirror is a cache, so the next sync takes a fresh snapshot (cursor reset).

DROP TABLE track;
DROP TABLE album;
DROP TABLE artist;
DROP TABLE liked;
DROP TABLE queue;
UPDATE sync_state SET cursor = NULL, snapshot_from = NULL;

-- `kind` is `mirror::DocKey`'s kind ('group', 'edition', 'recording', 'copies', 'artist',
-- 'playlist', and the per-user singletons 'playlists', 'likes', 'stars', 'ratings',
-- 'exclusions', 'queue' whose id is ''). `body` is the DTO with every signed URL cut at '?'.
-- `sort` orders lists built from documents (a release group's title).
CREATE TABLE doc (
    kind  TEXT    NOT NULL,
    id    TEXT    NOT NULL,
    body  TEXT    NOT NULL,
    sort  TEXT,
    snap  INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
) STRICT;
CREATE INDEX doc_by_sort ON doc(kind, sort COLLATE NOCASE, id);

CREATE TABLE doc_ref (
    kind      TEXT NOT NULL,
    id        TEXT NOT NULL,
    ref_kind  TEXT NOT NULL,
    ref_id    TEXT NOT NULL,
    PRIMARY KEY (kind, id, ref_kind, ref_id),
    FOREIGN KEY (kind, id) REFERENCES doc(kind, id) ON DELETE CASCADE
) STRICT;
CREATE INDEX doc_ref_by_target ON doc_ref(ref_kind, ref_id);

-- Merged-away ids the mirror has seen (a refetch answered with the survivor, as the server's 308
-- does): reads follow them, so an old id answers like on the server.
CREATE TABLE doc_moved (
    kind     TEXT NOT NULL,
    id       TEXT NOT NULL,
    into_id  TEXT NOT NULL,
    PRIMARY KEY (kind, id)
) STRICT;
