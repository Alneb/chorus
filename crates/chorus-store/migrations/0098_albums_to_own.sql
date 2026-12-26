-- An album somebody asked to download is wanted whole: a song of it that is found later is downloaded too, without
-- anybody asking again (`album_save.rs`).
ALTER TABLE album_save ADD COLUMN owns INTEGER NOT NULL DEFAULT 0 CHECK (owns IN (0, 1));
-- What its files are made as. NULL: the server's setting.
ALTER TABLE album_save ADD COLUMN format TEXT;
