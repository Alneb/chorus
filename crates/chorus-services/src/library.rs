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
use chorus_providers::stream::cover::CoverUrl;
use chorus_store::{
    AlbumOrder, AlbumRow, ArtistRow, ComposerRow, Editions, HoledAlbum, Keyset, ListScope, LossyAlbum, Materialised,
    MixCandidate, PlaySource, SeriesRow, Spares, Store, TrackOrder, TrackRow, YearRow, Years, one_each, one_of_each,
    over_all,
};
use tracing::warn;

use crate::archive::{Archive, Numbers};
use crate::art::portraits::PictureOf;
use crate::art::{self, ArtCache};
use crate::discover::hits::open_hit;
use crate::discover::{Ahead, Discover, StreamCache};
use crate::error::{Result, ServiceError};
use crate::playback::{self, LookUp, Media, Planned, PlaybackError, Playing, StreamWish};
use crate::services::{Services, area, pass, write};
use crate::song_file::SongFile;
use crate::transcode::{SourceKey, Transcoder};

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
    }

    /// A song as whoever asks may play it, also where they keep it and only another library has a file.
    pub async fn track(&self, id: Id<Track>) -> Result<Option<TrackRow>> {
        Ok(self.store.track_to_play(id).await?)
    }

    /// The same of several, by raw ids, in their order; missing ones are skipped.
    pub async fn track_rows(&self, ids: &[i64]) -> Result<Vec<TrackRow>> {
        Ok(self.store.rows_to_play(ids).await?)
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
        let done = discover.materialise(self.store, key, hit, now, None).await?;
        write(self.store, async |tx| tx.play_again(done.copy).await).await?;
        prepare(discover, open_hit(key, hit, now)?.stream, looks_up);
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

    /// The streams among what these tracks play from (files need no preparing, nor what stands in for a stream).
    pub async fn streams_of(&self, tracks: &[Uid<Track>], user: UserId) -> Result<Vec<StreamRef>> {
        let mut out = Vec::new();
        for uid in tracks {
            let Some(id) = Services::new(self.store).ids().live(*uid).await? else { continue };
            if let Some(PlaySource::Stream(s)) = self.source_of(id, Some(user)).await?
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
        user: UserId,
        device: Option<DeviceId>,
        as_it_is: bool,
    ) -> Result<Option<LookUp>> {
        Ok(playback::look_up(self.store, discover, track, user, device, as_it_is).await?)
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

    /// What [`Self::plan_stream`] would play of `track`, for an app that says what it can play.
    pub async fn playing(
        &self,
        discover: &Discover,
        track: Id<Track>,
        user: Option<UserId>,
        wish: StreamWish<'_>,
    ) -> Result<Option<Playing>> {
        Ok(playback::playing(self.store, discover, track, user, wish).await?)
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
        Ok(Mix { algorithm: order.0, seed: order.1, tracks: self.store.rows_to_play(&ids).await? })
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

    /// `track`'s waveform (`transcode::waveform`); of a stream once `kept` has it whole.
    pub async fn waveform(
        &self,
        transcoder: &Transcoder,
        kept: Option<&StreamCache>,
        track: Id<Track>,
        user: UserId,
    ) -> Result<Waveform> {
        let (file, stream) = match self.source_of(track, Some(user)).await? {
            Some(PlaySource::File(file)) => (Some(file), None),
            // The file they hear in the place of the stream, where there is one.
            Some(PlaySource::Stream(s)) => (self.store.others_file(track).await?, Some(s.stream)),
            None => (self.store.only_others_file(track).await?, None),
        };
        let drawn = if let Some(file) = file {
            async {
                let song = SongFile::of(transcoder, &file).await?;
                transcoder.waveform(&song.path, song.key()).await
            }
            .await
        } else if let Some((stream, kept)) = stream.zip(kept) {
            let Some(song) = kept.holds(&stream) else {
                return Ok(Waveform { levels: Vec::new(), coming: kept.may_keep(&stream) });
            };
            // Named by the stream: its file's time is when it was last played.
            let name = stream.to_string();
            transcoder.waveform(&song.path, SourceKey { path: &name, size: 0, mtime_ms: 0 }).await
        } else {
            return Ok(Waveform::default());
        };
        let levels = drawn.unwrap_or_else(|e| {
            warn!(track = track.raw(), error = %e, "no waveform");
            Vec::new()
        });
        Ok(Waveform { levels, coming: false })
    }

    /// `album`'s cover as a file in the art cache, if it has one: the chosen one, the embedded front cover, another
    /// embedded picture, the folder image, then a fetched one (`art`). `size`: a thumbnail's longest edge.
    pub async fn cover(&self, art: &ArtCache, album: Id<Release>, size: Option<u32>) -> Result<Option<PathBuf>> {
        // The address of a cover is given for what its caller may know of, and the picture may lie in another library's
        // files: a guest was shown empty squares for songs only the owner has (2026-12-25).
        Ok(over_all(art::cover(self.store, art, album, size)).await?)
    }

    /// `playlist`'s picture as a file in the art cache: four covers in one (`art::playlist_cover`).
    pub async fn playlist_cover(
        &self,
        art: &ArtCache,
        playlist: Id<Playlist>,
        size: Option<u32>,
    ) -> Result<Option<PathBuf>> {
        Ok(over_all(art::playlist_cover(self.store, art, playlist, size)).await?)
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
/// How loud a song is along its length (`chorus_domain::waveform`).
#[derive(Debug, Default)]
pub struct Waveform {
    /// Empty when there is nothing to draw.
    pub levels: Vec<u8>,
    /// Of a stream that isn't here whole: there will be some once it is.
    pub coming: bool,
}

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
