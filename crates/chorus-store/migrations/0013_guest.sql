-- An account that streams and keeps its own lists, and never sees the library (docs/design/GUESTS.md) [G-442].
ALTER TABLE user ADD COLUMN guest INTEGER NOT NULL DEFAULT 0 CHECK (guest IN (0, 1));
