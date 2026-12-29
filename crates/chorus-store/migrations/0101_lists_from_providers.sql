-- When a stream service was asked for the album's list: the other sources not knowing it says nothing of that.
ALTER TABLE album_list ADD COLUMN provider_asked_at INTEGER;
