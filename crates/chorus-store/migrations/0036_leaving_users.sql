-- An account an administrator deleted: switched off at once (`disabled_at`), and erased with all that is theirs
-- once this moment has come. Until then it can be brought back (`leaving.rs`) [G-001].
ALTER TABLE user ADD COLUMN erase_at INTEGER CHECK (erase_at IS NULL OR disabled_at IS NOT NULL);

-- Who a deleted user's shared playlists go to: as before the member who joined first, editors before viewers,
-- but never a guest (they share nothing) nor somebody who is locked out or leaving. With nobody left to take
-- it, a playlist goes with its owner.
DROP TRIGGER user_hands_over_playlists;
CREATE TRIGGER user_hands_over_playlists BEFORE DELETE ON user BEGIN
    UPDATE playlist SET
        owner_id = (SELECT m.user_id FROM playlist_member m JOIN user u ON u.id = m.user_id
                    WHERE m.playlist_id = playlist.id AND m.user_id <> OLD.id AND u.guest = 0 AND u.disabled_at IS NULL
                    ORDER BY m.role = 'editor' DESC, m.added_at, m.user_id LIMIT 1),
        folder_id = NULL,
        revision = revision + 1,
        updated_at = CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE owner_id = OLD.id
      AND EXISTS (SELECT 1 FROM playlist_member m JOIN user u ON u.id = m.user_id
                  WHERE m.playlist_id = playlist.id AND m.user_id <> OLD.id AND u.guest = 0 AND u.disabled_at IS NULL);
    DELETE FROM playlist_member
    WHERE EXISTS (SELECT 1 FROM playlist p WHERE p.id = playlist_member.playlist_id AND p.owner_id = playlist_member.user_id);
END;

-- A person's private lines leave the journal with them. Each deleted line is looked for in whatever may name it.
CREATE INDEX event_undone_by ON event(undone_by) WHERE undone_by IS NOT NULL;
CREATE INDEX redirect_by_event ON redirect(event_id);
CREATE INDEX review_item_by_event ON review_item(event_id) WHERE event_id IS NOT NULL;
CREATE INDEX user_override_by_event ON user_override(event_id) WHERE event_id IS NOT NULL;
CREATE INDEX source_link_by_event ON source_link(event_id) WHERE event_id IS NOT NULL;
