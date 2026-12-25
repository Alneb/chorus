//! The library as modelled (design/API-LIBRARY-MODEL.md): release groups and their editions, an
//! edition's media, a recording with its appearances and copies, an artist's profile, and the
//! keyset id walk the bulk snapshots use. Every read takes the caller's [`HiddenRows`].

use std::collections::HashMap;

use chorus_domain::catalog::HiddenRows;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_store::{
    AlbumPeople, ArtistProfileRow, CatalogKind, CopyRow, EditionRow, GroupRow, Keyset, MediumRow, Reached,
    RecordingDetail,
};

use crate::services::{area, pass};

area!(
    /// Catalogue reads.
    Catalog,
    catalog
);

impl Catalog<'_> {
    pass! {
        fn release_groups_page(limit: u32, offset: u32, hidden: HiddenRows) -> Vec<GroupRow>;
        fn release_groups_after(after: i64, limit: u32, hidden: HiddenRows) -> Keyset<GroupRow>;
        // The detail reads take many ids at once: a detail route passes one, a bulk snapshot
        // page passes a page, in the same fixed number of queries (no per-item queries).
        /// Release groups by id, in the order given.
        fn release_groups(ids: &[Id<ReleaseGroup>], hidden: HiddenRows) -> Vec<GroupRow>;
        /// Every edition of each group, hidden ones too (the default-edition rule ranks them all).
        fn groups_editions(groups: &[Id<ReleaseGroup>]) -> HashMap<Id<ReleaseGroup>, Vec<EditionRow>>;
        /// Editions by id, in the order given, hidden or not.
        fn editions(ids: &[Id<Release>]) -> Vec<EditionRow>;
        fn editions_media(ids: &[Id<Release>], hidden: HiddenRows) -> HashMap<Id<Release>, Vec<MediumRow>>;
        fn recording_details(ids: &[Id<Recording>], hidden: HiddenRows) -> Vec<RecordingDetail>;
        /// Who took part in an album, as Discogs' public file says; `None`: nothing is known.
        fn album_people(release: Id<Release>) -> Option<AlbumPeople>;
        /// Which of these recordings the read shows, with their public ids.
        fn recordings_shown(ids: &[Id<Recording>], hidden: HiddenRows) -> HashMap<Id<Recording>, Uid<Recording>>;
        /// Each recording's copies, best first; `reader`'s pins mark the one that plays.
        fn recordings_copies(ids: &[Id<Recording>], hidden: HiddenRows, reader: Option<UserId>) -> HashMap<Id<Recording>, Vec<CopyRow>>;
        fn artist_profiles(ids: &[Id<Artist>], hidden: HiddenRows) -> Vec<ArtistProfileRow>;
        /// One keyset page of ids of `kind` (the bulk snapshots' walk).
        fn catalog_ids_after(kind: CatalogKind, after: i64, limit: u32, hidden: HiddenRows) -> Keyset<i64>;
        /// How many of `kind` that walk sees in all (a snapshot's progress total).
        fn catalog_count(kind: CatalogKind, hidden: HiddenRows) -> u32;
        /// Those of these ids that whoever is asking may be told of, where there are several libraries [G-041].
        fn told_of(kind: Reached, ids: Vec<i64>) -> Vec<i64>;
        fn told_of_uid(kind: Reached, uid: uuid::Uuid) -> bool;
    }
}
