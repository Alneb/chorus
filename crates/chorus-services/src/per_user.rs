//! Per-user marks (design/API-PER-USER.md): stars, ratings, exclusions, likes as stored, and the
//! journal of one's own marks. Always the caller's own: every call is keyed by their user.
//! Likes and listen deletes that are mirrored to scrobble services go through
//! [`crate::scrobble::Scrobbles`]; this area holds the rest.

use std::collections::HashMap;

use chorus_domain::entity::Recording;
use chorus_domain::id::{ArtistId, Id, ListenId, ReleaseGroupId, ReleaseId, TrackId, UserId};
use chorus_domain::link::StreamLookup;
use chorus_domain::listen::MessyKey;
use chorus_domain::rating::{ExclusionScope, Stars, Target};
use chorus_domain::time::UnixMs;
use chorus_store::{
    AlbumRow, ArtistInStep, ArtistRow, Bookmark, GenreAtHour, GuestAlbum, GuestTrack, Heard, HeardFamily, HeardQuery,
    HourOfWeek, KeptGuess, ListenDelivery, ListenOrder, ListenRange, ListenStats, ListenStep, Mark, MarkEvent,
    Personal, Played, PlayedOf, Recap, RecapQuery, SongHistory, StatsQuery, StoredLike, StoredListen, TrackRow,
};

use crate::services::{area, pass, pass_write};

/// [`PerUser::personal`], cached per user: Subsonic needs it on every
/// media request, and it reads every love, star and rating the user has (10–30 ms with 10k
/// loves). The entry is keyed by the user's newest private change and the library generation,
/// two single-row index reads, so a like, a star, a rating or a scan makes it stale at once.
#[derive(Debug, Default)]
pub struct PersonalCache {
    by_user: std::sync::Mutex<CachedPersonal>,
}

/// Each user's marks with the key they were read at: (newest private change, library generation).
type CachedPersonal = std::collections::HashMap<UserId, ((i64, i64), std::sync::Arc<Personal>)>;

impl PersonalCache {
    /// The user's marks, from the cache when nothing of theirs (or the library) changed since.
    pub async fn get(&self, svc: crate::Services<'_>, user: UserId) -> crate::error::Result<std::sync::Arc<Personal>> {
        let key = (svc.store.user_change_seq(user).await?, svc.store.library_generation().await?);
        if let Some((k, p)) = self.lock().get(&user)
            && *k == key
        {
            return Ok(p.clone());
        }
        let fresh = std::sync::Arc::new(svc.store.personal(user).await?);
        self.lock().insert(user, (key, fresh.clone()));
        Ok(fresh)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CachedPersonal> {
        // The map stays consistent between statements, so a panic elsewhere doesn't spoil it.
        self.by_user.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

area!(
    /// Stars, ratings, exclusions and one's own marks.
    PerUser,
    per_user
);

impl PerUser<'_> {
    pass! {
        /// What the user starred and liked, with dates (Subsonic's `starred` fields).
        fn personal(user: UserId) -> Personal;
        fn stars(user: UserId) -> Vec<(Target, UnixMs)>;
        fn ratings(user: UserId) -> Vec<(Target, Stars, UnixMs)>;
        fn exclusions(user: UserId, scope: ExclusionScope) -> Vec<Target>;
        /// The places in songs they keep [G-030], the last one changed first.
        fn bookmarks(user: UserId) -> Vec<Bookmark>;
        fn likes(user: UserId, limit: u32) -> Vec<StoredLike>;
        fn likes_after(user: UserId, skip: u32, limit: u32) -> Vec<StoredLike>;
        /// Those of these songs a guest reached, as they play for them.
        fn guest_tracks(guest: UserId, recordings: &[Id<Recording>]) -> HashMap<Id<Recording>, GuestTrack>;
        /// The albums a guest saved, the last one first.
        fn guest_albums(guest: UserId) -> Vec<GuestAlbum>;
        /// The albums the user played, recently or most [G-116].
        fn heard_albums(user: UserId, q: HeardQuery) -> Vec<Heard<AlbumRow>>;
        fn heard_songs(user: UserId, q: HeardQuery) -> Vec<Heard<TrackRow>>;
        fn heard_songs_of(user: UserId, artist: ArtistId, q: HeardQuery) -> Vec<Heard<TrackRow>>;
        fn heard_artists(user: UserId, q: HeardQuery) -> Vec<Heard<ArtistRow>>;
        fn heard_families(user: UserId, q: HeardQuery) -> Vec<HeardFamily>;
        fn listen_count(user: UserId) -> u32;
        /// When their first and last listens were.
        fn listen_span(user: UserId) -> Option<(UnixMs, UnixMs)>;
        /// What the user's listens add up to over a time [G-086].
        fn listen_stats(user: UserId, q: StatsQuery) -> ListenStats;
        /// The same by day of the week and hour, by the year the music is from, by genre and by artist.
        fn listens_by_hour(user: UserId, from: UnixMs, until: UnixMs) -> Vec<HourOfWeek>;
        fn listens_by_release_year(user: UserId, from: UnixMs, until: UnixMs) -> Vec<(i64, u32)>;
        fn genres_by_hour(user: UserId, from: UnixMs, until: UnixMs) -> Vec<GenreAtHour>;
        fn artists_by_step(user: UserId, from: UnixMs, until: UnixMs, artists: &[ArtistId], step: ListenStep) -> Vec<ArtistInStep>;
        fn albums_heard_by_artist(user: UserId, from: UnixMs, until: UnixMs, artists: &[ArtistId]) -> Vec<(ArtistId, ReleaseId, u32)>;
        /// A year or a month of listening told back [G-228].
        fn recap(user: UserId, q: RecapQuery) -> Recap;
        /// The user's listens in `range`, newest first.
        fn recent_listens(user: UserId, range: ListenRange, count: u32) -> Vec<StoredListen>;
        /// The user's listens that have every one of these words, newest first.
        fn listens_found(user: UserId, words: &str, before: Option<UnixMs>, count: u32) -> Vec<StoredListen>;
        /// One page of all the user's listens in another order (`true`: turned round) [G-399].
        fn listens_by(user: UserId, by: (ListenOrder, bool), offset: u32, count: u32) -> Vec<StoredListen>;
        /// How often the user played a song or an artist, first and last.
        fn played(user: UserId, of: PlayedOf) -> Option<Played>;
        /// How often the user played each song [G-393].
        fn plays_by_song(user: UserId) -> Vec<SongHistory>;
        /// How these listens stand with their user's scrobble accounts.
        fn listen_deliveries(listens: &[ListenId]) -> Vec<ListenDelivery>;
        /// How the last stream lookup of each of `user`'s listen texts ended, by text key.
        fn text_lookups(user: UserId, keys: &[&MessyKey]) -> HashMap<String, StreamLookup>;
        /// The song each of `user`'s listen texts is linked to, by text key.
        fn text_links(user: UserId, keys: &[&MessyKey]) -> HashMap<String, Id<Recording>>;
        /// The best guesses kept for `user`'s listen texts, by text key.
        fn text_guesses(user: UserId, keys: &[&MessyKey]) -> HashMap<String, KeptGuess>;
        /// The user's listen of this text key in the second `at_s` (ListenBrainz `delete-listen`
        /// names a listen by time and MSID).
        fn listen_at_second(user: UserId, at_s: i64, key: &MessyKey) -> Option<ListenId>;
        /// The user's own mark events, newest first, before the event `before`.
        fn marks(user: UserId, before: Option<i64>, limit: u32) -> Vec<MarkEvent>;
        /// One of the user's own mark events (another user's is `NotFound`).
        fn own_mark(user: UserId, event: i64) -> Mark;
        /// What a rating of this track lands on (its recording).
        fn track_target(track: TrackId) -> Option<Target>;
        /// What a rating or star of this release lands on (its release group).
        fn release_target(release: ReleaseId) -> Option<Target>;
    }

    pass_write! {
        /// Set (`Some`) or clear a rating; `false` if nothing changed.
        fn set_rating(user: UserId, target: Target, stars: Option<Stars>) -> bool;
        fn star_release_group(user: UserId, group: ReleaseGroupId, on: bool) -> bool;
        fn star_artist(user: UserId, artist: ArtistId, on: bool) -> bool;
        fn set_exclusion(user: UserId, scope: ExclusionScope, target: Target, on: bool) -> bool;
        /// Keep a place in a song, instead of the one they had there.
        fn put_bookmark(user: UserId, track: TrackId, position_ms: u32, comment: Option<&str>) -> ();
        fn add_guest_album(guest: UserId, album: &GuestAlbum) -> ();
        fn remove_guest_album(guest: UserId, at: &str) -> ();
        fn delete_bookmark(user: UserId, track: TrackId) -> bool;
    }
}
