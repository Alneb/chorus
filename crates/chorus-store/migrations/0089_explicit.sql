-- Whether a copy is marked as explicit [G-307]: by the service a stream is of, or by a file's own tags
-- (`ITUNESADVISORY`, in MP4 `rtng`: 1 and 4 are explicit, 2 is a cleaned version, 0 says nothing).
-- 0: nobody says it is, which is no promise that it isn't.
ALTER TABLE copy ADD COLUMN explicit INTEGER NOT NULL DEFAULT 0 CHECK (explicit IN (0, 1));

-- The tags of the files here are kept as written, so no file is read again.
UPDATE copy SET explicit = 1
WHERE file_id IN (
    SELECT ft.file_id FROM file_tags ft, json_each(ft.tags, '$.tags') tag, json_each(tag.value, '$.items') item
    WHERE ft.seen_at = (SELECT max(l.seen_at) FROM file_tags l WHERE l.file_id = ft.file_id)
      AND (upper(item.value ->> '$.key') IN ('ITUNESADVISORY', 'RTNG', '----:COM.APPLE.ITUNES:ITUNESADVISORY')
           OR (item.value ->> '$.key' = 'TXXX' AND upper(item.value ->> '$.desc') = 'ITUNESADVISORY'))
      AND trim(item.value ->> '$.values[0]') IN ('1', '4')
);
