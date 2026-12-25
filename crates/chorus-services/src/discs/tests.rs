//! A disc from its drive into the library, with a program that stands in for `cyanrip`.

use lofty::file::TaggedFileExt;
use lofty::tag::{ItemKey, TagExt};

use super::*;
use crate::metadata::fixed::FixedSource;

const DISC: &str = "eewvabDPo.6eQ1Eu7_MlBKi21ww-";
const ID: &str = "11111111-1111-4111-8111-111111111111";
/// The second song has a fault, and nobody's copy is like it.
const LOG: &str = "Track 1 ripped and encoded successfully!\n    Accurip v2:  1E31C82C (accurately ripped, confidence 12)\n\
    Track 2 ripped and encoded successfully!\nRipping errors: 1\n";

fn list(store: &Store) -> DiscList<'_> {
    crate::services::Services::new(store).discs()
}

struct Trial {
    store: Store,
    dir: tempfile::TempDir,
    drive: Drive,
}

impl Trial {
    /// A library, and a drive with a disc of two songs; `None` without ffmpeg, which in CI is a failure.
    async fn new() -> Option<Self> {
        let (store, dir) = chorus_store::testutil::store_with_lib().await;
        let device = dir.path().join("sr1");
        std::fs::create_dir(&device).unwrap();
        let made = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=duration=1", "-c:a", "flac"])
            .arg(device.join("song.flac"))
            .status();
        if made.is_err() {
            assert!(std::env::var_os("CI").is_none(), "CI installs ffmpeg for this test");
            eprintln!("skipped: ffmpeg not installed");
            return None;
        }
        std::fs::write(device.join("info.txt"), format!("Disc tracks:    2\nDiscID:         {DISC}\n")).unwrap();
        std::fs::write(device.join("rip.log"), LOG).unwrap();
        let disc = Some(Disc { seq: 1, songs: 2, data: 0 });
        Some(Self { store, dir, drive: Drive { name: "sr1".into(), device, model: "BU40N".into(), disc } })
    }

    fn copier(&self, knows: bool) -> Copier {
        let songs = [("Untitled", 46_000), ("Archangel", 238_000)];
        let source = FixedSource::release(ID, "Untrue", "Burial", &songs).unwrap();
        let sources: Vec<Arc<dyn crate::metadata::AnySource>> = if knows { vec![Arc::new(source)] } else { Vec::new() };
        let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/cyanrip.sh");
        let scans = Scans::new(self.store.clone());
        let tools = Tools { cyanrip: tool, ffmpeg: "ffmpeg".into(), others: None };
        Copier::at(self.store.clone(), Metadata::new(self.store.clone(), sources), scans, tools, Places::default())
    }

    async fn put_in(&self, copier: &Copier) -> DiscDrive {
        copier.see_to(&self.drive, self.drive.disc.unwrap()).await;
        lock(&copier.0.board)["sr1"].clone()
    }

    fn file(&self, path: &str) -> PathBuf {
        self.dir.path().join("lib").join(path)
    }

    fn asked(&self) -> String {
        std::fs::read_to_string(self.drive.device.join("asked")).unwrap().replace('\n', " ")
    }
}

#[tokio::test]
async fn a_disc_put_in_becomes_an_album() {
    let Some(t) = Trial::new().await else { return };
    let copier = t.copier(true);
    let shown = t.put_in(&copier).await;
    assert_eq!((shown.state, shown.trouble), (DriveState::Copied, None));
    let song = t.file("CDs/Burial/Untrue/02 Archangel.flac");
    let file = crate::downloads::read(&song).unwrap();
    let tag = file.primary_tag().unwrap();
    assert_eq!(tag.get_string(ItemKey::TrackTitle), Some("Archangel"));
    assert_eq!(tag.get_string(ItemKey::MusicBrainzReleaseId), Some(ID));
    assert!(!t.file(".chorus-cd-sr1").exists(), "nothing is left lying about");

    let all = list(&t.store).view(Some(&copier)).await.unwrap();
    let disc = &all.discs[0];
    assert_eq!((disc.state, disc.tracks, disc.verified), (DiscCopyState::Done, 2, 1));
    assert_eq!((disc.damaged.as_slice(), disc.tell_url.as_ref()), (&[2][..], None));

    // Put in once more, it is known and left alone. The drive was measured only once.
    t.put_in(&copier).await;
    assert_eq!(t.asked(), "info offset copy info ");

    // Copied again because somebody asked: into the same files, with the tags they have now.
    let mut mine = tag.clone();
    mine.insert_text(ItemKey::TrackTitle, "Mine".into());
    mine.save_to_path(&song, lofty::config::WriteOptions::default()).unwrap();
    assert!(list(&t.store).again(Some(&copier), disc.id).await.unwrap());
    assert_eq!(t.put_in(&copier).await.state, DriveState::Copied);
    assert_eq!(std::fs::read_dir(song.parent().unwrap()).unwrap().count(), 2);
    let file = crate::downloads::read(&song).unwrap();
    assert_eq!(file.primary_tag().unwrap().get_string(ItemKey::TrackTitle), Some("Mine"));
    assert_eq!(t.asked(), "info offset copy info info copy ");
}

#[tokio::test]
async fn a_disc_nobody_knows_is_copied_too_but_a_game_is_not() {
    let Some(mut t) = Trial::new().await else { return };
    t.drive.disc = Some(Disc { seq: 1, songs: 2, data: 1 });
    assert_eq!(t.put_in(&t.copier(false)).await.state, DriveState::Other);
    assert_eq!(list(&t.store).view(None).await.unwrap().discs, []);

    t.drive.disc = Some(Disc { seq: 2, songs: 2, data: 0 });
    let copier = t.copier(false);
    let shown = t.put_in(&copier).await;
    assert_eq!(shown.state, DriveState::Copied);
    let title = shown.title.unwrap();
    assert!(title.starts_with("Audio CD 2"), "{title}");
    assert!(t.file(&format!("CDs/Unknown Artist/{title}/01 Track 1.flac")).exists());
}

/// A song that can't be read at all doesn't keep the others out, and is told.
#[tokio::test]
async fn a_song_that_cannot_be_read_is_told() {
    let Some(t) = Trial::new().await else { return };
    std::fs::write(t.drive.device.join("rip.log"), "Track 1 ripped and encoded successfully!\n").unwrap();
    let shown = t.put_in(&t.copier(true)).await;
    assert_eq!((shown.state, shown.trouble.as_deref()), (DriveState::Failed, Some("1 song can't be read")));
    assert!(t.file("CDs/Burial/Untrue/01 Untitled.flac").exists());
    let disc = list(&t.store).view(None).await.unwrap().discs.remove(0);
    assert_eq!((disc.state, disc.trouble.as_deref()), (DiscCopyState::Failed, Some("1 song can't be read")));
}

#[test]
fn how_much_is_copied_goes_over_the_whole_disc() {
    assert_eq!([percent(1, 0, 4), percent(2, 50, 4), percent(4, 100, 4), percent(9, 100, 4)], [0, 37, 100, 100]);
}

/// A disc in a computer's own drive has the names MusicBrainz gives it, as soon as it knows them.
#[tokio::test]
async fn a_disc_nobody_knew_gets_its_names_later() {
    let (store, _dir) = chorus_store::testutil::store_with_lib().await;
    let track = |start| chorus_wire::discs::DiscContentsTrack { start, audio: true };
    let disc = DiscContents { first: 1, tracks: vec![track(0), track(3450)], end: 21_300 };
    let title = async |disc: &LookedAt| store.track(disc.songs[1].1).await.unwrap().unwrap().title;

    let before = list(&store).look(None, &disc).await.unwrap();
    assert_eq!((title(&before).await.as_str(), before.tell_url.is_some()), ("Track 2", true));
    let source = FixedSource::release(ID, "Untrue", "Burial", &[("Untitled", 46_000), ("Archangel", 238_000)]).unwrap();
    let knows = Metadata::new(store.clone(), vec![Arc::new(source)]);
    let now = list(&store).look(Some(&knows), &disc).await.unwrap();
    assert_eq!((title(&now).await.as_str(), now.tell_url.as_ref()), ("Archangel", None));
    assert_eq!(now.songs.len(), 2);
    assert_eq!(list(&store).look(None, &disc).await.unwrap(), now, "nobody needs to be asked again");
}

/// Two short songs in somebody's drive, which reads `off` samples too early.
struct Theirs {
    disc: DiscContents,
    sound: Vec<u8>,
    off: usize,
}

const SONGS: [(u32, u32); 2] = [(0, 460), (460, 480)];
const MARGIN: usize = chorus_wire::discs::MARGIN as usize;
const SECTOR: usize = chorus_wire::discs::SECTOR;

impl Theirs {
    fn new(off: usize) -> Self {
        let track = |(start, _)| chorus_wire::discs::DiscContentsTrack { start, audio: true };
        let disc = DiscContents { first: 1, tracks: SONGS.map(track).to_vec(), end: 940 };
        // Noise, the same each time: no two places are alike.
        let mut next = 1_u32;
        let noise = std::iter::repeat_with(|| {
            next = next.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            next.to_be_bytes()[0]
        });
        let edge = || std::iter::repeat_n(0, MARGIN * SECTOR);
        let sound = edge().chain(noise.take(940 * SECTOR)).chain(edge()).collect();
        Self { disc, sound, off }
    }

    /// A song as it is on the disc.
    fn song(&self, at: usize) -> &[u8] {
        let (from, count) = (SONGS[at].0 as usize + MARGIN, SONGS[at].1 as usize);
        &self.sound[from * SECTOR..(from + count) * SECTOR]
    }

    /// The same with its margins, as the drive reads it.
    fn read(&self, at: usize) -> Vec<u8> {
        let (from, count) = (SONGS[at].0 as usize * SECTOR, (SONGS[at].1 as usize + 2 * MARGIN) * SECTOR);
        let early = self.off * 4;
        let mut read = vec![0; early.saturating_sub(from)];
        read.extend(&self.sound[from.saturating_sub(early)..from + count - early]);
        read
    }

    async fn send(&self, copier: &Copier, id: i64, at: usize) -> Result<SaidOfSong, UploadError> {
        let (sound, half) = (self.read(at), 200 * SECTOR);
        let track = u32::try_from(at + 1).unwrap();
        let piece = |from: u32, sound: &[u8]| Piece { track, from, errors: 0, sound: sound.to_vec() };
        assert_eq!(copier.hear(id, piece(0, &sound[..half])).await?, SaidOfSong::More);
        copier.hear(id, piece(200, &sound[half..])).await
    }

    /// Somewhere that answers what other people's copies of the disc came to.
    async fn others(&self) -> AccurateRip {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let places = [(true, false), (false, true)].map(|(first, last)| checksum::Place { first, last });
        let sums = [0, 1].map(|at| {
            let song = self.song(at);
            let telling = checksum::TELLING as usize * SECTOR;
            let of_sector = checksum::of_sector(&song[telling..telling + SECTOR]);
            (checksum::Checksums::of(song, places[at]).v2, of_sector)
        });
        let answer = accuraterip::Disc::of(&self.disc).unwrap().answer(&sums);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut asks, _)) = listener.accept().await {
                let _ = asks.read(&mut [0; 4096]).await;
                let head = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", answer.len());
                asks.write_all(&[head.as_bytes(), &answer].concat()).await.unwrap();
            }
        });
        AccurateRip::new(&base).unwrap()
    }
}

/// A library that takes discs from people's computers, and the sound of one of its files.
async fn library(others: Option<AccurateRip>) -> (Store, tempfile::TempDir, Copier) {
    let (store, dir) = chorus_store::testutil::store_with_lib().await;
    std::fs::create_dir_all(dir.path().join("lib")).unwrap();
    let tools = Tools { cyanrip: "none".into(), ffmpeg: "ffmpeg".into(), others };
    let metadata = Metadata::new(store.clone(), Vec::new());
    let copier = Copier::at(store.clone(), metadata, Scans::new(store.clone()), tools, Places::default());
    (store, dir, copier)
}

fn sound_of(file: &Path) -> Vec<u8> {
    let made = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(file)
        .args(["-f", "s16le", "-"])
        .output()
        .unwrap();
    made.stdout
}

fn no_ffmpeg() -> bool {
    let none = std::process::Command::new("ffmpeg").arg("-version").output().is_err();
    assert!(!none || std::env::var_os("CI").is_none(), "CI installs ffmpeg for this test");
    none
}

#[tokio::test]
async fn a_disc_sent_from_a_computer_is_checked_and_without_its_drives_offset() {
    if no_ffmpeg() {
        return;
    }
    let theirs = Theirs::new(667);
    let (store, dir, copier) = library(Some(theirs.others().await)).await;
    let id = copier.receive(&theirs.disc, "BU40N").await.unwrap();
    let done = |finished| SaidOfSong::Done { verified: true, finished };
    assert_eq!(theirs.send(&copier, id, 0).await.unwrap(), done(false));
    assert_eq!(store.drive_offset("BU40N").await.unwrap(), Some(667));
    assert_eq!(theirs.send(&copier, id, 1).await.unwrap(), done(true));

    let all = list(&store).view(None).await.unwrap();
    let disc = &all.discs[0];
    assert_eq!((disc.state, disc.tracks, disc.verified), (DiscCopyState::Done, 2, 2));
    let folder = dir.path().join("lib/CDs/Unknown Artist").join(&disc.title);
    assert!(sound_of(&folder.join("02 Track 2.flac")) == theirs.song(1), "the very sound of the disc");
    assert!(list(&store).look(None, &theirs.disc).await.unwrap().copied);
    let again = copier.receive(&theirs.disc, "BU40N").await.unwrap_err();
    assert_eq!(again.to_string(), "This CD is in the library already.");
}

/// Nobody has the disc: two equal readings are believed.
#[tokio::test]
async fn a_disc_nobody_has_is_read_twice() {
    if no_ffmpeg() {
        return;
    }
    let (theirs, other) = (Theirs::new(0), Theirs::new(3));
    let (store, _dir, copier) = library(None).await;
    let left = copier.receive(&theirs.disc, "").await.unwrap();
    // The app was closed and opened again.
    let id = copier.receive(&theirs.disc, "").await.unwrap();
    if left != id {
        assert!(matches!(theirs.send(&copier, left, 0).await, Err(UploadError::Gone)));
    }
    for at in [0, 1] {
        assert_eq!(theirs.send(&copier, id, at).await.unwrap(), SaidOfSong::Again);
        assert_eq!(other.send(&copier, id, at).await.unwrap(), SaidOfSong::Again, "another reading");
        let done = SaidOfSong::Done { verified: false, finished: at == 1 };
        assert_eq!(theirs.send(&copier, id, at).await.unwrap(), done);
    }
    let disc = list(&store).view(None).await.unwrap().discs.remove(0);
    assert_eq!((disc.state, disc.verified, disc.damaged), (DiscCopyState::Done, 0, Vec::new()));
}

#[tokio::test]
async fn what_a_stopped_server_left_behind_is_cleared() {
    let (_store, dir, copier) = library(None).await;
    let lib = dir.path().join("lib");
    std::fs::create_dir_all(lib.join(".chorus-cd-x/tracks")).unwrap();
    std::fs::create_dir(lib.join("Burial")).unwrap();
    copier.pick_up().await.unwrap();
    assert!(!lib.join(".chorus-cd-x").exists() && lib.join("Burial").exists());
}
