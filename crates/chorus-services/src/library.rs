//! Library browsing (artists, albums, tracks: the shape Subsonic apps and the old `/api/library`
//! routes use) and delivering what they name (streams, covers). Shared by chorus-api and
//! chorus-subsonic.

use std::collections::HashMap;
use std::path::PathBuf;

use chorus_auth::ServerKey;
use chorus_domain::copy_rule::Network;
use chorus_domain::entity::{Artist, Copy, Genre, Playlist, Release, Track};
use chorus_domain::id::{ArtistId, DeviceId, Id, Uid, UserId};
use chorus_domain::key::{KeyKind, sort_key};
use chorus_domain::radio::nudge;
use chorus_domain::shuffle::{self, Algorithm, Seed};
use chorus_domain::stream::StreamRef;
use chorus_domain::time::UnixMs;
use chorus_domain::user::Standing;
use chorus_providers::stream::cover::CoverUrl;
use chorus_store::{
    AlbumOrder, AlbumRow, ArtistRow, ComposerRow, Editions, HoledAlbum, Keyset, ListScope, LossyAlbum, Materialised,
    MixCandidate, PlaySource, SeriesRow, Spares, Store, TrackOrder, TrackRow, YearRow, Years, one_each, one_of_each,
};
use tracing::warn;

use crate::archive::{Archive, Numbers};
use crate::art::portraits::PictureOf;
use crate::art::{self, ArtCache};
use crate::discover::hits::{guest_song, open_hit};
use crate::discover::{Ahead, Discover};
use crate::error::{Result, ServiceError};
use crate::playback::{self, LookUp, Media, Planned, PlaybackError, Playing, StreamWish};
use crate::services::{Services, area, pass, write};
use crate::song_file::SongFile;
use crate::transcode::Transcoder;

/// New songs a guest may open in an hour; those they had don't count.
pub const GUEST_SONGS_AN_HOUR: u64 = 60;

/// Held from counting a guest's songs to adding one: asked for all at once, they are counted all the same.
static COUNTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Start resolving a stream about to play; not YouTube's for an app that `looks_up` those by itself.
fn prepare(discover: &Discover, stream: StreamRef, looks_up: bool) {
    if !(looks_up && stream.video().is_some()) {
        discover.prepare(vec![stream], Ahead::Playing);
    }
}

area!(
    /// Browse reads and media delivery.
    Library,
    library
);

impl Library<'_> {
    pass! {
        fn artists_page(limit: u32, offset: u32) -> Vec<ArtistRow>;
        /// Keyset paging in id order (full copies).
        fn artists_after(after: i64, limit: u32) -> Keyset<ArtistRow>;
        fn artist(id: Id<Artist>) -> Option<ArtistRow>;
        fn albums_by_artist(id: Id<Artist>, editions: Editions) -> Vec<AlbumRow>;
        /// The songs they are named on that stand on other people's albums.
        fn appears_on(id: Id<Artist>) -> Vec<TrackRow>;
        fn albums(order: AlbumOrder, editions: Editions, offset: u32, size: u32) -> Vec<AlbumRow>;
        /// The streams whose audio is kept for good (loved, in a playlist, on a loved album).
        fn streams_to_keep() -> Vec<StreamRef>;
        fn album_years() -> Vec<YearRow>;
        fn holed_albums() -> Vec<HoledAlbum>;
        fn lossy_albums(user: UserId, limit: u32) -> Vec<LossyAlbum>;
        fn spare_files(limit: u32) -> Spares;
        fn albums_of_years(years: (i32, i32), editions: Editions, offset: u32, size: u32) -> Vec<AlbumRow>;
        /// One page of the albums on a label, in any spelling of its name, the latest first.
        fn label_albums(name: &str, limit: u32, offset: u32) -> Vec<AlbumRow>;
        /// A series by its MusicBrainz id, with the albums of it that are here.
        fn series(mbid: &str) -> Option<SeriesRow>;
        /// Everyone who wrote a song here, by name.
        fn composers() -> Vec<ComposerRow>;
        fn composer_tracks(composer: Id<Artist>, limit: u32, offset: u32) -> Vec<TrackRow>;
        fn saved_albums(user: UserId, offset: u32, size: u32) -> Vec<AlbumRow>;
        fn files_of(releases: &[i64]) -> HashMap<i64, u32>;
        fn albums_after(after: i64, limit: u32) -> Keyset<AlbumRow>;
        fn album(id: Id<Release>) -> Option<AlbumRow>;
        fn album_tracks(id: Id<Release>) -> Vec<TrackRow>;
        fn track(id: Id<Track>) -> Option<TrackRow>;
        /// The track a stream is filed on, once somebody used it.
        fn track_of_stream(stream: &StreamRef) -> Option<Id<Track>>;
        fn tracks_page(limit: u32, offset: u32) -> Vec<TrackRow>;
        fn tracks_ordered(order: TrackOrder, limit: u32, offset: u32) -> Vec<TrackRow>;
        fn tracks_after(after: i64, limit: u32) -> Keyset<TrackRow>;
        /// Every artist (Subsonic's index).
        fn artists() -> Vec<ArtistRow>;
        /// These rows (by raw id), in id order; missing ones are skipped.
        fn artist_rows(ids: &[i64]) -> Vec<ArtistRow>;
        fn album_rows(ids: &[i64]) -> Vec<AlbumRow>;
        fn track_rows(ids: &[i64]) -> Vec<TrackRow>;
    }

    /// Every edition by `artist` that plays, here or from a stream, oldest first: their page in the apps that
    /// know no other place for streams.
    pub async fn albums_that_play(&self, artist: ArtistId) -> Result<Vec<AlbumRow>> {
        let scope = ListScope { album_artists: Some(vec![artist.raw()]), streams: true, ..ListScope::default() };
        let mut albums = self.store.album_facts(&scope).await?;
        albums.sort_by_cached_key(|a| (a.year, sort_key(&a.name, KeyKind::Text), a.id));
        let ids: Vec<i64> = albums.iter().map(|a| a.id).collect();
        Ok(self.store.album_rows(&ids).await?)
    }

    /// Give a search hit a place in the library (DISCOVERY.md §6) and start resolving its stream: it is
    /// about to be played, or at least wanted. Not for an app that `looks_up` YouTube's by itself.
    /// Idempotent: the same hit is the same copy.
    pub async fn materialise(
        &self,
        discover: &Discover,
        key: &ServerKey,
        hit: &str,
        now: UnixMs,
        looks_up: bool,
    ) -> Result<Materialised> {
        let done = discover.materialise(self.store, key, hit, now).await?;
        prepare(discover, open_hit(key, hit, now)?.stream, looks_up);
        Ok(done)
    }

    /// [`Self::materialise`] for a guest, whose list of songs it joins under the provider's names. At
    /// most [`GUEST_SONGS_AN_HOUR`] new ones an hour: each is a question to the provider from this
    /// server's address (design/GUESTS.md §What it costs).
    pub async fn materialise_for_guest(
        &self,
        discover: &Discover,
        key: &ServerKey,
        hit: &str,
        now: UnixMs,
        looks_up: bool,
        guest: UserId,
    ) -> Result<Materialised> {
        let done = self.place_for_guest(discover, key, hit, now, guest).await?;
        // The owner's file plays: the provider needn't be asked.
        if self.store.guest_file(guest, done.track).await?.is_none() {
            prepare(discover, open_hit(key, hit, now)?.stream, looks_up);
        }
        Ok(done)
    }

    /// [`Self::materialise_for_guest`] of a song that isn't played yet: its stream isn't asked for.
    pub(crate) async fn place_for_guest(
        &self,
        discover: &Discover,
        key: &ServerKey,
        hit: &str,
        now: UnixMs,
        guest: UserId,
    ) -> Result<Materialised> {
        let song = guest_song(key, hit, now)?;
        let stream = open_hit(key, hit, now)?.stream;
        let _counting = COUNTING.lock().await;
        let known = self.store.guest_has(guest, &stream).await?;
        let hour_ago = UnixMs(now.0 - 3_600_000);
        if !known && self.store.guest_songs_since(guest, hour_ago).await? >= GUEST_SONGS_AN_HOUR {
            return Err(ServiceError::Conflict("many new songs in the last hour: try again in a while".into()));
        }
        let done = discover.materialise(self.store, key, hit, now).await?;
        write(self.store, async |tx| tx.add_guest_song(guest, done.recording, &song).await).await?;
        Ok(done)
    }

    /// The songs of `album` that have a file here, as one archive; `None` without any.
    pub async fn archive(&self, transcoder: &Transcoder, user: UserId, album: Id<Release>) -> Result<Option<Archive>> {
        let row = self.album(album).await?.ok_or(ServiceError::NotFound("album"))?;
        let songs = self.album_tracks(album).await?;
        let title = format!("{} - {}", row.artist, row.name);
        Ok(Archive::of((self.store, transcoder), Some(user), &title, &songs, Numbers::Album).await?.with_songs())
    }

    /// What `track` plays from for `user`, on any network.
    pub async fn source_of(&self, track: Id<Track>, user: Option<UserId>) -> Result<Option<PlaySource>> {
        Ok(self.store.best_source(track, user, Network::Any).await?)
    }

    /// The streams among what these tracks play from (files need no preparing, a guest's stand-ins either).
    pub async fn streams_of(&self, tracks: &[Uid<Track>], user: UserId) -> Result<Vec<StreamRef>> {
        let mut out = Vec::new();
        for uid in tracks {
            let Some(id) = Services::new(self.store).ids().live(*uid).await? else { continue };
            if let Some(PlaySource::Stream(s)) = self.source_of(id, Some(user)).await?
                && self.store.guest_file(user, id).await?.is_none()
                && self.store.others_file(id).await?.is_none()
            {
                out.push(s.stream);
            }
        }
        Ok(out)
    }

    /// How `user`'s app may get `track` by itself ([`playback::look_up`]).
    pub async fn look_up(
        &self,
        discover: &Discover,
        track: Id<Track>,
        who: (UserId, Standing),
        device: Option<DeviceId>,
        as_it_is: bool,
    ) -> Result<Option<LookUp>> {
        Ok(playback::look_up(self.store, discover, track, who, device, as_it_is).await?)
    }

    /// Plan the delivery of `track`: its best file for `user`, original or transcoded.
    pub async fn plan_stream(
        &self,
        media: Media<'_>,
        track: Id<Track>,
        user: Option<UserId>,
        wish: StreamWish<'_>,
    ) -> Result<Planned, PlaybackError> {
        playback::plan(self.store, media, track, user, wish).await
    }

    /// [`Self::plan_stream`] for a guest ([`playback::plan_for_guest`]).
    pub async fn plan_for_guest(
        &self,
        media: Media<'_>,
        track: Id<Track>,
        guest: UserId,
        wish: StreamWish<'_>,
    ) -> Result<Planned, PlaybackError> {
        playback::plan_for_guest(self.store, media, track, guest, wish).await
    }

    /// What [`Self::plan_stream`] would play of `track`, for an app that says what it can play.
    pub async fn playing(
        &self,
        track: Id<Track>,
        user: Option<UserId>,
        wish: StreamWish<'_>,
    ) -> Result<Option<Playing>> {
        Ok(playback::playing(self.store, track, user, wish).await?)
    }

    /// Plan the delivery of one chosen copy (the format selector).
    pub async fn plan_copy(
        &self,
        media: Media<'_>,
        copy: Id<Copy>,
        user: Option<UserId>,
        wish: StreamWish<'_>,
    ) -> Result<Planned, PlaybackError> {
        playback::plan_copy(self.store, media, copy, user, wish).await
    }

    /// A random mix of up to `size` tracks for `user` [G-246]: the shuffler the user picked
    /// (Settings) over the library within `years` and `genre`, first `size` of its order. Songs hidden from
    /// shuffle never appear; all but chance never pick a hated one. `seed` repeats a mix; without one,
    /// a fresh one is drawn (and answered, so the client can repeat it).
    pub async fn mix(
        &self,
        user: UserId,
        (years, genre): (Years, Option<Id<Genre>>),
        size: usize,
        seed: Option<Seed>,
    ) -> Result<Mix> {
        let songs = one_each(self.store.mix_candidates(user, years, genre).await?);
        let (order, ids) = self.shuffled(user, &songs, size, seed).await?;
        Ok(Mix { algorithm: order.0, seed: order.1, tracks: self.store.track_rows(&ids).await? })
    }

    /// Which songs a mix picks, in its order: the shuffler and seed, then the tracks.
    async fn shuffled(
        &self,
        user: UserId,
        songs: &[MixCandidate],
        size: usize,
        seed: Option<Seed>,
    ) -> Result<((Algorithm, Seed), Vec<i64>)> {
        let algorithm = self.store.user_settings(user).await?.shuffle_algorithm;
        let seed = seed.unwrap_or_else(fresh_seed);
        Ok(((algorithm, seed), drawn(self.store, user, songs, size, (algorithm, seed)).await?))
    }

    /// The whole library (or one genre of it) in a mix's order, by public id, each recording once: `size` songs, as
    /// many as a queue holds at most.
    pub async fn shuffled_uids(
        &self,
        user: UserId,
        (years, genre): (Years, Option<Id<Genre>>),
        size: usize,
        seed: Option<Seed>,
    ) -> Result<(Algorithm, Seed, Vec<Uid<Track>>)> {
        let songs = one_of_each(self.store.mix_candidates(user, years, genre).await?);
        let size = size.min(chorus_domain::queue::MAX_ENTRIES);
        let ((algorithm, seed), ids) = self.shuffled(user, &songs, size, seed).await?;
        let ids: Vec<Id<Track>> = ids.into_iter().map(Id::from_raw).collect();
        let names = self.store.uids_of(&ids).await?;
        Ok((algorithm, seed, ids.iter().filter_map(|id| names.get(id).copied()).collect()))
    }

    /// `track`'s waveform (`transcode::waveform`); empty for a stream, and for a file ffmpeg can't read.
    pub async fn waveform(&self, transcoder: &Transcoder, track: Id<Track>, user: UserId) -> Result<Vec<u8>> {
        let file = match self.source_of(track, Some(user)).await? {
            Some(PlaySource::File(file)) => Some(file),
            // A guest hears the library's file of it, where there is one.
            Some(PlaySource::Stream(_)) => self.store.guest_file(user, track).await?,
            None => None,
        };
        let Some(file) = file else { return Ok(Vec::new()) };
        let drawn = async {
            let song = SongFile::of(transcoder, &file).await?;
            transcoder.waveform(&song.path, song.key()).await
        };
        Ok(drawn.await.unwrap_or_else(|e| {
            warn!(track = track.raw(), error = %e, "no waveform");
            Vec::new()
        }))
    }

    /// `album`'s cover as a file in the art cache, if it has one: the chosen one, the embedded front cover, another
    /// embedded picture, the folder image, then a fetched one (`art`). `size`: a thumbnail's longest edge.
    pub async fn cover(&self, art: &ArtCache, album: Id<Release>, size: Option<u32>) -> Result<Option<PathBuf>> {
        Ok(art::cover(self.store, art, album, size).await?)
    }

    /// `playlist`'s picture as a file in the art cache: four covers in one (`art::playlist_cover`).
    pub async fn playlist_cover(
        &self,
        art: &ArtCache,
        playlist: Id<Playlist>,
        size: Option<u32>,
    ) -> Result<Option<PathBuf>> {
        Ok(art::playlist_cover(self.store, art, playlist, size).await?)
    }

    /// Keep a stream's cover for its edition, unless it has one; waits only a moment.
    pub async fn keep_cover(&self, art: &ArtCache, release: Id<Release>, cover: CoverUrl) {
        crate::discover::cover::keep_cover_soon(self.store, art, release, cover).await;
    }

    /// A person's picture of an artist or an album [G-335]; `false`: the bytes are no picture.
    pub async fn choose_picture(&self, art: &ArtCache, of: PictureOf, bytes: &[u8]) -> Result<bool> {
        art::portraits::choose(self.store, art, of, bytes).await
    }

    /// That picture goes again; `false`: there was none.
    pub async fn unchoose_picture(&self, art: &ArtCache, of: PictureOf) -> Result<bool> {
        art::portraits::unchoose(self.store, art, of).await
    }

    /// `artist`'s portrait as a file in the art cache, if there is one (METADATA.md MD2).
    pub async fn portrait(&self, art: &ArtCache, artist: Id<Artist>, size: Option<u32>) -> Result<Option<PathBuf>> {
        Ok(art::portrait(self.store, art, artist, size).await?)
    }

    /// The cover that stands for an artist without a portrait: one of their albums'.
    pub async fn stand_in_cover(
        &self,
        art: &ArtCache,
        artist: Id<Artist>,
        size: Option<u32>,
    ) -> Result<Option<PathBuf>> {
        let Some(album) = self.store.artist(artist).await?.and_then(|a| a.cover) else { return Ok(None) };
        match self.store.resolve_uid(album).await?.id() {
            Some(album) => self.cover(art, album, size).await,
            None => Ok(None),
        }
    }
}

/// What [`Library::mix`] picked, and how.
#[derive(Debug, Clone)]
pub struct Mix {
    pub algorithm: Algorithm,
    pub seed: Seed,
    pub tracks: Vec<TrackRow>,
}

/// `size` songs in the order this shuffler gives them for `user`, who likes some artists more than others.
pub(crate) async fn drawn(
    store: &Store,
    user: UserId,
    songs: &[MixCandidate],
    size: usize,
    (algorithm, seed): (Algorithm, Seed),
) -> Result<Vec<i64>> {
    let leans = crate::radio::leans(store, user, crate::scrobble::now()).await?;
    let by_artist = |a: i64| leans.get(&Id::from_raw(a)).map_or(1.0, |l| nudge(l.0));
    let entries: Vec<shuffle::Entry<i64, i64>> = songs
        .iter()
        .map(|c| shuffle::Entry {
            id: c.track,
            // Ids of different tables can't collide here: a track with no credit is keyed by
            // its own negated id, which no artist has.
            artist: c.artist.unwrap_or(-c.track),
            album: c.album,
            weight: c.taste.weight_in(algorithm).times(c.artist.map_or(1.0, by_artist)),
        })
        .collect();
    Ok(shuffle::mix(&entries, size, algorithm, seed))
}

/// 64 random bits: std's per-process random hash keys (no RNG dependency for one seed).
pub(crate) fn fresh_seed() -> Seed {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    Seed(h.finish())
}
