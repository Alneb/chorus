-- Where a play came from, as the server saw it when it began (docs/design/SCROBBLES.md, "Where a play came from").
-- NULL: it began before this was kept, or the queue doesn't tell.
ALTER TABLE play ADD COLUMN origin TEXT CHECK (origin IN ('hand', 'list', 'shuffle', 'radio', 'suggestion'));
-- Only of a radio's song: how well it was known, which one of the run it was (from 1), and how far the radio went.
ALTER TABLE play ADD COLUMN radio_known TEXT CHECK (radio_known IN ('often', 'once', 'little', 'artist', 'new'));
ALTER TABLE play ADD COLUMN radio_place INTEGER CHECK (radio_place > 0);
ALTER TABLE play ADD COLUMN radio_wander INTEGER CHECK (radio_wander BETWEEN 0 AND 100);
