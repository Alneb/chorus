-- The picture tables' `source` CHECK predates the one Source enum (`chorus-domain/src/source.rs`):
-- it listed a subset of names, so a picture whose source was outside it ('catalogue', e.g. a
-- catalogue album's picture in the background pass) was silently dropped by `INSERT OR IGNORE`
-- (which ignores CHECK violations too) and asked for again on every pass, recording a change
-- every time. Rebuilt with every name `Source` has, the list `lookup_cache.source` already
-- keeps. STRICT WITHOUT ROWID tables have to be copied; no view names them.
CREATE TABLE release_image_new (
    release_id  INTEGER NOT NULL REFERENCES release(id) ON DELETE CASCADE,
    image_hash  BLOB    NOT NULL REFERENCES image(hash),
    kind        TEXT    NOT NULL CHECK (kind IN ('front','back','booklet','medium','tray','spine','obi','liner','sticker','poster',
                                                 'track','matrix','raw','other')),
    source      TEXT    NOT NULL CHECK (source IN ('user','file_tag','file_path','sidecar','audio','cd','musicbrainz','discogs',
                                                 'wikidata','catalogue','spotify','deezer','itunes','bandcamp','acoustid','songrec',
                                                 'listenbrainz','lastfm','scrobble','ytmusic','youtube','soundcloud',
                                                 'bandcamp_stream','mixcloud','soulseek','chorus_peer','lrclib','musixmatch','genius',
                                                 'netease','qq','coverart_archive','fanart','provider','inferred','auto')),
    PRIMARY KEY (release_id, image_hash)
) STRICT, WITHOUT ROWID;

INSERT INTO release_image_new (release_id, image_hash, kind, source)
SELECT release_id, image_hash, kind, source FROM release_image;

DROP TABLE release_image;
-- Same reason as 0007: SQLite re-parses every view on a table rename and album_front's
-- correlated subquery trips that parser; no view names `release_image`.
PRAGMA legacy_alter_table = ON;
ALTER TABLE release_image_new RENAME TO release_image;
PRAGMA legacy_alter_table = OFF;

CREATE TABLE release_group_image_new (
    release_group_id  INTEGER NOT NULL REFERENCES release_group(id) ON DELETE CASCADE,
    image_hash        BLOB    NOT NULL REFERENCES image(hash),
    source            TEXT    NOT NULL CHECK (source IN ('user','file_tag','file_path','sidecar','audio','cd','musicbrainz','discogs',
                                                 'wikidata','catalogue','spotify','deezer','itunes','bandcamp','acoustid','songrec',
                                                 'listenbrainz','lastfm','scrobble','ytmusic','youtube','soundcloud',
                                                 'bandcamp_stream','mixcloud','soulseek','chorus_peer','lrclib','musixmatch','genius',
                                                 'netease','qq','coverart_archive','fanart','provider','inferred','auto')),
    PRIMARY KEY (release_group_id, image_hash)
) STRICT, WITHOUT ROWID;

INSERT INTO release_group_image_new (release_group_id, image_hash, source)
SELECT release_group_id, image_hash, source FROM release_group_image;

DROP TABLE release_group_image;
PRAGMA legacy_alter_table = ON;
ALTER TABLE release_group_image_new RENAME TO release_group_image;
PRAGMA legacy_alter_table = OFF;

CREATE TABLE artist_image_new (
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    image_hash  BLOB    NOT NULL REFERENCES image(hash),
    source      TEXT    NOT NULL CHECK (source IN ('user','file_tag','file_path','sidecar','audio','cd','musicbrainz','discogs',
                                                 'wikidata','catalogue','spotify','deezer','itunes','bandcamp','acoustid','songrec',
                                                 'listenbrainz','lastfm','scrobble','ytmusic','youtube','soundcloud',
                                                 'bandcamp_stream','mixcloud','soulseek','chorus_peer','lrclib','musixmatch','genius',
                                                 'netease','qq','coverart_archive','fanart','provider','inferred','auto')),
    PRIMARY KEY (artist_id, image_hash)
) STRICT, WITHOUT ROWID;

INSERT INTO artist_image_new (artist_id, image_hash, source)
SELECT artist_id, image_hash, source FROM artist_image;

DROP TABLE artist_image;
PRAGMA legacy_alter_table = ON;
ALTER TABLE artist_image_new RENAME TO artist_image;
PRAGMA legacy_alter_table = OFF;
