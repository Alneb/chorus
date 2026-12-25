//! What points at an entity that can be merged, and how each row follows it. A test compares the lists with the
//! schema's foreign keys.

use super::{MergeKind, edit};

/// A column that references the merged entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Ref {
    pub table: &'static str,
    pub column: &'static str,
    pub how: Move,
}

/// How a referencing row follows the survivor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Move {
    /// Re-pointed; a row whose twin exists is deleted (kept in the undo log).
    Repoint,
    /// Names: copied to the survivor as non-primary aliases, so the old title stays searchable.
    Alias,
    /// Re-pointed, and a row that can't move is an error, never deleted (a recording using a
    /// folded credit must never be lost to a constraint).
    Strict,
}

const fn r(table: &'static str, column: &'static str) -> Ref {
    Ref { table, column, how: Move::Repoint }
}

/// Everything that points at a recording (checked against the schema by a test).
pub(super) const RECORDING_REFS: &[Ref] = &[
    r("album_person", "recording_id"),
    r("source_link", "recording_id"),
    r("track", "recording_id"),
    r("copy", "recording_id"),
    r("claim", "recording_id"),
    r("copy_preference", "recording_id"),
    r("credit_role", "recording_id"),
    r("download", "recording_id"),
    r("entity_tag", "recording_id"),
    r("entry_guess", "recording_id"),
    r("exclusion", "recording_id"),
    r("external_id", "recording_id"),
    r("guest_song", "recording_id"),
    r("liked", "recording_id"),
    r("listen_link", "recording_id"),
    r("lyrics", "recording_id"),
    r("lyrics_lookup", "recording_id"),
    r("lyrics_own", "recording_id"),
    r("lyrics_say", "recording_id"),
    r("play", "recording_id"),
    r("playlist_entry", "recording_id"),
    r("rating", "recording_id"),
    Ref { table: "recording_alias", column: "recording_id", how: Move::Alias },
    r("recording_key", "recording_id"),
    r("recording_relation", "from_recording"),
    r("recording_relation", "to_recording"),
    r("recording_work", "recording_id"),
    r("text_guess", "recording_id"),
];

/// Everything that points at a release group.
pub(super) const GROUP_REFS: &[Ref] = &[
    r("entity_tag", "release_group_id"),
    r("claim", "release_group_id"),
    r("copy_rule", "release_group_id"),
    r("exclusion", "release_group_id"),
    r("external_id", "release_group_id"),
    r("rating", "release_group_id"),
    r("release", "release_group_id"),
    r("release_group_image", "release_group_id"),
    r("release_group_series", "release_group_id"),
    r("source_link", "release_group_id"),
    r("star", "release_group_id"),
];

/// Everything that points at a release (a tagless file's guessed album joining its folder's).
pub(super) const RELEASE_REFS: &[Ref] = &[
    // Of two albums' people the survivor's stay; the file is read again every month.
    r("album_people", "release_id"),
    r("album_list", "release_id"),
    r("claim", "release_id"),
    r("copy_rule", "release_id"),
    r("copy_preference", "release_id"),
    r("credit_role", "release_id"),
    r("external_id", "release_id"),
    r("medium", "release_id"),
    Ref { table: "release_alias", column: "release_id", how: Move::Alias },
    r("release_group", "default_release_id"),
    r("release_image", "release_id"),
    r("release_label", "release_id"),
    r("release_video", "release_id"),
    r("source_link", "release_id"),
    r("track", "release_id"),
];

/// Everything that points at an artist. Its credits then name the survivor and are re-keyed,
/// and two credits that became the same are folded into one ([`CREDIT_REFS`]).
pub(super) const ARTIST_REFS: &[Ref] = &[
    Ref { table: "artist_alias", column: "artist_id", how: Move::Alias },
    r("artist_credit_part", "artist_id"),
    r("artist_image", "artist_id"),
    r("artist_relation", "from_artist"),
    r("artist_relation", "to_artist"),
    r("artist_say", "artist_id"),
    r("claim", "artist_id"),
    r("copy_rule", "artist_id"),
    r("credit_role", "artist_id"),
    r("entity_tag", "artist_id"),
    r("exclusion", "artist_id"),
    r("external_id", "artist_id"),
    r("rating", "artist_id"),
    r("source_link", "artist_id"),
    r("star", "artist_id"),
];

const fn strict(table: &'static str, column: &'static str) -> Ref {
    Ref { table, column, how: Move::Strict }
}

/// Everything that points at a credit, except its parts (folded credits' parts are deleted).
pub(super) const CREDIT_REFS: &[Ref] = &[
    strict("recording", "credit_id"),
    strict("release", "credit_id"),
    strict("release_group", "credit_id"),
    strict("track", "credit_id"),
];

/// Columns a merge moves that don't point at the merged entity: a release merge moves tracks
/// onto the survivor's disc, and a release into the survivor's group.
pub(super) const OTHER_MOVES: &[Ref] = &[r("track", "medium_id"), r("release", "release_group_id")];

/// Everything that points at a track (two tracks of one release merge with their recordings).
pub(super) const TRACK_REFS: &[Ref] =
    &[r("bookmark", "track_id"), r("claim", "track_id"), r("copy", "track_id"), r("credit_role", "track_id")];

/// Everything that points at a genre, beside the genres below it (no source gives a tree yet).
pub(super) const GENRE_REFS: &[Ref] = &[r("tag_genre", "genre_id")];

/// Every list of columns a merge may write.
const ALL_REFS: [&[Ref]; 8] =
    [RECORDING_REFS, GROUP_REFS, RELEASE_REFS, TRACK_REFS, ARTIST_REFS, GENRE_REFS, CREDIT_REFS, OTHER_MOVES];

/// Tables a merge deletes rows of without moving them (a folded credit).
const OTHER_TABLES: &[&str] = &["artist_credit", "server_setting", "match_label", "review_item"];

/// A table a merge may touch: names read back from an undo log are never trusted as SQL.
pub(super) fn known_table(name: &str) -> Option<&'static str> {
    ALL_REFS
        .iter()
        .flat_map(|refs| refs.iter().map(|r| r.table))
        .chain(MergeKind::ALL.iter().map(|k| k.table()))
        .chain(edit::TABLES.iter().copied())
        .chain(OTHER_TABLES.iter().copied())
        .find(|t| *t == name)
}

pub(super) fn known_column(table: &str, name: &str) -> Option<&'static str> {
    ALL_REFS.iter().flat_map(|refs| refs.iter()).find(|r| r.table == table && r.column == name).map(|r| r.column)
}
