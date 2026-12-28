//! Playback delivery: for a track and a client's wishes (format, bitrate cap, start offset),
//! decide what bytes to send. One implementation for every adapter (OpenSubsonic `stream`, the
//! native `/stream` URLs), so a rule changed here changes everywhere. A copy that is a provider's
//! stream (G-007) is fetched through this server by the same rules.
//!
//! The result is HTTP-free ([`Planned`]); the optional `http` feature adds
//! [`http::respond`], the shared conversion to an axum response (Range on files, chunked bodies on
//! live transcodes), so adapters don't each keep a copy of it.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use chorus_domain::audio::{AudioClass, Codec};
use chorus_domain::catalog::HiddenRows;
use chorus_domain::copy_rule::Network;
use chorus_domain::entity::{self, Track};
use chorus_domain::id::{DeviceId, Id, UserId};
use chorus_domain::quality::{Quality, StreamFormat};
use chorus_domain::stream::{ProviderId, StreamRef, VideoId};
use chorus_domain::stream_match::Aliases;
use chorus_domain::time::DurationMs;
use chorus_providers::stream::budget;
use chorus_store::{CopyRow, PlaySource, PlayableFile, PlayableStream, Store, StoreError};
use thiserror::Error;
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::bandcamp::full::{Full, Play};
use crate::discover::identify::add_library_names;
use crate::discover::{
    ByteRange, Cause, Discover, FetchError, Kept, LookUpClient, Resolved, StreamAudio, StreamError, Transport, stand_in,
};
use crate::downloads::is_as_long;
use crate::song_file::SongFile;
use crate::stream_status::Watch;
use crate::transcode::{
    Delivery, Fed, Profile, Source, SourceKey, TranscodeError, TranscodeStream, Transcoder, already, decide, requested,
};

/// What delivery works with besides the store: ffmpeg and its cache, and the stream providers.
#[derive(Debug, Clone, Copy)]
pub struct Media<'a> {
    pub transcoder: &'a Transcoder,
    pub discover: &'a Discover,
}

/// What the client asked for.
#[derive(Debug, Clone, Copy, Default)]
pub struct StreamWish<'a> {
    /// `opus`, `ogg`, `mp3`, `raw`, or anything else (ignored).
    pub format: Option<&'a str>,
    pub max_kbps: Option<u32>,
    /// Start this many seconds in (only honoured for transcodes; files use HTTP Range).
    pub offset_secs: Option<u32>,
    /// Always the untouched original (Subsonic `download`).
    pub original_only: bool,
    /// The network the client is on: which of the user's copy rules apply (COPY-RULES.md).
    pub network: Network,
    /// Which preset of the listener's stream quality applies (`Any`: Wi-Fi's). Usually
    /// `network`; Subsonic apps don't say theirs and get the mobile preset (owner, session 010).
    pub preset_network: Network,
    /// The device asking, whose stream quality override applies (a signed URL from a browser
    /// session has none).
    pub device: Option<DeviceId>,
    /// The song is asked for from its first byte, so it may still come from another service: later parts have to be
    /// of the recording that began.
    pub at_start: bool,
}

impl StreamWish<'_> {
    /// Whether the request names its own delivery (then the quality setting stays out). Many
    /// Subsonic apps always send `maxBitRate=0` ("no limit") or a format chorus doesn't know:
    /// neither says anything, so the listener's preset still applies.
    fn says_how(&self) -> bool {
        self.original_only || requested(self.format).is_some() || self.max_kbps.is_some_and(|k| k > 0)
    }
}

/// What to send. A provider's stream carries its place on the board
/// ([`crate::stream_status::Board`]), which it leaves when its body ends or is dropped.
#[derive(Debug)]
pub enum Planned {
    /// A file on disk (the original, or a finished transcode), served with Range support.
    /// `content_type` overrides the guess from the extension (transcodes).
    File { path: PathBuf, content_type: Option<&'static str> },
    /// A live transcode, in chunks.
    Live { rx: mpsc::Receiver<Result<Vec<u8>, std::io::Error>>, content_type: &'static str, watch: Option<Watch> },
    /// A provider's stream, passed on as it is, with Range support. Boxed: the large one.
    Remote(Box<StreamAudio>, Option<Watch>),
}

impl Planned {
    /// Give the body its place on the board; a file is sent at once, so it needs none.
    fn on_board(mut self, place: Option<Watch>) -> Self {
        match &mut self {
            Self::File { .. } => {}
            Self::Live { watch, .. } | Self::Remote(_, watch) => *watch = place,
        }
        self
    }
}

#[derive(Debug, Error)]
pub enum PlaybackError {
    #[error("no playable file for this track")]
    NotFound,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Transcode(#[from] TranscodeError),
    /// The provider can't give the stream now.
    #[error(transparent)]
    Stream(#[from] StreamError),
    /// The server that has the audio doesn't answer: nobody's refusal, so nobody else is asked.
    #[error("{0}'s file server doesn't answer: {1}")]
    NoAnswer(ProviderId, String),
}

/// Why a stream did not open. A refusal is the provider's, and another service may have the song.
fn unopened(provider: ProviderId, e: FetchError) -> PlaybackError {
    match e {
        FetchError::Resolve(e) => PlaybackError::Stream(e),
        FetchError::Refused(status) if status.is_client_error() => {
            PlaybackError::Stream(StreamError::Unavailable(provider, format!("it refused the stream ({status})")))
        }
        e => {
            let why = chorus_providers::http::clip(&crate::transcode::hide_urls(&e.to_string()));
            PlaybackError::NoAnswer(provider, why)
        }
    }
}

/// Asked again sooner than this, a provider that just failed would say the same.
const FAILED_FOR: Duration = Duration::from_secs(30);

impl PlaybackError {
    /// What the player shows: whose trouble it is, the service's, the way to it, or chorus's own.
    pub fn said(&self) -> String {
        match self {
            // What still plays is all that can be done about it.
            Self::Stream(e) if budget::keeps_out(e) => {
                format!("{}. Songs that are files on the server still play", e.said())
            }
            Self::Stream(e) => e.said(),
            Self::NoAnswer(provider, why) => match Cause::of(why) {
                Cause::Unknown => Cause::NoAnswer.says(*provider),
                cause => cause.says(*provider),
            },
            Self::Transcode(_) => "chorus couldn't convert this song; the server's log says why".to_owned(),
            Self::NotFound | Self::Store(_) => self.to_string(),
        }
    }

    /// The song can't be had now but may be later: when to ask again. `None`: asking again won't help.
    pub fn again_after(&self) -> Option<Duration> {
        let e = match self {
            Self::Stream(e) => e,
            Self::NoAnswer(..) => return Some(FAILED_FOR),
            Self::NotFound | Self::Store(_) | Self::Transcode(_) => return None,
        };
        match e {
            StreamError::CircuitOpen(_, until, _) => {
                let wait = until.0.saturating_sub(chorus_providers::http::now().0);
                Some(Duration::from_millis(u64::try_from(wait).unwrap_or(0)).max(Duration::from_secs(1)))
            }
            StreamError::Unavailable(..)
            | StreamError::Timeout(_)
            | StreamError::Broken(..)
            | StreamError::Busy(..) => Some(FAILED_FOR),
            StreamError::NotFound
            | StreamError::Withheld(..)
            | StreamError::Unsupported(..)
            | StreamError::BadRequest(_) => None,
        }
    }
}

/// Plan the delivery of `track` (see the module docs): its best copy.
pub async fn plan(
    store: &Store,
    media: Media<'_>,
    track: Id<Track>,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let Some(source) = store.best_source(track, user, wish.network).await? else {
        return only_elsewhere(store, media, track, user, wish).await;
    };
    if let (PlaySource::Stream(s), Some(user), Some(full)) = (&source, user, media.discover.full_sound())
        && let Some(full) = full.of(Play { user, device: wish.device, track }, &s.stream, wish.at_start).await?
    {
        return in_full(store, media, full, user, wish).await;
    }
    if let (PlaySource::Stream(s), Some(user)) = (&source, user)
        && let Some(file) = store.others_file(track).await?
        && let Some(planned) = instead(store, media, (track, file), s, user, wish).await?
    {
        return Ok(planned);
    }
    send(store, media, track, &source, user, wish).await
}

/// A file that stands in for a stream is sent like this where the stream would go as it is.
const AS_A_STREAM: Profile = Profile { format: StreamFormat::Opus, kbps: StreamFormat::Opus.default_kbps() };

/// `file`, which the person has no part in, in the place of the stream `s` of the song. It sounds while it is made:
/// what a provider sends is a whole file, which a person would wait for.
async fn instead(
    store: &Store,
    media: Media<'_>,
    (track, file): (Id<Track>, PlayableFile),
    s: &PlayableStream,
    user: UserId,
    wish: StreamWish<'_>,
) -> Result<Option<Planned>, PlaybackError> {
    // Said to be coming, as a stream is, until it can be sent.
    let _coming = media.discover.streams_board().watch(Some(user), track);
    let delivery = choose(s.codec, s.bitrate_kbps, &wish, preset(store, Some(user), &wish).await?);
    let profile = if let Delivery::Transcode(p) = delivery { p } else { AS_A_STREAM };
    let made = converted(media, &file, profile, wish.offset_secs).await;
    // A disk that is away, a file ffmpeg can't read: the song still streams.
    Ok(made.inspect_err(|e| warn!(error = %e, "a file can't stand in for its stream")).ok())
}

/// `track` where nothing but another library's file plays it: somebody loves or lists the song, and no stream of it is
/// known. Its file plays as a stream would, and a file that can't be read is a song nothing plays, which tells nobody of it.
async fn only_elsewhere(
    store: &Store,
    media: Media<'_>,
    track: Id<Track>,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let file = store.only_others_file(track).await?.ok_or(PlaybackError::NotFound)?;
    let _coming = media.discover.streams_board().watch(user, track);
    let profile = as_streamed(store, user, &wish).await?;
    converted(media, &file, profile, wish.offset_secs).await.map_err(|e| {
        warn!(track = track.raw(), error = %e, "the only file of a song, another library's, can't be played");
        PlaybackError::NotFound
    })
}

/// How the file of a song that has no stream yet is sent in the place of one.
async fn as_streamed(store: &Store, user: Option<UserId>, wish: &StreamWish<'_>) -> Result<Profile, StoreError> {
    let delivery = choose(Codec::Opus, None, wish, preset(store, user, wish).await?);
    Ok(if let Delivery::Transcode(p) = delivery { p } else { AS_A_STREAM })
}

async fn converted(
    media: Media<'_>,
    file: &PlayableFile,
    profile: Profile,
    offset_secs: Option<u32>,
) -> Result<Planned, TranscodeError> {
    let song = SongFile::of(media.transcoder, file).await?;
    match made_of(media, &song.path, song.key(), profile, offset_secs).await? {
        Planned::Live { rx, content_type, watch } => {
            Ok(Planned::Live { rx: once_it_sounds(rx).await?, content_type, watch })
        }
        whole => Ok(whole),
    }
}

type Pieces = mpsc::Receiver<Result<Vec<u8>, std::io::Error>>;

/// `rx` once its first piece is there. What ffmpeg can't read ends without one, and something else can still play.
async fn once_it_sounds(mut rx: Pieces) -> Result<Pieces, TranscodeError> {
    let first = match rx.recv().await {
        Some(Ok(piece)) => piece,
        Some(Err(e)) => return Err(TranscodeError::Remux(e.to_string())),
        None => return Err(TranscodeError::Remux("nothing came of it".to_owned())),
    };
    let (tx, out) = mpsc::channel(16);
    tokio::spawn(async move {
        let mut next = Some(Ok(first));
        while let Some(piece) = next {
            if tx.send(piece).await.is_err() {
                return;
            }
            next = rx.recv().await;
        }
    });
    Ok(out)
}

/// Deliver what plays for `track`, its place on the board noted.
async fn send(
    store: &Store,
    media: Media<'_>,
    track: Id<Track>,
    source: &PlaySource,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let watch = matches!(source, PlaySource::Stream(_)).then(|| media.discover.streams_board().watch(user, track));
    let result = match source {
        PlaySource::File(_) => deliver(store, media, source, user, wish, None).await,
        PlaySource::Stream(s) => deliver_somehow(store, media, track, s, user, wish, watch.as_ref()).await,
    };
    if let (Some(w), Err(e)) = (&watch, &result) {
        w.fail(&e.said());
    }
    result.map(|planned| planned.on_board(watch))
}

/// A bought song from its file here, sent as any of the listener's files is.
async fn in_full(
    store: &Store,
    media: Media<'_>,
    full: Full,
    user: UserId,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let delivery = choose(full.codec, full.kbps, &wish, preset(store, Some(user), &wish).await?);
    let name = full.kept.path.to_string_lossy().into_owned();
    let key = SourceKey { path: &name, size: 0, mtime_ms: 0 };
    of_file(media, full.kept, key, delivery, wish.offset_secs).await
}

/// What an app may fetch by itself (docs/design/CLIENT-LOOKUPS.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookUp {
    /// A video to ask YouTube for, and how.
    Video { video: VideoId, clients: Vec<LookUpClient> },
    /// Where Bandcamp keeps the sound: it answers whoever has the address.
    Sound(String),
}

/// What `user`'s app may get by itself when `track` plays. `None` where the server does better: a
/// file or a kept stream plays, the listener's quality wants a transcode, or no light client works. `as_it_is`: the quality is no reason, because the app takes the
/// stream as it comes. Whether this server may ask the provider now doesn't matter: the app asks from its own address.
pub async fn look_up(
    store: &Store,
    discover: &Discover,
    track: Id<Track>,
    user: UserId,
    device: Option<DeviceId>,
    as_it_is: bool,
) -> Result<Option<LookUp>, StoreError> {
    let Some(PlaySource::Stream(s)) = store.best_source(track, Some(user), Network::Any).await? else {
        return Ok(None);
    };
    if discover.kept(&s.stream).is_some() {
        return Ok(None);
    }
    if let Some(full) = discover.full_sound()
        && full.of(Play { user, device, track }, &s.stream, true).await?.is_some()
    {
        return Ok(None);
    }
    if !matches!(s.stream.provider(), ProviderId::YtMusic | ProviderId::YouTube | ProviderId::Bandcamp) {
        return Ok(None);
    }
    let preset = store.stream_quality(user, device).await?.on(Network::Any);
    let wish = StreamWish { device, ..StreamWish::default() };
    if !as_it_is && !matches!(choose(s.codec, s.bitrate_kbps, &wish, Some(preset)), Delivery::Original) {
        return Ok(None);
    }
    let Some(video) = s.stream.video() else {
        let Ok(audio) = discover.audio(&s.stream).await else { return Ok(None) };
        note_length(store, &s.stream, audio.resolved()).await?;
        return Ok(Some(LookUp::Sound(audio.resolved().url.clone())));
    };
    let clients = discover.look_up_clients(&s.stream);
    Ok((!clients.is_empty()).then(|| LookUp::Video { video: video.clone(), clients }))
}

/// A song of Bandcamp's gets its length when it first plays: no search or wishlist there tells it, and players showed 0:00.
async fn note_length(store: &Store, stream: &StreamRef, sent: &Resolved) -> Result<(), StoreError> {
    match sent.duration_ms.filter(|_| sent.mirror.is_none()) {
        Some(ms) => store.note_stream_length(stream, DurationMs(ms)).await,
        None => Ok(()),
    }
}

/// What plays for a track, and how the listener wants it: what an app's own abilities are held against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    pub codec: Codec,
    /// The file's extension, or what the service sends.
    pub container: String,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub channels: Option<u32>,
    /// The transcode a plain request gets, by the listener's stream quality; `None`: the original.
    pub quality: Option<(StreamFormat, u32)>,
}

impl Playing {
    /// The most a transcode of it is worth: a lossy song holds no more than it has.
    pub fn worth_kbps(&self) -> Option<u32> {
        self.bitrate_kbps.filter(|_| self.codec.class() == AudioClass::Lossy)
    }
}

/// What [`plan`] would play of `track` with the same `user` and `wish`.
pub async fn playing(
    store: &Store,
    discover: &Discover,
    track: Id<Track>,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Option<Playing>, StoreError> {
    let Some(source) = store.best_source(track, user, wish.network).await? else {
        // Another library's file alone plays it ([`only_elsewhere`]): it is told of as the stream it is to them.
        if store.only_others_file(track).await?.is_none() {
            return Ok(None);
        }
        let sent = as_streamed(store, user, &wish).await?;
        return Ok(Some(Playing {
            codec: Codec::Opus,
            container: ProviderId::YtMusic.container().to_owned(),
            bitrate_kbps: None,
            sample_rate: None,
            bit_depth: None,
            channels: None,
            quality: Some((sent.format, sent.kbps)),
        }));
    };
    let full = match (&source, user, discover.full_sound()) {
        (PlaySource::Stream(s), Some(user), Some(full)) => {
            full.would_play(Play { user, device: wish.device, track }, &s.stream).await?
        }
        _ => None,
    };
    let sent = full.as_ref().map_or((source.codec(), source.bitrate_kbps()), |f| (f.codec, f.kbps));
    let (codec, bitrate_kbps) = sent;
    let preset = preset(store, user, &wish).await?;
    let quality = match choose(codec, bitrate_kbps, &wish, preset) {
        Delivery::Original => None,
        Delivery::Transcode(p) => Some((p.format, p.kbps)),
    };
    let is_part = matches!(&source, PlaySource::File(f) if f.part.is_some());
    let container = match &source {
        PlaySource::File(_) if is_part => "flac".to_owned(),
        PlaySource::File(f) => f.at.abs().extension().unwrap_or_default().to_string_lossy().into_owned(),
        PlaySource::Stream(s) => {
            let here = full.as_ref().and_then(|f| f.kept.path.extension()).map(|e| e.to_string_lossy().into_owned());
            here.unwrap_or_else(|| s.stream.provider().container().to_owned())
        }
    };
    let copies = match store.track(track).await? {
        Some(t) => store.recording_copies(t.recording, HiddenRows::Include, user).await?,
        None => Vec::new(),
    };
    let as_sent = |c: &CopyRow| c.codec == codec && c.bitrate_kbps == bitrate_kbps;
    let same = copies.into_iter().filter(|c| if is_part { c.segment.is_some() } else { as_sent(c) });
    let copy = same.max_by_key(|c| c.choice.plays);
    let of = |read: fn(&CopyRow) -> Option<u32>| copy.as_ref().and_then(read);
    Ok(Some(Playing {
        codec,
        container,
        bitrate_kbps,
        sample_rate: of(|c| c.sample_rate),
        bit_depth: of(|c| c.bit_depth),
        channels: of(|c| c.channels),
        quality,
    }))
}

/// A provider's stream, or another service's row of the same song when this one is refused.
async fn deliver_somehow(
    store: &Store,
    media: Media<'_>,
    track: Id<Track>,
    stream: &PlayableStream,
    user: Option<UserId>,
    wish: StreamWish<'_>,
    watch: Option<&Watch>,
) -> Result<Planned, PlaybackError> {
    let by = async |other: StreamRef| {
        let codec = other.provider().usual_codec();
        let source = PlaySource::Stream(PlayableStream { stream: other, codec, bitrate_kbps: None });
        deliver(store, media, &source, user, wish, watch).await
    };
    if let Some(other) = media.discover.stand_in(&stream.stream) {
        match by(other).await {
            // It played a while ago and doesn't now: the stream itself is tried again.
            Err(PlaybackError::Stream(e)) if stand_in::helps(&e) => media.discover.forget_stand_in(&stream.stream),
            done => return done,
        }
    }
    let source = PlaySource::Stream(stream.clone());
    let mut own = Box::pin(deliver(store, media, &source, user, wish, watch));
    let mut search = Box::pin(elsewhere(store, media, track, &stream.stream));
    let (done, found) = match sooner(own.as_mut(), search.as_mut(), wish.at_start).await {
        Ok(done) => (done, None),
        Err(found) => {
            if let Some((other, duration_ms)) = found? {
                if let Ok(planned) = by(other.clone()).await {
                    info!(slow = %stream.stream, by = %other, "another service plays the song sooner");
                    return Ok(planned);
                }
                media.discover.stand_in_failed(&stream.stream, duration_ms);
            }
            (own.await, Some(None))
        }
    };
    let refused = match done {
        Err(PlaybackError::Stream(e)) if stand_in::helps(&e) => e,
        done => return done,
    };
    let found = match found {
        Some(found) => found,
        None => search.await?,
    };
    let Some((other, duration_ms)) = found else { return Err(refused.into()) };
    info!(refused = %stream.stream, by = %other, why = %refused, "another service plays the song");
    by(other).await.map_err(|_| {
        media.discover.stand_in_failed(&stream.stream, duration_ms);
        // The first refusal says more than the second service's.
        refused.into()
    })
}

/// What `own` came to; `Err`: what `search` found, which was there sooner.
async fn sooner<T, F>(
    mut own: Pin<&mut impl Future<Output = T>>,
    search: Pin<&mut impl Future<Output = F>>,
    at_start: bool,
) -> Result<T, F> {
    tokio::select! {
        biased;
        done = &mut own => return Ok(done),
        () = tokio::time::sleep(OTHERS_AFTER), if at_start => {}
    }
    tokio::select! {
        biased;
        done = own => Ok(done),
        found = search => Err(found),
    }
}

/// A song that begins waits this long for its own service alone. Then the others are asked beside it, and whoever has
/// it first plays: a refusal, a site that hangs and a search one after another took a dozen seconds (2026-12-26).
const OTHERS_AFTER: Duration = Duration::from_secs(3);

/// Another service's row of the song that plays from `stream`, and how long the song is.
async fn elsewhere(
    store: &Store,
    media: Media<'_>,
    track: Id<Track>,
    stream: &StreamRef,
) -> Result<Option<(StreamRef, Option<u64>)>, StoreError> {
    let Some(song) = store.track(track).await? else { return Ok(None) };
    let isrc = store.isrc_of(song.recording).await?;
    let mut names = Aliases::default();
    add_library_names(store, &song.artist, &mut names).await?;
    let wanted =
        stand_in::Song { title: &song.title, artist: &song.artist, duration_ms: song.duration_ms, isrc: isrc.as_ref() };
    let found = media.discover.find_stand_in(stream, wanted, &names).await;
    Ok(found.map(|other| (other, song.duration_ms)))
}

/// Plan the delivery of one chosen copy (the format selector), with the same wishes and rules.
pub async fn plan_copy(
    store: &Store,
    media: Media<'_>,
    copy: Id<entity::Copy>,
    user: Option<UserId>,
    wish: StreamWish<'_>,
) -> Result<Planned, PlaybackError> {
    let file = store.copy_source(copy).await?.ok_or(PlaybackError::NotFound)?;
    deliver(store, media, &file, user, wish, None).await
}

/// The listener's stream quality for this request; `None`: nobody listens, or it says how itself.
async fn preset(store: &Store, user: Option<UserId>, wish: &StreamWish<'_>) -> Result<Option<Quality>, StoreError> {
    Ok(match user {
        Some(u) if !wish.says_how() => Some(store.stream_quality(u, wish.device).await?.on(wish.preset_network)),
        _ => None,
    })
}

/// The original or a transcode of `source`: as the request says, else as the listener's stream
/// quality says for the network (the device's override, else the person's setting).
async fn deliver(
    store: &Store,
    media: Media<'_>,
    source: &PlaySource,
    user: Option<UserId>,
    wish: StreamWish<'_>,
    watch: Option<&Watch>,
) -> Result<Planned, PlaybackError> {
    let preset = preset(store, user, &wish).await?;
    match (source, choose(source.codec(), source.bitrate_kbps(), &wish, preset)) {
        (PlaySource::File(file), delivery) => {
            let song = SongFile::of(media.transcoder, file).await?;
            match delivery {
                Delivery::Original => Ok(Planned::File { path: song.path, content_type: song.content_type }),
                Delivery::Transcode(p) => Ok(made_of(media, &song.path, song.key(), p, wish.offset_secs).await?),
            }
        }
        (PlaySource::Stream(s), delivery) => {
            deliver_stream(store, media, &s.stream, delivery, wish.offset_secs, watch).await
        }
    }
}

/// `file` made into `profile`, from `offset_secs` if given.
async fn made_of(
    media: Media<'_>,
    file: &Path,
    key: SourceKey<'_>,
    profile: Profile,
    offset_secs: Option<u32>,
) -> Result<Planned, TranscodeError> {
    let opened = match under_way(media, key, profile, offset_secs).await {
        Some(there) => there,
        None => media.transcoder.open(Source::File(file), key, profile, offset_secs)?,
    };
    Ok(transcoded(opened, profile))
}

/// See [`Transcoder::under_way`]; one that starts further on is nobody else's.
async fn under_way(
    media: Media<'_>,
    key: SourceKey<'_>,
    profile: Profile,
    offset_secs: Option<u32>,
) -> Option<TranscodeStream> {
    if offset_secs.is_some_and(|s| s > 0) { None } else { media.transcoder.under_way(key, profile).await }
}

fn transcoded(opened: TranscodeStream, profile: Profile) -> Planned {
    let content_type = profile.format.content_type();
    match opened {
        TranscodeStream::Cached(path) => Planned::File { path, content_type: Some(content_type) },
        TranscodeStream::Live(rx) => Planned::Live { rx, content_type, watch: None },
    }
}

/// A provider's stream: passed on, made one file (HLS), or transcoded. The server reads it itself for all of them
/// ([`crate::discover::RemoteAudio`]), so a transcode survives an expired address or a cut as well as the
/// original does. What the caches already have needs no provider.
async fn deliver_stream(
    store: &Store,
    media: Media<'_>,
    stream: &StreamRef,
    delivery: Delivery,
    offset_secs: Option<u32>,
    watch: Option<&Watch>,
) -> Result<Planned, PlaybackError> {
    // A stream's content doesn't change under its id: the id is the whole key.
    let name = stream.to_string();
    let key = SourceKey { path: &name, size: 0, mtime_ms: 0 };
    if let Delivery::Transcode(p) = delivery
        && let Some(there) = under_way(media, key, p, offset_secs).await
    {
        return Ok(transcoded(there, p));
    }
    let one_file = |path: PathBuf| Kept { path, content_type: "audio/mp4" };
    if let Some(here) = media.transcoder.remuxed(key).map(one_file).or_else(|| media.discover.kept(stream)) {
        return of_file(media, here, key, delivery, offset_secs).await;
    }
    let mut audio = media.discover.audio(stream).await?;
    if let Some(w) = watch {
        w.fetching(None);
    }
    let sent = audio.resolved();
    if let (Some(site), Some(is)) = (&sent.mirror, sent.duration_ms)
        && let Some(said) = store.stream_length(stream).await?.filter(|said| !is_as_long(is, said.0))
    {
        warn!(%stream, %site, is, said = said.0, "an Invidious site gave audio of another length");
        audio.forget();
        let why = format!("the audio is {} s long instead of {} s", is / 1000, said.0 / 1000);
        return Err(StreamError::Unavailable(stream.provider(), why).into());
    }
    crate::metadata::words::song_page_says_soon(store, stream, sent);
    note_length(store, stream, sent).await?;
    if let Some(codec) = sent.codec.as_deref().and_then(Codec::of_stream) {
        store.note_stream_quality(stream, codec, sent.bitrate_kbps).await?;
    }
    if audio.resolved().transport != Transport::File {
        let whole = one_file(in_one_file(media, &mut audio, key).await?);
        return of_file(media, whole, key, delivery, offset_secs).await;
    }
    let provider = stream.provider();
    match delivery {
        Delivery::Original => {
            audio.begin().await.map_err(|e| unopened(provider, e))?;
            Ok(Planned::Remote(Box::new(audio), None))
        }
        Delivery::Transcode(p) => {
            let whole = audio.open(ByteRange::WHOLE).await.map_err(|e| unopened(provider, e))?;
            let fed = Fed { bytes: whole.end.map(|e| e.saturating_sub(whole.start)), body: whole.body };
            Ok(transcoded(media.transcoder.open_fed(fed, key, p, offset_secs)?, p))
        }
    }
}

/// A stream that is here whole, as it is or made into what is wanted.
async fn of_file(
    media: Media<'_>,
    kept: Kept,
    key: SourceKey<'_>,
    delivery: Delivery,
    offset_secs: Option<u32>,
) -> Result<Planned, PlaybackError> {
    Ok(match delivery {
        Delivery::Original => Planned::File { path: kept.path, content_type: Some(kept.content_type) },
        Delivery::Transcode(p) => made_of(media, &kept.path, key, p, offset_secs).await?,
    })
}

/// A stream in pieces (HLS), made one file by ffmpeg, which reads the address itself. An address that has expired is
/// resolved once more.
async fn in_one_file(media: Media<'_>, audio: &mut StreamAudio, key: SourceKey<'_>) -> Result<PathBuf, PlaybackError> {
    let mut renewed = false;
    loop {
        audio.wait_available().await;
        let source = Source::Url { url: &audio.resolved().url, headers: &audio.resolved().headers };
        let made = media.transcoder.remux(source, key).await;
        match made {
            Err(TranscodeError::Remux(why)) if is_refusal(&why) => {
                if renewed {
                    let provider = audio.resolved().stream.provider();
                    return Err(StreamError::Unavailable(provider, "it refused the stream".into()).into());
                }
                audio.renew().await?;
                renewed = true;
            }
            done => return Ok(done?),
        }
    }
}

/// Whether ffmpeg says that the address is refused ("HTTP error 403 Forbidden", "Server returned 404 Not Found").
fn is_refusal(said: &str) -> bool {
    ["403", "404", "410"]
        .iter()
        .any(|code| said.contains(&format!("HTTP error {code}")) || said.contains(&format!("Server returned {code}")))
}

/// What to send: the request's own wishes, else the listener's preset (`None`: no listener, or
/// the request said how). Pure, so the precedence is tested without a store or ffmpeg.
fn choose(codec: Codec, kbps: Option<u32>, wish: &StreamWish<'_>, preset: Option<Quality>) -> Delivery {
    match preset {
        _ if wish.original_only => Delivery::Original,
        Some(q) if !wish.says_how() => match q.target() {
            None => Delivery::Original,
            // Already that format at an unknown bitrate: re-encoding would lose quality again for
            // a saving nobody can measure.
            Some((format, _)) if kbps.is_none() && already(format, codec) => Delivery::Original,
            Some((format, max)) => decide(codec, kbps, Some(format.as_str()), Some(max)),
        },
        _ => decide(codec, kbps, wish.format, wish.max_kbps),
    }
}

/// The shared HTTP conversion (feature `http`).
#[cfg(feature = "http")]
pub mod http;
pub mod pieces;

#[cfg(test)]
mod tests {
    use chorus_domain::quality::StreamFormat;

    use super::*;
    use crate::transcode::Profile;

    #[test]
    fn a_service_that_rests_says_for_how_long() {
        let until = chorus_domain::time::UnixMs(chorus_providers::http::now().0 + 90_000);
        let e = PlaybackError::Stream(StreamError::CircuitOpen(ProviderId::YtMusic, until, Cause::Unknown));
        assert_eq!(e.said(), "YouTube Music gives this server nothing right now; try again in 2 min");
        let e = PlaybackError::Stream(StreamError::CircuitOpen(ProviderId::YouTube, until, Cause::Limited));
        assert_eq!(
            e.said(),
            "YouTube refuses this server, which asked it too often; chorus asks it again in 2 min. Songs that are \
             files on the server still play"
        );
        assert_eq!(PlaybackError::NotFound.said(), "no playable file for this track");
    }

    fn wish(format: Option<&str>, max_kbps: Option<u32>) -> StreamWish<'_> {
        StreamWish {
            format,
            max_kbps,
            offset_secs: None,
            original_only: false,
            network: Network::Any,
            preset_network: Network::Any,
            device: None,
            at_start: false,
        }
    }

    fn opus(kbps: u32) -> Delivery {
        Delivery::Transcode(Profile::new(StreamFormat::Opus, kbps))
    }

    /// Owner, session 009: the request's own wishes win; otherwise the listener's preset.
    #[test]
    fn the_preset_applies_unless_the_request_says_how() {
        let flac = (Codec::Flac, Some(900));
        let choose = |w: &StreamWish<'_>, q| choose(flac.0, flac.1, w, q);
        assert_eq!(choose(&wish(None, None), Some(Quality::Normal)), opus(128));
        assert_eq!(choose(&wish(None, None), Some(Quality::Original)), Delivery::Original);
        assert_eq!(choose(&wish(None, None), None), Delivery::Original, "no listener: as asked (nothing)");
        // Saying nothing, Subsonic style: the preset still applies.
        assert_eq!(choose(&wish(None, Some(0)), Some(Quality::Low)), opus(64));
        assert_eq!(choose(&wish(Some("mp4"), None), Some(Quality::Low)), opus(64));
        // Saying how: the preset stays out.
        assert_eq!(choose(&wish(Some("raw"), None), Some(Quality::Low)), Delivery::Original);
        assert_eq!(choose(&wish(None, Some(192)), Some(Quality::Low)), opus(192));
        let download = StreamWish { original_only: true, ..wish(None, None) };
        assert_eq!(choose(&download, Some(Quality::Low)), Delivery::Original);
    }

    #[test]
    fn a_small_enough_source_is_sent_as_it_is() {
        // An Opus file at 96 kbps under the 128 preset: no transcode.
        assert_eq!(choose(Codec::Opus, Some(96), &wish(None, None), Some(Quality::Normal)), Delivery::Original);
        assert_eq!(choose(Codec::Opus, Some(160), &wish(None, None), Some(Quality::Normal)), opus(128));
        assert_eq!(choose(Codec::Opus, None, &wish(None, None), Some(Quality::Normal)), Delivery::Original);
        assert_eq!(choose(Codec::Flac, None, &wish(None, None), Some(Quality::Normal)), opus(128));
    }

    #[test]
    fn only_a_refused_address_is_renewed() {
        for said in ["[https @ 0x1] HTTP error 403 Forbidden", "<url> Server returned 404 Not Found"] {
            assert!(is_refusal(said), "{said}");
        }
        for said in ["Connection timed out", "HTTP error 503 Service Unavailable", "403 packets were lost"] {
            assert!(!is_refusal(said), "{said}");
        }
    }

    /// Another service's row stood in for a stream that was refused for a minute, and was taken down since.
    #[tokio::test]
    async fn a_stand_in_that_stops_playing_gives_the_place_back() {
        use std::sync::Arc;

        use chorus_domain::stream::{ProviderId, RemoteRef, TrackKind};
        use chorus_providers::stream::canned::Canned;

        let (store, dir) = chorus_store::testutil::store().await;
        let youtube = Canned::ytmusic(&[("4IJI6soiQhI", "Karma Police", "Radiohead", 264)]);
        let mut cloud = Canned { id: ProviderId::SoundCloud, ..youtube.clone() };
        let by = StreamRef::parse(ProviderId::SoundCloud, "12345").unwrap();
        cloud.rows[0].target = RemoteRef::Track { stream: by.clone(), kind: TrackKind::Song };
        let youtube = youtube.playing("http://127.0.0.1:9/song".into(), "webm", Vec::new());
        let discover = Discover::new(vec![Arc::new(youtube), Arc::new(cloud)], None);
        let transcoder = Transcoder::new("ffmpeg", dir.path().join("transcodes"), 0).unwrap();
        let stream = StreamRef::parse(ProviderId::YtMusic, "4IJI6soiQhI").unwrap();
        let song =
            stand_in::Song { title: "Karma Police", artist: "Radiohead", duration_ms: Some(264_000), isrc: None };
        assert_eq!(discover.find_stand_in(&stream, song, &Aliases::default()).await, Some(by));

        let media = Media { transcoder: &transcoder, discover: &discover };
        let own = PlayableStream { stream: stream.clone(), codec: Codec::Opus, bitrate_kbps: None };
        let raw = wish(Some("raw"), None);
        let got = deliver_somehow(&store, media, Id::from_raw(1), &own, None, raw, None).await.unwrap();
        let Planned::Remote(audio, _) = got else { panic!("{got:?}") };
        assert_eq!(audio.resolved().stream, stream);
        assert_eq!(discover.stand_in(&stream), None);
    }
}
