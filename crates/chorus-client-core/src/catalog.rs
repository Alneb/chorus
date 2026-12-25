//! The library-model reads (`/api/library/release-groups`, `/releases`, `/recordings`,
//! `/artists/{id}/profile`) as typed [`Api`] calls. Bodies are chorus-wire's catalog types;
//! design: docs/design/API-LIBRARY-MODEL.md.

use chorus_domain::id::{ArtistUid, CopyUid, RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid};
use chorus_wire::catalog::{ArtistProfile, CopyList, EditionPage, RecordingPage, ReleaseGroupDto, ReleaseGroupPage};
use chorus_wire::edits::{
    ArtistEdit, CopyEdit, CreditRule, CreditRuleOut, RecordingEdit, ReleaseEdit, ReleaseGroupEdit, SplitAlbums,
    SplitCopies, SplitEditions, SplitTracks, TrackMove,
};
use chorus_wire::library::Page;
use chorus_wire::sync::{DocSum, KeptIn, SnapshotPage, SumKind};
use reqwest::Method;

use crate::api::{Api, Failure};

impl Api {
    /// One page of albums (release groups) by title.
    pub async fn release_groups(&self, offset: u32, limit: u32) -> Result<Page<ReleaseGroupDto>, Failure> {
        self.get(&format!("api/library/release-groups?offset={offset}&limit={limit}")).await
    }

    /// Albums by id after `after` (keyset paging: full copies; `0` for the first page).
    pub async fn release_groups_after(&self, after: i64, limit: u32) -> Result<Page<ReleaseGroupDto>, Failure> {
        self.get(&format!("api/library/release-groups?after={after}&limit={limit}")).await
    }

    /// An album: its editions and the default edition with why it was picked.
    pub async fn release_group(&self, id: ReleaseGroupUid) -> Result<ReleaseGroupPage, Failure> {
        self.get(&format!("api/library/release-groups/{id}")).await
    }

    /// One edition with its media and tracks.
    pub async fn release(&self, id: ReleaseUid) -> Result<EditionPage, Failure> {
        self.get(&format!("api/library/releases/{id}")).await
    }

    /// A recording: credit, appearances and roles.
    pub async fn recording(&self, id: RecordingUid) -> Result<RecordingPage, Failure> {
        self.get(&format!("api/library/recordings/{id}")).await
    }

    /// Who took part in an album and its songs, as Discogs' public file says.
    pub async fn album_people(&self, id: ReleaseUid) -> Result<chorus_wire::catalog::AlbumPeopleDto, Failure> {
        self.get(&format!("api/library/releases/{id}/people")).await
    }

    /// A recording's copies, best first (the format selector), each with its own stream URL.
    pub async fn recording_versions(&self, id: RecordingUid) -> Result<chorus_wire::discover::VersionList, Failure> {
        self.get(&format!("api/library/recordings/{id}/versions")).await
    }

    pub async fn recording_copies(&self, id: RecordingUid) -> Result<CopyList, Failure> {
        self.get(&format!("api/library/recordings/{id}/copies")).await
    }

    /// An artist's aliases, relations and albums.
    pub async fn artist_profile(&self, id: ArtistUid) -> Result<ArtistProfile, Failure> {
        self.get(&format!("api/library/artists/{id}/profile")).await
    }

    // Bulk snapshots (MIRROR.md §Bootstrap): every detail page of one kind, keyset-paged.
    // `after` is the previous page's `next` (0 for the first page).

    pub async fn snapshot_release_groups(
        &self,
        after: i64,
        limit: u32,
    ) -> Result<SnapshotPage<ReleaseGroupPage>, Failure> {
        self.mirrored(&format!("api/sync/snapshot/release-groups?after={after}&limit={limit}"), "items").await
    }

    pub async fn snapshot_releases(&self, after: i64, limit: u32) -> Result<SnapshotPage<EditionPage>, Failure> {
        self.mirrored(&format!("api/sync/snapshot/releases?after={after}&limit={limit}"), "items").await
    }

    pub async fn snapshot_recordings(&self, after: i64, limit: u32) -> Result<SnapshotPage<RecordingPage>, Failure> {
        self.mirrored(&format!("api/sync/snapshot/recordings?after={after}&limit={limit}"), "items").await
    }

    pub async fn snapshot_recording_copies(&self, after: i64, limit: u32) -> Result<SnapshotPage<CopyList>, Failure> {
        self.mirrored(&format!("api/sync/snapshot/recording-copies?after={after}&limit={limit}"), "items").await
    }

    pub async fn snapshot_artists(&self, after: i64, limit: u32) -> Result<SnapshotPage<ArtistProfile>, Failure> {
        self.mirrored(&format!("api/sync/snapshot/artists?after={after}&limit={limit}"), "items").await
    }

    /// What this device keeps for listening without the server: all of it.
    pub async fn tell_kept(&self, kept: &KeptIn) -> Result<(), Failure> {
        self.send_empty(Method::PUT, "api/sync/kept", Some(kept)).await
    }

    /// The sums of one kind's documents, in the snapshot's pages: what a mirror compares itself with.
    pub async fn sync_sums(&self, kind: SumKind, after: i64, limit: u32) -> Result<SnapshotPage<DocSum>, Failure> {
        self.get(&format!("api/sync/sums/{kind}?after={after}&limit={limit}")).await
    }

    // Manual edits (MANUAL-EDITS.md, scope `curate`): each field present is one undoable
    // journal event; the answer is the entity's page.

    pub async fn edit_artist(&self, id: ArtistUid, edit: &ArtistEdit) -> Result<ArtistProfile, Failure> {
        self.send(Method::PATCH, &format!("api/library/artists/{id}"), Some(edit)).await
    }

    pub async fn edit_release(&self, id: ReleaseUid, edit: &ReleaseEdit) -> Result<EditionPage, Failure> {
        self.send(Method::PATCH, &format!("api/library/releases/{id}"), Some(edit)).await
    }

    pub async fn edit_release_group(
        &self,
        id: ReleaseGroupUid,
        edit: &ReleaseGroupEdit,
    ) -> Result<ReleaseGroupPage, Failure> {
        self.send(Method::PATCH, &format!("api/library/release-groups/{id}"), Some(edit)).await
    }

    pub async fn edit_recording(&self, id: RecordingUid, edit: &RecordingEdit) -> Result<RecordingPage, Failure> {
        self.send(Method::PATCH, &format!("api/library/recordings/{id}"), Some(edit)).await
    }

    pub async fn edit_copy(&self, id: CopyUid, edit: &CopyEdit) -> Result<CopyList, Failure> {
        self.send(Method::PATCH, &format!("api/library/copies/{id}"), Some(edit)).await
    }

    pub async fn move_track(&self, id: TrackUid, to: &TrackMove) -> Result<EditionPage, Failure> {
        self.send(Method::POST, &format!("api/library/tracks/{id}/move"), Some(to)).await
    }

    /// Split tracks off a recording that is really two songs; the new recording's page.
    pub async fn split_recording(&self, id: RecordingUid, tracks: &SplitTracks) -> Result<RecordingPage, Failure> {
        self.send(Method::POST, &format!("api/library/recordings/{id}/split"), Some(tracks)).await
    }

    /// Split copies that play another song off a recording; the new recording's page.
    pub async fn split_copies(&self, id: RecordingUid, copies: &SplitCopies) -> Result<RecordingPage, Failure> {
        self.send(Method::POST, &format!("api/library/recordings/{id}/copies/split"), Some(copies)).await
    }

    /// Split tracks off an edition into a new edition of the same album; its page.
    pub async fn split_release(&self, id: ReleaseUid, tracks: &SplitTracks) -> Result<EditionPage, Failure> {
        self.send(Method::POST, &format!("api/library/releases/{id}/split"), Some(tracks)).await
    }

    /// Split editions off an album into a new album; its page.
    pub async fn split_release_group(
        &self,
        id: ReleaseGroupUid,
        editions: &SplitEditions,
    ) -> Result<ReleaseGroupPage, Failure> {
        self.send(Method::POST, &format!("api/library/release-groups/{id}/split"), Some(editions)).await
    }

    /// Give albums of an artist to another one of the same name; the new artist's page.
    pub async fn split_artist(&self, id: ArtistUid, albums: &SplitAlbums) -> Result<ArtistProfile, Failure> {
        self.send(Method::POST, &format!("api/library/artists/{id}/split"), Some(albums)).await
    }

    pub async fn credit_rules(&self) -> Result<Vec<CreditRule>, Failure> {
        self.get("api/library/credit-rules").await
    }

    pub async fn put_credit_rule(&self, rule: &CreditRule) -> Result<CreditRuleOut, Failure> {
        self.send(Method::PUT, "api/library/credit-rules", Some(rule)).await
    }
}
