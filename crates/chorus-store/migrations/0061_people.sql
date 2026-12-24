-- Whether the next scan reads this file's tags again though the file is the same: chorus learnt to read something
-- in them. Reading them puts it back to 0.
ALTER TABLE file ADD COLUMN reread INTEGER NOT NULL DEFAULT 0 CHECK (reread IN (0, 1));

-- Now it is everybody besides the artists and composers [G-190]. Only the files that seem to name somebody are
-- read again; one too many costs a moment.
UPDATE file SET reread = 1 WHERE kind = 'audio' AND id IN (
    SELECT file_id FROM file_tags
     WHERE tags LIKE '%"key":"TIPL"%' OR tags LIKE '%"key":"TEXT"%' OR tags LIKE '%"key":"TPE3"%' OR tags LIKE '%"key":"TPE4"%'
        OR tags LIKE '%lyricist"%'
        OR tags LIKE '%writer"%'
        OR tags LIKE '%author"%'
        OR tags LIKE '%arranger"%'
        OR tags LIKE '%producer"%'
        OR tags LIKE '%engineer"%'
        OR tags LIKE '%mixer"%'
        OR tags LIKE '%remixer"%'
        OR tags LIKE '%mixartist"%'
        OR tags LIKE '%conductor"%'
);
