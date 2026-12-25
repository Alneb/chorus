-- Several libraries on one server [G-041]: songs, albums and artists are shared rows, a file belongs to the library of
-- the folder it lies in. What a person sees of them is worked out while reading (chorus-store `own_library`).

CREATE TABLE library (
    id          INTEGER PRIMARY KEY,
    uuid        TEXT    NOT NULL UNIQUE CHECK (length(uuid) = 36),
    name        TEXT    NOT NULL CHECK (length(trim(name)) > 0),
    created_at  INTEGER NOT NULL
) STRICT;

-- The library there was before there were several: everybody's until they get one of their own.
INSERT INTO library (id, uuid, name, created_at)
VALUES (1,
        lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' || substr(hex(randomblob(2)), 2) || '-'
              || substr('89ab', 1 + (random() & 3), 1) || substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))),
        'Library', CAST(unixepoch('subsec') * 1000 AS INTEGER));

-- Which library's music a folder holds; a folder of cached streams is nobody's.
ALTER TABLE library_dir ADD COLUMN library_id INTEGER REFERENCES library(id);
UPDATE library_dir SET library_id = 1 WHERE role = 'library';
CREATE INDEX library_dir_by_library ON library_dir(library_id);

-- Whose library somebody uses. NULL: the first one, or none for a guest.
ALTER TABLE user ADD COLUMN library_id INTEGER REFERENCES library(id);
CREATE INDEX user_by_library ON user(library_id) WHERE library_id IS NOT NULL;
