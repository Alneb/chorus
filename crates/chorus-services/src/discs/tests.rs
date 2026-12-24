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
        Copier::at(self.store.clone(), Metadata::new(self.store.clone(), sources), scans, tool, Places::default())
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
