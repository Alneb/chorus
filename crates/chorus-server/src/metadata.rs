//! The metadata brain, wired: its sources, the background release matching and gathering of
//! texts and pictures, and `chorusd metadata …` (METADATA.md §6.4, §9; COVER-ART.md).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use chorus_api::ports::DiscogsPages;
use chorus_domain::entity::Artist;
use chorus_domain::id::Mbid;
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_domain::settings::ServerSettings;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::{RecordRef, Source};
use chorus_metadata::picture::{Picture, PictureSource};
use chorus_metadata_sources::acoustid::{self, AcoustId};
use chorus_metadata_sources::catalogue::{Catalogue, CataloguePictures};
use chorus_metadata_sources::coverart::{self, CoverArtArchive};
use chorus_metadata_sources::discogs::{self, Discogs};
use chorus_metadata_sources::fanart::{self, Fanart};
use chorus_metadata_sources::listenbrainz::{self, SimilarArtists};
use chorus_metadata_sources::music_map::MapFile;
use chorus_metadata_sources::musicbrainz::MusicBrainz;
use chorus_metadata_sources::song_map::SongFile;
use chorus_metadata_sources::web;
use chorus_metadata_sources::wikidata::{Sites, Wikidata};
use chorus_providers::listenbrainz::{DEFAULT_BASE_URL, ListenBrainz};
use chorus_providers::stream::BoxFuture;
use chorus_services::Services;
use chorus_services::around::PopularSongs;
use chorus_services::art::ArtCache;
use chorus_services::background::{Failure, Job};
use chorus_services::hearing::Ears;
use chorus_services::metadata::pictures::AnyPictures;
use chorus_services::metadata::{AnySource, Metadata};
use chorus_store::Store;
use tokio::sync::{Notify, watch};
use tracing::warn;

use crate::musicbrainz::MusicBrainzArgs;

/// Releases asked about per pass: about two minutes at one request a second.
const PER_PASS: u32 = 50;
/// Files without tags asked about per pass: a few requests each.
const UNTAGGED_PER_PASS: usize = 25;
/// Covers, portraits and articles asked for per pass.
const GATHERED_PER_PASS: u32 = 200;
/// Songs linked to the catalogue per pass.
const SONGS_PER_PASS: u32 = 5_000;
/// Artists asked about by their pages per pass: a handful of requests.
const ARTISTS_PER_PASS: u32 = 100;

/// `chorusd metadata …`.
#[derive(Debug, clap::Subcommand)]
pub enum MetadataCmd {
    /// Match the library's releases with MusicBrainz now (one request a second; stop and run again
    /// freely). `chorusd serve` does the same in the background.
    Match {
        /// Stop after this many releases.
        #[arg(long, default_value_t = u32::MAX)]
        limit: u32,
    },
    /// Link the library's songs to the Spotify catalogue file (`--catalogue`).
    LinkCatalogue,
    /// Fetch the missing covers, artists' portraits and texts now, from the sources that are on
    /// (`--cover-art-archive`, `--fanart-key-file`, `--wikidata`). `chorusd serve` does the same in
    /// the background.
    Gather {
        /// The server's art cache, where pictures are kept (default: `art-cache/` next to the
        /// database).
        #[arg(long, env = "CHORUS_ART_CACHE")]
        art_cache: Option<PathBuf>,
    },
    /// What each source knows: claims, links, kept records.
    Stats,
}

/// The name a map of music is found by in the catalogue's folder.
const MAP_NAME: &str = "music-map.db";
/// The name a song file is found by, beside the map of music or in the catalogue's folder.
const SONGS_NAME: &str = "song-map.db";

/// The sources' flags besides MusicBrainz's.
#[derive(Debug, Clone, clap::Args)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches of the command line")]
pub struct SourceArgs {
    /// The Spotify catalogue file prepared by docs/scripts/catalogue-prepare.py (read only; off
    /// without it, and off with a warning when the file can't be opened).
    #[arg(long, global = true, env = "CHORUS_CATALOGUE")]
    pub catalogue: Option<PathBuf>,
    /// The map of music prepared by docs/scripts/music-map.py: who is played by the same people, for radios and
    /// suggested artists (read only). Unless set, `music-map.db` in the catalogue file's folder, when there is one at the start. Without a map a
    /// radio goes by what the sources say of the library's own artists.
    #[arg(long, global = true, env = "CHORUS_MUSIC_MAP")]
    pub music_map: Option<PathBuf>,
    /// The song file prepared by docs/scripts/song-map.py: which songs the same people play, for songs to try that need
    /// no ListenBrainz account (read only). Unless set, `song-map.db` beside the map of music or the catalogue file, when
    /// there is one at the start.
    #[arg(long, global = true, env = "CHORUS_SONG_MAP")]
    pub song_map: Option<PathBuf>,
    /// Fetch covers from the Cover Art Archive for albums with none in their files or folder, for new releases and
    /// for suggestions. On by default (owner, 2026-12-25), and a setting of the web app (`cover_lookup`);
    /// `--cover-art-archive false` turns it off whatever that says. It sends those albums' MusicBrainz ids out.
    #[arg(
        long,
        global = true,
        env = "CHORUS_COVER_ART_ARCHIVE",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub cover_art_archive: bool,
    /// Fetch artists' biographies, albums' descriptions (Wikipedia) and portraits (Wikimedia
    /// Commons). On by default (owner, 2026-12-13); `--wikidata false` turns it off. It sends the ids of
    /// the Wikidata items MusicBrainz names and, for an artist MusicBrainz doesn't name yet, the
    /// artist's name and up to three of their album titles, to Wikimedia.
    #[arg(
        long,
        global = true,
        env = "CHORUS_WIKIDATA",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub wikidata: bool,
    /// Ask ListenBrainz which artists are similar, for related artists and suggestions, for the best-known songs
    /// of an artist a Subsonic app asks about, and once a day for
    /// the list of everything that came out, for the new releases of artists people here like. On by default
    /// (owner, 2026-12-13); `--similar-artists false` turns it off. It sends ListenBrainz the MusicBrainz
    /// ids of the library's artists and of artists played here at least five times, one id a request: no
    /// user names, listens, counts, times or tokens. With a Last.fm API account, Last.fm is asked about the same
    /// artists, by name where it doesn't know the id.
    #[arg(
        long,
        global = true,
        env = "CHORUS_SIMILAR_ARTISTS",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub similar_artists: bool,
    /// Wikipedia languages for the texts, the preferred first.
    #[arg(long, global = true, env = "CHORUS_INFO_LANGUAGES", value_delimiter = ',', default_value = "en")]
    pub info_languages: Vec<String>,
    /// File holding a fanart.tv API key: artists' portraits are then fetched from it, before
    /// Wikidata's. Off without it.
    #[arg(long, global = true, env = "CHORUS_FANART_KEY_FILE")]
    pub fanart_key_file: Option<PathBuf>,
    /// File holding the Discogs token of the server's owner: a person can then look albums and
    /// artists up there. Shown as it is asked for; only the link is kept. Off without it.
    #[arg(long, global = true, env = "CHORUS_DISCOGS_TOKEN_FILE")]
    pub discogs_token_file: Option<PathBuf>,
    /// File holding an AcoustID application key: a person can then ask which recording a song
    /// sounds like (needs `--fpcalc`). Off without it.
    #[arg(long, global = true, env = "CHORUS_ACOUSTID_KEY_FILE")]
    pub acoustid_key_file: Option<PathBuf>,
    /// File holding an AcoustID user key: the service asks for one too from 2027-01-01.
    #[arg(long, global = true, env = "CHORUS_ACOUSTID_USER_KEY_FILE", requires = "acoustid_key_file")]
    pub acoustid_user_key_file: Option<PathBuf>,
    /// Ask AcoustID and Discogs, where their keys are set, about files without tags too, by itself in the
    /// background: AcoustID gets such a file's fingerprint, Discogs the artist and album its folders name. Off by
    /// default: the two are asked only when a person asks.
    #[arg(
        long,
        global = true,
        env = "CHORUS_IDENTIFY_UNTAGGED",
        default_value_t = false,
        num_args = 0..=1,
        default_missing_value = "true",
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    pub identify_untagged: bool,
}

impl SourceArgs {
    /// Every source that is on, with identification by sound, for a running server.
    pub async fn all(
        &self,
        store: &Store,
        musicbrainz: Option<Arc<MusicBrainz>>,
        agent: &str,
        (art, settings): (&ArtCache, &watch::Sender<ServerSettings>),
        ears: &Ears,
    ) -> anyhow::Result<Metadata> {
        let pictures = (art.clone(), settings.subscribe());
        self.identifying(sources(store, musicbrainz, self, agent, Some(pictures)).await?, agent, ears)
    }

    /// Identification by sound, when AcoustID's key is given.
    pub fn identifying(&self, metadata: Metadata, agent: &str, ears: &Ears) -> anyhow::Result<Metadata> {
        let Some(path) = &self.acoustid_key_file else { return Ok(metadata) };
        if !ears.fingerprints() {
            warn!("an AcoustID key is set but no --fpcalc: songs can't be identified by their sound");
            return Ok(metadata);
        }
        let key = crate::read_secret(path)?;
        let user = self.acoustid_user_key_file.as_deref().map(crate::read_secret).transpose()?;
        let client = AcoustId::new(acoustid::DEFAULT_BASE_URL, key, user, agent, acoustid::INTERVAL)?;
        Ok(metadata.with_identifier(ears.clone(), Arc::new(client)))
    }

    /// Discogs, with its token.
    fn discogs(&self, agent: &str) -> anyhow::Result<Option<Discogs>> {
        let Some(path) = &self.discogs_token_file else { return Ok(None) };
        let token = crate::read_secret(path)?;
        Ok(Some(Discogs::new(discogs::DEFAULT_BASE_URL, &token, agent, discogs::INTERVAL)?))
    }

    /// The best-known songs apps ask about, and the monthly reading of Discogs' public file (the setting
    /// `people_lookup` turns it on).
    pub fn beside(
        &self,
        store: &Store,
        agent: &str,
        (tops_asked, settings): (&Arc<Notify>, watch::Receiver<ServerSettings>),
    ) -> anyhow::Result<Vec<Job>> {
        let monthly = discogs::monthly::Monthly::new(
            discogs::monthly::DEFAULT_URL,
            agent,
            discogs::monthly::Patience::default(),
        )?;
        let mut jobs = vec![crate::discogs::crediting(store.clone(), monthly, settings)];
        jobs.extend(best_known(self, store, tops_asked)?);
        Ok(jobs)
    }

    /// `discover`, with two music shops to ask for the covers of suggestions that have none: on and off with the archive.
    pub fn with_shops(
        &self,
        discover: chorus_services::discover::Discover,
    ) -> anyhow::Result<chorus_services::discover::Discover> {
        use chorus_providers::shops::{APPLE, DEEZER, MIN_INTERVAL, Shops};
        if self.cover_art_archive {
            discover.ask_shops(Shops::new(DEEZER, APPLE, MIN_INTERVAL)?);
        }
        Ok(discover)
    }

    /// Discogs' pages, for a person who reads them.
    pub fn discogs_pages(&self, agent: &str) -> anyhow::Result<Option<Arc<dyn DiscogsPages>>> {
        Ok(self.discogs(agent)?.map(|d| -> Arc<dyn DiscogsPages> { Arc::new(crate::discogs::Pages(d)) }))
    }

    /// The map's file: the one that is set, else the one that lies beside the catalogue.
    fn map_path(&self) -> Option<PathBuf> {
        let beside = || self.catalogue.as_deref().map(|c| c.with_file_name(MAP_NAME)).filter(|p| p.is_file());
        self.music_map.clone().or_else(beside)
    }

    /// The map of music. One that can't be opened (moved, its disk unmounted) leaves the rest running.
    pub async fn map(&self) -> Option<chorus_services::radio::Map> {
        let path = self.map_path()?;
        match MapFile::open(&path).await {
            Ok(map) => Some(Arc::new(map)),
            Err(e) => {
                warn!(path = %path.display(), error = %e, "the music map can't be opened: running without it");
                None
            }
        }
    }

    /// The song file: the one that is set, else the one that lies beside the map or the catalogue.
    fn songs_path(&self) -> Option<PathBuf> {
        let beside = [self.map_path(), self.catalogue.clone()].into_iter().flatten();
        let mut beside = beside.map(|p| p.with_file_name(SONGS_NAME)).filter(|p| p.is_file());
        self.song_map.clone().or_else(|| beside.next())
    }

    /// The song file. One that can't be opened leaves the rest running.
    pub async fn songs(&self) -> Option<chorus_services::songs_to_try::Songs> {
        let path = self.songs_path()?;
        match SongFile::open(&path).await {
            Ok(songs) => Some(Arc::new(songs)),
            Err(e) => {
                warn!(path = %path.display(), error = %e, "the song file can't be opened: running without it");
                None
            }
        }
    }

    fn wikidata(&self, agent: &str) -> anyhow::Result<Option<Arc<Wikidata>>> {
        if !self.wikidata {
            return Ok(None);
        }
        let w = Wikidata::new(Sites::default(), &self.info_languages, agent, web::INTERVAL)?;
        Ok(Some(Arc::new(w)))
    }

    /// The picture sources, an artist's preferred first.
    fn pictures(
        &self,
        agent: &str,
        wikidata: Option<Arc<Wikidata>>,
        catalogue: Option<Catalogue>,
        settings: watch::Receiver<ServerSettings>,
    ) -> anyhow::Result<Vec<Arc<dyn AnyPictures>>> {
        let mut on: Vec<Arc<dyn AnyPictures>> = Vec::new();
        if self.cover_art_archive {
            let archive = CoverArtArchive::new(coverart::DEFAULT_BASE_URL, agent, web::INTERVAL)?;
            on.push(Arc::new(WhileOn { pictures: archive, settings }));
        }
        if let Some(path) = &self.fanart_key_file {
            let key = crate::read_secret(path)?;
            on.push(Arc::new(Fanart::new(fanart::DEFAULT_BASE_URL, key, agent, web::INTERVAL)?));
        }
        if let Some(w) = wikidata {
            on.push(w);
        }
        // Last: each source says what it has pictures of, so the catalogue answers for its own
        // albums and artists, and for the others only after the archive and Wikidata had none.
        if let Some(file) = catalogue.filter(Catalogue::has_images) {
            on.push(Arc::new(CataloguePictures::new(file, agent, web::INTERVAL)?));
        }
        Ok(on)
    }
}

/// The archive's covers, while the setting says so: an admin turns them on and off without a restart. While they
/// are off it has nothing, so no "none" is remembered.
struct WhileOn<S> {
    pictures: S,
    settings: watch::Receiver<ServerSettings>,
}

impl<S: PictureSource> PictureSource for WhileOn<S> {
    fn source(&self) -> Source {
        self.pictures.source()
    }
    fn pictures(&self, reference: &RecordRef) -> bool {
        self.settings.borrow().cover_lookup && self.pictures.pictures(reference)
    }
    async fn front(&self, reference: &RecordRef) -> Result<Option<Picture>, SourceError> {
        self.pictures.front(reference).await
    }
}

/// The sources that are on. A catalogue file or key that can't be read stops the start: it was
/// asked for. `agent` is the User-Agent of the services that ask for a contact; without `art`,
/// nothing can be kept, so no picture source is wired.
pub async fn sources(
    store: &Store,
    musicbrainz: Option<Arc<MusicBrainz>>,
    args: &SourceArgs,
    agent: &str,
    art: Option<(ArtCache, watch::Receiver<ServerSettings>)>,
) -> anyhow::Result<Metadata> {
    let mut on: Vec<Arc<dyn AnySource>> = Vec::new();
    if let Some(mb) = musicbrainz {
        on.push(mb);
    }
    // Optional: a catalogue that can't be opened (moved, its disk unmounted) leaves the rest running.
    let mut catalogue = None;
    if let Some(path) = &args.catalogue {
        match Catalogue::open(path).await {
            Ok(file) => {
                catalogue = Some(file.clone());
                on.push(Arc::new(file));
            }
            Err(e) => warn!(path = %path.display(), error = %e, "the catalogue can't be opened: running without it"),
        }
    }
    let wikidata = args.wikidata(agent)?;
    if let Some(w) = &wikidata {
        on.push(w.clone());
    }
    if args.similar_artists {
        on.push(Arc::new(SimilarArtists::new(listenbrainz::DEFAULT_BASE_URL, agent, listenbrainz::INTERVAL)?));
    }
    if let Some(d) = args.discogs(agent)? {
        on.push(Arc::new(d));
    }
    let metadata = Metadata::new(store.clone(), on).asking_about_untagged(args.identify_untagged);
    Ok(match art {
        Some((art, settings)) => metadata.with_pictures(art, args.pictures(agent, wikidata, catalogue, settings)?),
        None => metadata,
    })
}

/// Fetch texts and pictures in the background.
pub fn gathering(metadata: Metadata, every: Duration) -> Job {
    Job::new("artist and album information", every, move || {
        let metadata = metadata.clone();
        async move { Ok(metadata.gather_pass(GATHERED_PER_PASS).await?.is_full(GATHERED_PER_PASS)) }
    })
    .when_due()
}

/// Find the library's neighbours in the background: similar artists, those sharing songs in the catalogue, and whom
/// Last.fm's listeners play (each nothing while its sources are off).
pub fn relating(metadata: Metadata, every: Duration) -> Job {
    Job::new("neighbouring artists", every, move || {
        let metadata = metadata.clone();
        async move {
            let similar = metadata.neighbours_pass(PER_PASS).await;
            let shared = metadata.shared_songs_pass(PER_PASS).await;
            let liked = metadata.liked_pass(PER_PASS).await;
            // All were tried: one failing is no reason to skip the others.
            let passes = [similar?, shared?, liked?];
            Ok(passes.iter().any(|p| p.is_full(PER_PASS)))
        }
    })
    .when_due()
}

/// Tell who the artists without a MusicBrainz id are, by the map of music (local reads). None without a map.
pub fn naming(store: Store, map: Option<chorus_services::radio::Map>, every: Duration) -> Option<Job> {
    let map = map?;
    let job = Job::new("artists by the map of music", every, move || {
        let (store, map) = (store.clone(), map.clone());
        async move {
            chorus_services::metadata::by_map::identify_artists(&store, &*map).await?;
            Ok(false)
        }
    });
    Some(job)
}

/// Ask ListenBrainz for the best-known songs of artists that apps ask about and the map doesn't know [G-248].
/// None while ListenBrainz isn't asked about artists.
fn best_known(args: &SourceArgs, store: &Store, asked: &Arc<Notify>) -> anyhow::Result<Option<Job>> {
    if !args.similar_artists {
        return Ok(None);
    }
    let store = store.clone();
    let listenbrainz = Arc::new(TopSongs(ListenBrainz::new(DEFAULT_BASE_URL, Secret::new(String::new()))?));
    let pass = move || {
        let (store, listenbrainz) = (store.clone(), listenbrainz.clone());
        async move { Services::new(&store).recommend().answer_tops(&*listenbrainz, PER_PASS).await }
    };
    Ok(Some(Job::new("best-known songs", TOPS_EVERY, pass).woken_by(asked.clone())))
}

/// How soon a failed question about best-known songs is asked again.
const TOPS_EVERY: Duration = Duration::from_secs(3 * 3600);
/// More songs than an app shows of an artist: some aren't in the library.
const TOP_SONGS: usize = 200;

struct TopSongs(ListenBrainz);

impl PopularSongs for TopSongs {
    fn of_artist(&self, artist: Mbid<Artist>) -> BoxFuture<'_, Result<Vec<String>, Failure>> {
        Box::pin(async move {
            match self.0.top_recordings(&artist.to_string(), TOP_SONGS).await {
                Ok(songs) => Ok(songs.into_iter().map(|s| s.title).collect()),
                Err(e) if e.class == RetryClass::Permanent => Ok(Vec::new()),
                Err(e) => Err(e.into()),
            }
        })
    }
}

/// Read band members, covers, remixes and works from MusicBrainz in the background [G-018] [G-019].
pub fn relations(metadata: Metadata, every: Duration) -> Job {
    Job::new("relations", every, move || {
        let metadata = metadata.clone();
        async move { Ok(metadata.relations_pass(PER_PASS).await?) }
    })
    .when_due()
}

/// Ask the sources beside MusicBrainz for genres in the background [G-330].
pub fn genres(metadata: Metadata, every: Duration) -> Job {
    Job::new("genres", every, move || {
        let metadata = metadata.clone();
        async move { Ok(metadata.genres_pass(PER_PASS).await?) }
    })
    .when_due()
}

/// Link songs to the catalogue file in the background (local reads, whole library in one pass), then the artists that
/// it names to MusicBrainz's (one request for many).
pub fn linking(metadata: Metadata, every: Duration) -> Job {
    Job::new("catalogue links", every, move || {
        let metadata = metadata.clone();
        async move {
            let songs = metadata.link_catalogue(SONGS_PER_PASS).await?;
            let artists = metadata.artists_by_page(ARTISTS_PER_PASS).await?;
            Ok(songs.asked == SONGS_PER_PASS || artists.is_full(ARTISTS_PER_PASS))
        }
    })
}

/// Learn who streamed artists are by their pages at YouTube Music: MusicBrainz is asked about many at once, YouTube not.
pub fn channels(metadata: Metadata, every: Duration) -> Job {
    Job::new("artists by their channels", every, move || {
        let metadata = metadata.clone();
        async move { Ok(metadata.artists_by_channel(ARTISTS_PER_PASS).await?.is_full(ARTISTS_PER_PASS)) }
    })
}

/// Match releases in the background, sharing the resolver's client (and its one request a second).
pub fn matching(metadata: Metadata, every: Duration) -> Job {
    Job::new("release matching", every, move || {
        let metadata = metadata.clone();
        async move {
            let r = metadata.match_pass(Source::MusicBrainz, PER_PASS).await?;
            Ok(r.stopped.is_none() && r.asked + r.artists + r.albums > 0)
        }
    })
    .when_due()
}

/// Number the songs whose place on their album isn't known, from the albums' lists.
pub fn numbering(metadata: Metadata, every: Duration) -> Job {
    Job::new("song numbers", every, move || {
        let metadata = metadata.clone();
        async move {
            let r = metadata.number_pass(PER_PASS).await?;
            Ok(r.stopped.is_none() && r.albums >= PER_PASS)
        }
    })
    .when_due()
}

/// Look for the songs of files without tags; what is found waits in Tidy up for a yes [G-134].
pub fn untagged(metadata: Metadata, every: Duration) -> Job {
    Job::new("files without tags", every, move || {
        let metadata = metadata.clone();
        async move {
            let r = metadata.identify_untagged(UNTAGGED_PER_PASS).await?;
            Ok(r.stopped.is_none() && r.left > 0)
        }
    })
    .when_due()
}

/// `art_dir`: where the art cache is unless the command says otherwise.
pub async fn run(
    store: &Store,
    musicbrainz: &MusicBrainzArgs,
    args: &SourceArgs,
    art_dir: &Path,
    cmd: MetadataCmd,
) -> anyhow::Result<()> {
    let agent = musicbrainz.agent();
    match cmd {
        MetadataCmd::Match { limit } => {
            let client = musicbrainz.client()?;
            anyhow::ensure!(client.is_some(), "MusicBrainz is off (--musicbrainz false)");
            match_all(&sources(store, client, args, &agent, None).await?, limit).await
        }
        MetadataCmd::LinkCatalogue => {
            anyhow::ensure!(args.catalogue.is_some(), "no catalogue file (--catalogue)");
            let r = sources(store, None, args, &agent, None).await?.link_catalogue(u32::MAX).await?;
            println!(
                "{} songs: {} of {} with an ISRC found by it, {} by artist and title, {} by an ISRC a match told, {} doubtful, {} not there",
                r.asked, r.by_isrc, r.with_isrc, r.by_text, r.by_told, r.doubtful, r.none
            );
            Ok(())
        }
        MetadataCmd::Gather { art_cache } => {
            let dir = art_cache.as_deref().unwrap_or(art_dir);
            // Its size is `serve`'s business: nothing is trimmed here.
            let art =
                ArtCache::new(dir, u64::MAX).with_context(|| format!("preparing the art cache {}", dir.display()))?;
            let (_, settings) = watch::channel(store.server_settings().await?);
            gather_all(&sources(store, None, args, &agent, Some((art, settings))).await?).await
        }
        MetadataCmd::Stats => stats(store).await,
    }
}

async fn match_all(metadata: &Metadata, limit: u32) -> anyhow::Result<()> {
    let mut left = limit;
    loop {
        let r = metadata.match_pass(Source::MusicBrainz, PER_PASS.min(left)).await?;
        if let Some(why) = r.stopped {
            println!("stopped early: {why} (run again later)");
            return Ok(());
        }
        left = left.saturating_sub(r.asked);
        if left == 0 || r.asked + r.artists + r.albums == 0 {
            return Ok(());
        }
        println!(
            "{} asked: {} linked ({} with their edition), {} to review, {} unknown; {} artists read",
            r.asked, r.linked, r.editions, r.reviews, r.none, r.artists
        );
    }
}

async fn gather_all(metadata: &Metadata) -> anyhow::Result<()> {
    anyhow::ensure!(
        metadata.gathers(),
        "no source of texts or pictures is on (--cover-art-archive, --wikidata, --fanart-key-file)"
    );
    loop {
        let r = metadata.gather_pass(GATHERED_PER_PASS).await?;
        println!(
            "{} asked: {} articles, {} covers, {} portraits ({} kept pictures were gone)",
            r.asked, r.articles, r.covers, r.portraits, r.lost
        );
        for (source, why) in &r.stopped {
            println!("{source} stopped early: {why} (run again later)");
        }
        if !r.is_full(GATHERED_PER_PASS) {
            return Ok(());
        }
    }
}

async fn stats(store: &Store) -> anyhow::Result<()> {
    for c in store.claim_counts().await? {
        println!("{:<12} {:>9} claims, {} superseded", c.source.as_str(), c.current, c.superseded);
    }
    for c in store.source_counts().await? {
        println!(
            "{:<12} {:>9} linked, {} refused, {} records kept, {} open reviews",
            c.source.as_str(),
            c.linked,
            c.blocked,
            c.records,
            c.reviews
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use chorus_metadata::model::RecordKind;
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Flags {
        #[command(flatten)]
        sources: SourceArgs,
    }

    #[test]
    fn a_map_beside_the_catalogue_is_found_and_one_that_is_set_goes_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let flags = |more: &[&str]| {
            let catalogue = path("songs.db").display().to_string();
            let line = ["chorusd", "--catalogue", catalogue.as_str()].into_iter().chain(more.iter().copied());
            Flags::parse_from(line).sources.map_path()
        };
        assert_eq!(flags(&[]), None, "no map there");
        std::fs::write(path(MAP_NAME), "").unwrap();
        assert_eq!(flags(&[]), Some(path(MAP_NAME)));
        assert_eq!(flags(&["--music-map", "/other.db"]), Some(PathBuf::from("/other.db")));
    }

    #[test]
    fn a_song_file_is_found_beside_the_map() {
        let dir = tempfile::tempdir().unwrap();
        let (map, songs) = (dir.path().join("my-map.db"), dir.path().join(SONGS_NAME));
        let map = map.display().to_string();
        let flags = |more: &[&str]| {
            let line = ["chorusd", "--music-map", map.as_str()].into_iter().chain(more.iter().copied());
            Flags::parse_from(line).sources.songs_path()
        };
        assert_eq!(flags(&[]), None);
        std::fs::write(&songs, "").unwrap();
        assert_eq!(flags(&[]), Some(songs));
        assert_eq!(flags(&["--song-map", "/other.db"]), Some(PathBuf::from("/other.db")));
    }

    #[test]
    fn covers_are_looked_for_unless_an_admin_or_the_flag_says_no() {
        let flags = |more: &[&str]| Flags::parse_from(["chorusd"].iter().chain(more)).sources.cover_art_archive;
        assert!(flags(&[]) && flags(&["--cover-art-archive"]));
        assert!(!flags(&["--cover-art-archive", "false"]));

        let (now, settings) = watch::channel(ServerSettings::default());
        let archive = CoverArtArchive::new(coverart::DEFAULT_BASE_URL, "test", Duration::ZERO).unwrap();
        let covers = WhileOn { pictures: archive, settings };
        let id = "0528eba2-450b-4b15-b647-505fe5b23abb";
        let album = RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, id).unwrap();
        assert!(covers.pictures(&album));
        now.send_modify(|s| s.cover_lookup = false);
        assert!(!covers.pictures(&album), "without a restart");
        now.send_modify(|s| s.cover_lookup = true);
        assert!(covers.pictures(&album));
    }

    #[tokio::test]
    async fn without_a_map_nobody_is_named_by_one() {
        let (store, _dir) = chorus_store::testutil::store().await;
        assert!(naming(store, None, Duration::from_secs(1)).is_none());
    }
}
