//! What people bought on Bandcamp, in their own library [G-219] (docs/design/DISCOVERY.md "Bandcamp purchases"). Each
//! person connects their own account. A pass reads the lists that are due; what is on them stands in the library and
//! streams from Bandcamp ([`Purchases::show`]). Those who may add files can have it fetched: the archive Bandcamp sends is
//! unpacked beside the database, and its songs go the way of an upload ([`crate::uploads`]).

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read as _, copy};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chorus_auth::seal::Sealer;
use chorus_domain::id::{RecordingId, UserId};
use chorus_domain::library_file::LibraryFile;
use chorus_domain::retry::RetryClass;
use chorus_domain::stream::BandcampItemUrl;
use chorus_domain::time::UnixMs;
pub use chorus_providers::bandcamp_buys::BandcampBuys;
use chorus_providers::bandcamp_buys::{Bought, Offer, Session};
use chorus_providers::http::ProviderError;
pub use chorus_store::{BandcampAccount, BandcampSale, SaleState};
use chorus_store::{BandcampListed, Store, StoreError};
use tokio::io::AsyncReadExt as _;
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::error::ServiceError;
use crate::scrobble::now;
use crate::services::Services;
use crate::uploads::{Sent, State, UploadError, Uploads};
use crate::whole::Whole;

pub mod full;
pub mod wishes;

const HOUR_MS: i64 = 3_600_000;
/// How often a list is read again.
const LOOK_MS: i64 = 12 * HOUR_MS;
/// Tries of one purchase before its person is told that it failed.
const TRIES: u32 = 6;
/// Bytes handed on at once.
const PIECE: usize = 1024 * 1024;
/// Files and bytes one archive may hold: more is no album.
const FILES: usize = 2_000;
const UNPACKED: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum BandcampError {
    #[error("this isn't Bandcamp's cookie: copy the value of the one that is called identity")]
    NoCookie,
    #[error("connect your Bandcamp account first")]
    NotConnected,
    /// Bandcamp doesn't know the sign-in.
    #[error("{0}")]
    SignedOut(String),
    #[error("{0}")]
    Away(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("the sign-in can't be kept: {0}")]
    Seal(String),
}

impl From<ProviderError> for BandcampError {
    fn from(e: ProviderError) -> Self {
        if e.class == RetryClass::Auth { Self::SignedOut(e.message) } else { Self::Away(e.message) }
    }
}

/// Why a purchase didn't arrive, and whether it is worth another try.
struct Failed {
    why: String,
    passing: bool,
    /// Bandcamp wants no more questions for now, or doesn't know the sign-in any more: nothing else is asked either.
    ends: Option<ProviderError>,
}

impl Failed {
    fn now(why: impl Into<String>) -> Self {
        Self { why: why.into(), passing: true, ends: None }
    }

    fn for_good(why: impl Into<String>) -> Self {
        Self { why: why.into(), passing: false, ends: None }
    }
}

impl From<ProviderError> for Failed {
    fn from(e: ProviderError) -> Self {
        let ends = matches!(e.class, RetryClass::RateLimited { .. } | RetryClass::Auth);
        Self { passing: e.class != RetryClass::Permanent, why: e.message.clone(), ends: ends.then_some(e) }
    }
}

impl From<StoreError> for Failed {
    fn from(e: StoreError) -> Self {
        Self::now(e.to_string())
    }
}

impl From<UploadError> for Failed {
    fn from(e: UploadError) -> Self {
        // No room, or a library that can't be written to now.
        Self::now(e.to_string())
    }
}

impl From<std::io::Error> for Failed {
    fn from(e: std::io::Error) -> Self {
        Self::now(format!("the download can't be kept: {e}"))
    }
}

/// The service. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Purchases(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    store: Store,
    uploads: Uploads,
    shop: BandcampBuys,
    sealer: Sealer,
    /// Where archives lie while they are unpacked.
    spool: PathBuf,
    /// Wakes the pass.
    wake: Arc<Notify>,
    /// Wakes what puts purchases into libraries.
    listed: Arc<Notify>,
    lists: wishes::Kept,
    /// One reading of somebody's lists at a time.
    reading: crate::disk_cache::Turns,
}

fn sealed_as(user: UserId) -> String {
    format!("bandcamp:{}", user.raw())
}

impl Purchases {
    pub fn new(store: Store, uploads: Uploads, shop: BandcampBuys, sealer: Sealer, spool: PathBuf) -> Self {
        let (wake, listed, lists) = (Arc::default(), Arc::default(), wishes::Kept::default());
        let reading = crate::disk_cache::Turns::default();
        Self(Arc::new(Inner { store, uploads, shop, sealer, spool, wake, listed, lists, reading }))
    }

    /// Connect somebody's account with the cookie they pasted; its name there.
    pub async fn connect(&self, user: UserId, pasted: &str) -> Result<String, BandcampError> {
        let session = Session::parse(pasted).ok_or(BandcampError::NoCookie)?;
        let fan = self.0.shop.who(&session).await?;
        let sealed = self.0.sealer.seal_server(&sealed_as(user), session.secret());
        let sealed = sealed.map_err(|e| BandcampError::Seal(e.to_string()))?;
        let mut tx = self.0.store.write().await?;
        tx.connect_bandcamp(user, &fan.name, &sealed).await?;
        tx.commit().await?;
        self.forget_lists(user);
        self.0.wake.notify_one();
        Ok(fan.name)
    }

    /// Forget somebody's account. The music stays.
    pub async fn disconnect(&self, user: UserId) -> Result<bool, BandcampError> {
        let mut tx = self.0.store.write().await?;
        let gone = tx.disconnect_bandcamp(user).await?;
        tx.commit().await?;
        Ok(gone)
    }

    /// Whether what is bought from now on comes by itself.
    pub async fn set_automatic(&self, user: UserId, automatic: bool) -> Result<(), BandcampError> {
        let mut tx = self.0.store.write().await?;
        tx.set_bandcamp_automatic(user, automatic).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn of(&self, user: UserId) -> Result<Option<(BandcampAccount, Vec<BandcampSale>)>, BandcampError> {
        let Some(account) = self.0.store.bandcamp_account(user).await? else { return Ok(None) };
        Ok(Some((account, self.0.store.bandcamp_sales(user).await?)))
    }

    /// Fetch these purchases, or all that aren't here; how many wait now.
    pub async fn want(&self, user: UserId, sales: Option<&[String]>) -> Result<u64, BandcampError> {
        if self.0.store.bandcamp_account(user).await?.is_none() {
            return Err(BandcampError::NotConnected);
        }
        let mut tx = self.0.store.write().await?;
        let wanted = tx.want_bandcamp_sales(user, sales).await?;
        tx.commit().await?;
        self.0.wake.notify_one();
        Ok(wanted)
    }

    /// Have what `user` bought among `songs` fetched whole from Bandcamp; the songs left to download elsewhere.
    pub async fn instead(&self, user: UserId, songs: &[RecordingId]) -> Result<Vec<RecordingId>, BandcampError> {
        // Signed out there, nothing would come until the account is connected again.
        if self.0.store.bandcamp_account(user).await?.is_none_or(|a| a.due_at.is_none()) {
            return Ok(songs.to_vec());
        }
        let covered = self.0.store.bandcamp_covers(user, songs).await?;
        if covered.is_empty() {
            return Ok(songs.to_vec());
        }
        let (sales, theirs): (Vec<_>, Vec<_>) = covered.into_iter().unzip();
        self.want(user, Some(&sales)).await?;
        let theirs: HashSet<_> = theirs.into_iter().flatten().collect();
        Ok(songs.iter().copied().filter(|s| !theirs.contains(s)).collect())
    }

    /// Put the next purchase that isn't there into its person's library, to stream from Bandcamp; `false`: none waits.
    pub async fn show(&self, whole: &Whole<'_>, now: UnixMs) -> Result<bool, StoreError> {
        let Some(sale) = self.0.store.bandcamp_to_show(now).await? else { return Ok(false) };
        let owned = match BandcampItemUrl::parse(&sale.shown_at) {
            Ok(page) => {
                let own = whole.own(&page, sale.user, now);
                Box::pin(Services::new(&self.0.store).as_seen_by(sale.user, own)).await.and_then(|r| r)
            }
            Err(_) => Err(ServiceError::NotFound("page")),
        };
        let (album, again) = match owned {
            Ok(album) => (album, None),
            Err(e) => {
                warn!(stage = "bandcamp", user = sale.user.raw(), tries = sale.tries, "a purchase can't be shown: {e}");
                let wait = HOUR_MS << sale.tries.min(5);
                (None, (sale.tries + 1 < TRIES).then_some(UnixMs(now.0 + wait)))
            }
        };
        let mut tx = self.0.store.write().await?;
        tx.bandcamp_shown(&sale, album, again).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Notified when somebody's list was read.
    pub fn listed(&self) -> Arc<Notify> {
        self.0.listed.clone()
    }

    /// Notified when somebody wants something.
    pub fn wake(&self) -> Arc<Notify> {
        self.0.wake.clone()
    }

    /// Read the lists that are due and fetch what waits.
    pub async fn pass(&self) -> Result<(), StoreError> {
        for account in self.0.store.bandcamp_due(now()).await? {
            let user = account.user;
            if let Err(e) = self.serve(&account).await {
                warn!(stage = "bandcamp", user = user.raw(), "somebody's purchases can't be read: {}", e.message);
                let again = (e.class != RetryClass::Auth).then(|| later(&e, HOUR_MS));
                let mut tx = self.0.store.write().await?;
                tx.bandcamp_failed(user, &e.message, again).await?;
                tx.commit().await?;
            }
        }
        Ok(())
    }

    fn session(&self, account: &BandcampAccount) -> Result<Session, ProviderError> {
        let secret = self.0.sealer.open_server(&sealed_as(account.user), &account.sealed);
        secret
            .ok()
            .and_then(|s| Session::parse(s.expose()))
            .ok_or_else(|| ProviderError::auth("the sign-in can't be read any more: connect the account again"))
    }

    /// The files of one purchase, unpacked; each folder goes with its guard.
    async fn unpacked(&self, user: UserId, sale: &str) -> Result<Vec<(tempfile::TempDir, Vec<Unpacked>)>, Failed> {
        // Signed out or asked for patience: `pass` says when there is more to be had.
        let account = self.0.store.bandcamp_account(user).await?.filter(|a| a.failure.is_none());
        let account = account.ok_or_else(|| Failed::now("Bandcamp can't be asked now"))?;
        let session = self.session(&account)?;
        let fan = self.0.shop.who(&session).await?;
        let bought = self.0.shop.bought(&session, &fan).await?;
        let bought = bought.iter().find(|b| b.key == sale);
        let bought = bought.ok_or_else(|| Failed::for_good("Bandcamp doesn't list it any more"))?;
        tokio::fs::create_dir_all(&self.0.spool).await?;
        let mut all = Vec::new();
        for offer in self.0.shop.offers(&session, bought).await? {
            let work = tempfile::Builder::new().prefix("bandcamp-").tempdir_in(&self.0.spool)?;
            let files = self.fetched(&session, &offer, work.path()).await?;
            all.push((work, files));
        }
        Ok(all)
    }

    async fn serve(&self, account: &BandcampAccount) -> Result<(), ProviderError> {
        let ours = |e: StoreError| ProviderError::transient(e.to_string());
        let session = self.session(account)?;
        let fan = self.0.shop.who(&session).await?;
        let bought = self.0.shop.bought(&session, &fan).await?;
        let listed: Vec<_> = bought.iter().map(listed).collect();
        let mut tx = self.0.store.write().await.map_err(ours)?;
        tx.put_bandcamp_sales(account.user, &listed, UnixMs(now().0 + LOOK_MS)).await.map_err(ours)?;
        tx.commit().await.map_err(ours)?;
        self.0.listed.notify_one();
        for sale in self.0.store.bandcamp_waiting(account.user, now()).await.map_err(ours)? {
            let ended = match bought.iter().find(|b| b.key == sale.listed.sale) {
                Some(bought) => self.bring(account.user, &session, bought).await,
                None => Err(Failed::for_good("Bandcamp doesn't list it any more")),
            };
            if let Err(Failed { ends: Some(e), .. }) = ended {
                // It still waits. The account says why.
                return Err(e);
            }
            let failed = ended.err();
            // An hour, then two, four …
            let wait = HOUR_MS << sale.attempts.min(5);
            let again = failed.as_ref().filter(|f| f.passing && sale.attempts + 1 < TRIES);
            let again = again.map(|_| UnixMs(now().0 + wait));
            let why = failed.map(|f| f.why);
            let mut tx = self.0.store.write().await.map_err(ours)?;
            tx.bandcamp_fetched(account.user, &sale.listed.sale, why.as_deref(), again).await.map_err(ours)?;
            tx.commit().await.map_err(ours)?;
        }
        Ok(())
    }

    /// Bring one purchase into the library of `user`.
    async fn bring(&self, user: UserId, session: &Session, bought: &Bought) -> Result<(), Failed> {
        let offers = self.0.shop.offers(session, bought).await?;
        if offers.is_empty() {
            return Err(Failed::now("Bandcamp offers no music file of it: it may not be out yet"));
        }
        tokio::fs::create_dir_all(&self.0.spool).await?;
        for offer in offers {
            // It goes with everything in it, however this ends.
            let work = tempfile::Builder::new().prefix("bandcamp-").tempdir_in(&self.0.spool)?;
            let songs = self.fetched(session, &offer, work.path()).await?;
            let seen = Services::new(&self.0.store).as_seen_by(user, self.hand_on(user, songs)).await;
            let added = seen.map_err(|e| Failed::now(e.to_string()))??;
            info!(stage = "bandcamp", album = %offer.title, artist = %offer.artist, added, "a purchase is in the library");
        }
        Ok(())
    }

    /// The files of an offer, in `work`: each song, with what lies beside it after it.
    async fn fetched(&self, session: &Session, offer: &Offer, work: &Path) -> Result<Vec<Unpacked>, Failed> {
        let file = work.join("download");
        self.0.shop.fetch(session, offer, &file).await?;
        let name = format!("{} - {}", offer.artist, offer.title);
        let work = work.to_owned();
        let unpacked = tokio::task::spawn_blocking(move || unpack(&file, &work, &name)).await;
        unpacked.map_err(|e| Failed::now(e.to_string()))?
    }

    /// Hand the files on as uploads of `user`; how many songs are new.
    async fn hand_on(&self, user: UserId, files: Vec<Unpacked>) -> Result<usize, UploadError> {
        let (mut added, mut song) = (0, None);
        for file in files {
            if !file.song && song.is_none() {
                continue;
            }
            let sent = Sent { name: file.name, size: file.size, beside: song.filter(|_| !file.song) };
            let mut reached = self.0.uploads.begin(user, &sent).await?;
            let mut from = tokio::fs::File::open(&file.at).await.map_err(|e| unread(&e))?;
            while reached.at < file.size {
                let mut piece = Vec::with_capacity(PIECE);
                (&mut from).take(PIECE as u64).read_to_end(&mut piece).await.map_err(|e| unread(&e))?;
                if piece.is_empty() {
                    return Err(unread(&std::io::ErrorKind::UnexpectedEof.into()));
                }
                reached = self.0.uploads.take(user, reached.id, reached.at, piece).await?;
            }
            if file.song {
                song = Some(reached.id);
                added += usize::from(reached.state == State::Added);
            }
        }
        Ok(added)
    }
}

fn unread(e: &std::io::Error) -> UploadError {
    UploadError::Refused(format!("the download can't be read: {e}"))
}

fn listed(b: &Bought) -> BandcampListed {
    BandcampListed {
        sale: b.key.clone(),
        artist: b.artist.clone(),
        title: b.title.clone(),
        shown_at: b.shown_at.as_ref().map(|u| u.as_str().to_owned()),
    }
}

/// When a service that failed so is asked again.
fn later(e: &ProviderError, wait: i64) -> UnixMs {
    let soonest = UnixMs(now().0 + wait);
    match e.class {
        RetryClass::RateLimited { until } => until.max(soonest),
        _ => soonest,
    }
}

/// A file of a purchase, unpacked.
struct Unpacked {
    /// What it is called there.
    name: String,
    at: PathBuf,
    size: u64,
    song: bool,
}

/// The songs in `file`, an archive or one song, unpacked into `work`. Their cover and other words follow the first one.
fn unpack(file: &Path, work: &Path, name: &str) -> Result<Vec<Unpacked>, Failed> {
    let mut head = [0; 4];
    let long = File::open(file)?.read(&mut head)?;
    if head.get(..long) != Some(b"PK\x03\x04") {
        let ending = if head == *b"fLaC" { "flac" } else { "mp3" };
        let size = file.metadata()?.len();
        return Ok(vec![Unpacked { name: format!("{name}.{ending}"), at: file.to_owned(), size, song: true }]);
    }
    let broken = |e: zip::result::ZipError| Failed::now(format!("Bandcamp's archive can't be read: {e}"));
    let mut archive = zip::ZipArchive::new(File::open(file)?).map_err(broken)?;
    if archive.len() > FILES {
        return Err(Failed::for_good("the archive holds too many files"));
    }
    let (mut songs, mut beside, mut room) = (Vec::new(), Vec::new(), UNPACKED);
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(broken)?;
        let name = entry.name().map_err(broken)?.into_owned();
        let song = matches!(LibraryFile::of_path(Path::new(&name)), Some(LibraryFile::Audio));
        let cover = ["jpg", "jpeg", "png"]
            .iter()
            .any(|e| Path::new(&name).extension().is_some_and(|x| x.eq_ignore_ascii_case(e)));
        if entry.is_dir() || !(song || cover) {
            continue;
        }
        // Its own name never becomes a path here.
        let at = work.join(format!("{i}"));
        let size = copy(&mut entry.by_ref().take(room), &mut File::create_new(&at)?)?;
        room -= size;
        if room == 0 {
            return Err(Failed::for_good("the archive is too large"));
        }
        if size > 0 {
            let to = if song { &mut songs } else { &mut beside };
            to.push(Unpacked { name, at, size, song });
        }
    }
    if songs.is_empty() {
        return Err(Failed::for_good("there is no music in it"));
    }
    songs.splice(1..1, beside);
    Ok(songs)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn archive(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let mut zip = zip::ZipWriter::new(File::create_new(dir.path().join("download")).unwrap());
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        dir
    }

    fn unpacked(dir: &tempfile::TempDir) -> Result<Vec<(String, u64)>, String> {
        let files = unpack(&dir.path().join("download"), dir.path(), "A Band - Album").map_err(|e| e.why)?;
        assert!(files.iter().all(|f| f.at.parent() == Some(dir.path())), "nothing leaves its folder");
        Ok(files.into_iter().map(|f| (f.name, f.size)).collect())
    }

    #[test]
    fn an_albums_songs_come_with_their_cover() {
        let dir = archive(&[
            ("cover.jpg", b"picture"),
            ("A Band - Album - 01 One.flac", b"fLaC one"),
            ("../../02 Two.flac", b"fLaC two!"),
            ("Read me.pdf", b"no music"),
        ]);
        let found = unpacked(&dir).unwrap();
        let expected = [("A Band - Album - 01 One.flac", 8), ("cover.jpg", 7), ("../../02 Two.flac", 9)];
        assert_eq!(found, expected.map(|(n, s)| (n.to_owned(), s)));
        assert_eq!(unpacked(&archive(&[("a.pdf", b"x")])).unwrap_err(), "there is no music in it");
    }

    #[test]
    fn one_song_comes_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("download"), b"fLaC a song").unwrap();
        assert_eq!(unpacked(&dir).unwrap(), [("A Band - Album.flac".to_owned(), 11)]);
    }
}
