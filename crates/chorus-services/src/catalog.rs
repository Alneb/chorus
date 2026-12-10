//! The library as modelled (design/API-LIBRARY-MODEL.md): release groups and their editions, an
//! edition's media, a recording with its appearances and copies, an artist's profile, and the
//! keyset id walk the bulk snapshots use. Every read takes the caller's [`HiddenRows`].

use chorus_domain::catalog::HiddenRows;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{Id, UserId};
use chorus_store::{ArtistProfileRow, CatalogKind, CopyRow, EditionRow, GroupRow, Keyset, MediumRow, RecordingDetail};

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
        fn release_group(id: Id<ReleaseGroup>, hidden: HiddenRows) -> Option<GroupRow>;
        /// Every edition of a group, hidden ones too (the default-edition rule ranks them all).
        fn group_editions(id: Id<ReleaseGroup>) -> Vec<EditionRow>;
        fn edition(id: Id<Release>) -> Option<EditionRow>;
        fn edition_media(id: Id<Release>, hidden: HiddenRows) -> Vec<MediumRow>;
        fn recording_detail(id: Id<Recording>, hidden: HiddenRows) -> Option<RecordingDetail>;
        /// A recording's copies, best first; `reader`'s pins mark the one that plays.
        fn recording_copies(id: Id<Recording>, hidden: HiddenRows, reader: Option<UserId>) -> Vec<CopyRow>;
        fn artist_profile(id: Id<Artist>, hidden: HiddenRows) -> Option<ArtistProfileRow>;
        /// One keyset page of ids of `kind` (the bulk snapshots' walk).
        fn catalog_ids_after(kind: CatalogKind, after: i64, limit: u32, hidden: HiddenRows) -> Keyset<i64>;
    }
}
