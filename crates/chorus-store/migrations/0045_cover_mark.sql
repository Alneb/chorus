-- Which picture an edition shows, as a mark that changes with it (docs/design/COVER-ART.md §Addresses): it is
-- part of the cover's address, so a client that kept the old picture asks for the new one.
-- NULL: not looked at yet. '': there is no picture.
ALTER TABLE release ADD COLUMN cover_mark TEXT;
