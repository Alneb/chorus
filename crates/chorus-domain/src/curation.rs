//! The curation vocabulary (design/API-CURATION.md): review items, journal events, who made
//! them, and the scanner's stages. Wire names match the schema's CHECK lists (`review_item`,
//! `event`), so a value read back is parsed, never trusted.

crate::wire_enum! {
    /// What a review item asks (`review_item.kind`).
    pub enum ReviewKind {
        /// Two recordings that may be one.
        MergeRecordings = "merge_recordings",
        /// Two releases that may be one (or a merge already made that asks to be confirmed).
        MergeReleases = "merge_releases",
        /// Two release groups that may be editions of one album.
        GroupEditions = "group_editions",
        MergeArtists = "merge_artists",
        SplitCredit = "split_credit",
        LinkListen = "link_listen",
        MatchMb = "match_mb",
        TagWrite = "tag_write",
        /// The files and the database disagree (owner: handle contradictions explicitly).
        TagConflict = "tag_conflict",
        /// A file without usable tags: which song is it?
        IdentifyFile = "identify_file",
        /// Is this download the song that was asked for (M5)?
        AcquireMatch = "acquire_match",
        /// Move a file to where the library layout says (the reorganise job).
        MoveFile = "move_file",
        /// An old copy that could go (a cleanup suggestion).
        RetireCopy = "retire_copy",
        RelateArtists = "relate_artists",
        /// Map a raw tag onto the curated genre tree.
        MapGenre = "map_genre",
        LinkPlaylistEntry = "link_playlist_entry",
    }
}

impl ReviewKind {
    /// The library entity an item's subjects are; `None` for kinds no rule opens yet.
    pub const fn subject(self) -> Option<LibraryEntity> {
        match self {
            Self::MatchMb => Some(LibraryEntity::Release),
            _ => self.merges(),
        }
    }

    /// The library entity a merge-style item is about; `None` for kinds no rule opens yet.
    pub const fn merges(self) -> Option<LibraryEntity> {
        match self {
            Self::MergeRecordings => Some(LibraryEntity::Recording),
            Self::MergeReleases => Some(LibraryEntity::Release),
            Self::GroupEditions => Some(LibraryEntity::ReleaseGroup),
            Self::MergeArtists => Some(LibraryEntity::Artist),
            Self::SplitCredit
            | Self::LinkListen
            | Self::MatchMb
            | Self::TagWrite
            | Self::TagConflict
            | Self::IdentifyFile
            | Self::AcquireMatch
            | Self::MoveFile
            | Self::RetireCopy
            | Self::RelateArtists
            | Self::MapGenre
            | Self::LinkPlaylistEntry => None,
        }
    }
}

crate::wire_enum! {
    /// Where a review item stands (`review_item.state`).
    pub enum ReviewState {
        Open = "open",
        Accepted = "accepted",
        Rejected = "rejected",
        /// One side no longer exists.
        Expired = "expired",
    }
}

crate::wire_enum! {
    /// What the owner decided about a review item.
    pub enum Verdict {
        Accept = "accept",
        Reject = "reject",
    }
}

crate::wire_enum! {
    /// What deciding a review item did.
    pub enum ReviewOutcome {
        /// The pair was merged (an undoable event).
        Merged = "merged",
        /// Accepted, but the two were already one.
        AlreadyOne = "already_one",
        /// The subject was linked to the record proposed (an undoable event).
        Linked = "linked",
        /// Rejected: never proposed again.
        KeptApart = "kept_apart",
        /// The item confirmed a merge already made; it stands.
        Confirmed = "confirmed",
        /// The item questioned a merge already made; rejecting undid it.
        Undone = "undone",
        /// One side no longer exists.
        Expired = "expired",
    }
}

crate::wire_enum! {
    /// What a journal event did (`event.kind`).
    pub enum EventKind {
        Merge = "merge",
        /// The undo of a merge.
        Split = "split",
        Rename = "rename",
        Relink = "relink",
        TagWrite = "tag_write",
        SetOverride = "set_override",
        RelationAdd = "relation_add",
        RelationRemove = "relation_remove",
        CopyRetire = "copy_retire",
        /// A copy added by hand or by an acquisition.
        CopyAdd = "copy_add",
        /// A printed credit read another way (split into artists, or joined into one).
        CreditRule = "credit_rule",
        /// A user's own like, star, rating or exclusion (their private journal).
        Mark = "mark",
        /// An admin changed a server setting (design/SETTINGS.md).
        Setting = "setting",
        /// A library folder added, changed or removed.
        LibraryDir = "library_dir",
        /// A file moved by chorus (the reorganise job).
        FileMove = "file_move",
        /// Something fetched to own (M5).
        Acquire = "acquire",
        /// A playlist edit (undoable).
        Playlist = "playlist",
        /// Part of a recording, an edition or an album split off by hand into its own (undo joins them).
        Separate = "separate",
        /// A library entity linked to a source's record (a MusicBrainz release), or a link lifted.
        LinkSource = "link_source",
    }
}

crate::wire_enum! {
    /// Who made a journal event, without the detail (`event.actor` is `user:<id>`,
    /// `provider:<name>`, `scan` or `auto`).
    pub enum ActorKind {
        /// The scanner, reading files.
        Scan = "scan",
        /// The identify rules, deciding alone.
        Auto = "auto",
        /// A person (an accepted review, a merge by hand, an undo).
        User = "user",
        /// A metadata provider (MusicBrainz).
        Provider = "provider",
    }
}

crate::wire_enum! {
    /// A library entity the journal names (`redirect.entity` for the mergeable ones).
    pub enum LibraryEntity {
        Artist = "artist",
        ReleaseGroup = "release_group",
        Release = "release",
        Recording = "recording",
        Genre = "genre",
    }
}

crate::wire_enum! {
    /// The scanner's stages, in order (chorus-services `scanner`).
    pub enum ScanStage {
        /// Listing audio files under the root.
        Walk = "walk",
        /// Comparing size and mtime with the index.
        Diff = "diff",
        /// Reading tags of new and changed files.
        Read = "read",
        /// Merging what is one, grouping editions, opening review items.
        Identify = "identify",
        /// Marking files the walk didn't see as missing.
        Sweep = "sweep",
        /// Giving unlinked listens another chance against the new library.
        Relink = "relink",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_kinds_name_their_entity() {
        assert_eq!(ReviewKind::GroupEditions.merges(), Some(LibraryEntity::ReleaseGroup));
        assert_eq!(ReviewKind::MergeArtists.merges(), Some(LibraryEntity::Artist));
        assert_eq!(ReviewKind::MatchMb.merges(), None);
        assert_eq!(ReviewKind::parse("merge_recordings"), Some(ReviewKind::MergeRecordings));
    }
}
