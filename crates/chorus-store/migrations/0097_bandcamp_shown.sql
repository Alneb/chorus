-- What somebody owns at Bandcamp stands in their library as soon as it is known, and streams from there; fetching the
-- files is another matter (docs/design/DISCOVERY.md "Bandcamp purchases").

-- The page everybody sees it at. NULL: Bandcamp named none.
ALTER TABLE bandcamp_sale ADD COLUMN shown_at TEXT;
-- When its page is read next. NULL: it stands in the library, or never will.
ALTER TABLE bandcamp_sale ADD COLUMN show_at INTEGER;
ALTER TABLE bandcamp_sale ADD COLUMN show_tries INTEGER NOT NULL DEFAULT 0 CHECK (show_tries >= 0);
-- The album here, by its public id.
ALTER TABLE bandcamp_sale ADD COLUMN album TEXT;
CREATE INDEX bandcamp_sale_to_show ON bandcamp_sale(show_at) WHERE show_at IS NOT NULL;
