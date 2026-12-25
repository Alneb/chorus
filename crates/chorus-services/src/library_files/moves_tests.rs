//! Files put where the rules say, on a small scanned library: what the preview promises, what the disk
//! refuses, a server stopped on the way, and the way back.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use chorus_domain::asset::Service;
use chorus_domain::audio::Codec;
use chorus_domain::download::DEFAULT_PATTERN;
use chorus_domain::id::UserId;
use chorus_domain::library_op::{ItemChange, ItemState, OpKind, OpState};
use chorus_domain::naming::{Facts, NamePattern};
use chorus_domain::path::{LibPath, LibRoot};
use chorus_domain::path_rules::PathRules;
use chorus_domain::user::UserName;
use chorus_store::testutil::{DIR, add_file, artist, file, store_with_lib};
use chorus_store::{
    FileScope, FileSeen, FiledAt, LibraryChange, NewStream, OpItem, OpRow, Outcome, Store, TrackPlace, within,
};

use super::disk::may_write;
use super::moves::{apply, plan, plan_into, undo};
use super::ops::{OpError, recover};
use super::rewrite::copy_path;
use crate::scanner::Scanner;
use crate::testutil::wav;

struct Bench {
    store: Store,
    user: UserId,
    lib: PathBuf,
    _tmp: tempfile::TempDir,
}

const BY_ALBUM: &str = "when always:\n  path {root}/Sorted/{album}/{title}\n";

impl Bench {
    /// A scanned library of songs without tags: a song is called as its file, its album as its folder.
    async fn new(songs: &[&str], others: &[&str]) -> Self {
        let (store, tmp) = store_with_lib().await;
        let lib = tmp.path().join("lib");
        for song in songs {
            wav(&lib.join(song));
        }
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("ana").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let b = Self { store, user, lib, _tmp: tmp };
        for other in others {
            b.put(other, other);
        }
        b.scan().await;
        b
    }

    fn put(&self, path: &str, says: &str) {
        let at = self.lib.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, says).unwrap();
    }

    async fn scan(&self) {
        Scanner::new(self.store.clone(), LibRoot::new(&self.lib).unwrap()).scan().await.unwrap();
    }

    async fn plan(&self, rules: &str) -> (OpRow, Vec<OpItem>) {
        let op = plan(&self.store, self.user, &[], &PathRules::parse(rules).unwrap()).await.unwrap();
        let items = self.store.library_op_items(op.id, None, None, 1000).await.unwrap();
        (op, items)
    }

    async fn done(&self, rules: &str) -> OpRow {
        let (op, _) = self.plan(rules).await;
        apply(&self.store, &op.uuid, &op.plan_hash).await.unwrap()
    }

    async fn undo(&self, uuid: &str) -> Result<OpRow, OpError> {
        undo(&self.store, self.user, uuid).await
    }

    /// A song of 2007 by Burial at `path`, on disk and in the library.
    async fn song(&self, path: &str, album: &str, title: &str, track: u32) {
        self.put(path, path);
        let mut known = file(path, title, track, Codec::Opus);
        known.tags.album = album.into();
        known.tags.track = Some(track).filter(|n| *n > 0);
        let on_disk = std::fs::metadata(self.lib.join(path)).unwrap();
        (known.size, known.mtime) = (on_disk.len(), on_disk.modified().unwrap().into());
        add_file(&self.store, &known).await;
    }

    /// The file at `path` came from a stream `id` that chorus downloaded.
    async fn downloaded(&self, path: &str, id: &str, service: Service) {
        let mut tx = self.store.write().await.unwrap();
        let stream = NewStream {
            stream: format!("ytmusic:{id}").parse().unwrap(),
            title: id.into(),
            artists: vec![artist("Nobody")],
            album: None,
            year: None,
            duration: None,
            place: TrackPlace::default(),
            explicit: false,
        };
        let song = tx.materialise_stream(&stream).await.unwrap().recording;
        assert_eq!(tx.ask_downloads(self.user, &[song], None).await.unwrap(), 1);
        let at =
            FiledAt { dir: DIR, file: LibPath::existing(path).unwrap(), path: path.into(), service: Some(service) };
        assert!(tx.download_filed(song, &at).await.unwrap());
        tx.download_done(song).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// Every file on disk but chorus' own playlists.
    fn files(&self) -> Vec<String> {
        let mut all: Vec<String> = walkdir::WalkDir::new(&self.lib)
            .into_iter()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().strip_prefix(&self.lib).unwrap().to_str().unwrap().to_owned())
            .filter(|p| !p.starts_with("Playlists/"))
            .collect();
        all.sort();
        all
    }

    /// Close a folder; `false` for a user no folder is closed to (root).
    fn close(&self, folder: &str) -> bool {
        let at = self.lib.join(folder);
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o555)).unwrap();
        !may_write(&at)
    }

    fn open(&self, folder: &str) {
        std::fs::set_permissions(self.lib.join(folder), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The edition the file `file` is on.
    async fn release_of(&self, file: i64) -> chorus_domain::id::ReleaseId {
        for song in self.store.tracks_page(100, 0).await.unwrap() {
            let files = self.store.files_in(FileScope::Release(song.album_id)).await.unwrap();
            if files.iter().any(|f| f.file == file) {
                return song.album_id;
            }
        }
        panic!("no edition has file {file}")
    }

    async fn begin(&self, op: &OpRow) {
        let mut tx = self.store.write().await.unwrap();
        tx.start_library_op(op.id, &op.plan_hash).await.unwrap();
        tx.commit().await.unwrap();
    }
}

fn note_of<'a>(items: &'a [OpItem], path: &str) -> &'a str {
    let item = items.iter().find(|i| i.item.path.as_path().to_str() == Some(path)).unwrap();
    item.item.note.as_deref().unwrap_or_default()
}

/// The pictures above the discs and the scans go with the album; what can't is said beforehand.
#[tokio::test]
async fn an_album_takes_its_own_files_along() {
    let songs = ["Rips/Box/CD1/One.wav", "Rips/Box/CD2/Two.wav", "Rips/Solo/Three.wav"];
    let others = [
        "Rips/Box/cover.jpg",
        "Rips/Box/Scans/back.png",
        "Rips/Solo/cover.jpg",
        "Rips/Solo/Three.en.lrc",
        "Rips/Solo/notes.doc",
    ];
    let b = Bench::new(&songs, &others).await;
    let before = b.files();
    let (op, items) = b
        .plan(
            "when path has \"Box\":\n  path {root}/New/Box/{title}\nwhen always:\n  path {root}/New/{title}/{title}\n",
        )
        .await;
    assert_eq!(note_of(&items, "Rips/Solo/Three.wav"), "stays in the old folder: notes.doc");
    apply(&b.store, &op.uuid, &op.plan_hash).await.unwrap();
    assert_eq!(
        b.files(),
        [
            "Rips/New/Box/One.wav",
            "Rips/New/Box/Scans/back.png",
            "Rips/New/Box/Two.wav",
            "Rips/New/Box/cover.jpg",
            "Rips/New/Three/Three.en.lrc",
            "Rips/New/Three/Three.wav",
            "Rips/New/Three/cover.jpg",
            "Rips/Solo/notes.doc",
        ]
    );
    assert!(!b.lib.join("Rips/Box").exists(), "no empty folders are left");
    b.undo(&op.uuid).await.unwrap();
    assert_eq!(b.files(), before);
    assert!(!b.lib.join("Rips/New").exists());
}

/// What the disk won't let happen is refused in the preview, not met half-way.
#[tokio::test]
async fn the_preview_knows_what_the_disk_refuses() {
    let b = Bench::new(&["In/Al/One.wav", "In/Shut/Two.wav", "In/File/Three.wav"], &["In/Sorted/File"]).await;
    let shut = b.close("In/Shut");
    let (op, items) = b.plan(BY_ALBUM).await;
    b.open("In/Shut");
    assert!(note_of(&items, "In/File/Three.wav").contains("“In/Sorted/File” is a file"), "{items:?}");
    if shut {
        assert!(note_of(&items, "In/Shut/Two.wav").contains("may not write in the folder “In/Shut”"), "{items:?}");
        assert_eq!((op.counts.planned, op.counts.refused), (1, 2));
    }
    let done = apply(&b.store, &op.uuid, &op.plan_hash).await.unwrap();
    assert_eq!((done.counts.done, done.counts.failed), (op.counts.planned, 0));
}

/// Songs go to another library's folder with what lies beside them, stay what they were, and come back. Neither
/// library's readers are shown the log of it.
#[tokio::test]
async fn songs_go_to_another_library_and_back() {
    let b =
        Bench::new(&["In/Al/One.wav", "In/Al/Two.wav", "In/B/Three.wav"], &["In/Al/One.lrc", "In/Al/cover.jpg"]).await;
    let before = b.files();
    let theirs = b.lib.parent().unwrap().join("theirs");
    std::fs::create_dir(&theirs).unwrap();
    let library = b.store.add_library("Theirs").await.unwrap();
    let mut tx = b.store.write().await.unwrap();
    let dir = tx.add_dir_of(Some(library), theirs.to_str().unwrap(), "Theirs").await.unwrap();
    tx.commit().await.unwrap();
    let mine = b.store.work_of_first();
    let known = b.store.known_paths().await.unwrap();
    let file = |path: &str| known.iter().find(|k| k.path == path).unwrap().file;
    let album = [FileScope::Release(b.release_of(file("In/Al/One.wav")).await)];

    let op = Box::pin(within(mine, plan_into(&b.store, b.user, &album, library))).await.unwrap();
    assert_eq!((op.counts.planned, op.counts.refused), (2, 0));
    let log = b.store.library_op_items(op.id, None, None, 10).await.unwrap();
    assert!(log.iter().all(|i| matches!(i.item.change, ItemChange::Move { into: Some(d), .. } if d == dir.raw())));
    let op = apply(&b.store, &op.uuid, &op.plan_hash).await.unwrap();
    assert_eq!((op.counts.done, op.counts.failed), (2, 0));
    assert_eq!(b.files(), ["In/B/Three.wav"]);
    for there in ["In/Al/One.wav", "In/Al/Two.wav", "In/Al/One.lrc", "In/Al/cover.jpg"] {
        assert!(theirs.join(there).is_file(), "{there}");
    }
    let now = b.store.known_paths().await.unwrap();
    let one = now.iter().find(|k| k.path == "In/Al/One.wav").unwrap();
    assert_eq!((one.file, one.dir), (file("In/Al/One.wav"), dir.raw()), "the same file, in the other library");
    let there = b.store.work_of(library);
    let theirs_now = within(there, b.store.known_paths()).await.unwrap();
    assert!(["In/Al/One.wav", "In/Al/Two.wav"].iter().all(|song| theirs_now.iter().any(|k| k.path == *song)));
    for reader in [mine, there] {
        assert_eq!(within(reader, b.store.library_op(&op.uuid)).await.unwrap(), None);
    }
    assert_eq!(b.store.moves_into(&op.uuid).await.unwrap().as_deref(), Some("Theirs"));
    assert_eq!(b.store.moves_between_libraries(9).await.unwrap(), std::slice::from_ref(&op.uuid));

    let back = b.undo(&op.uuid).await.unwrap();
    assert_eq!((back.counts.done, back.counts.failed), (2, 0));
    assert_eq!(b.files(), before);
    assert!(!theirs.join("In/Al").exists(), "an empty folder is gone, but for a top one");
}

/// Songs that don't fit under the other library's limit stay, and so do those whose name is taken there.
#[tokio::test]
async fn songs_stay_where_another_library_has_no_room() {
    let b = Bench::new(&["In/Al/One.wav"], &[]).await;
    let theirs = b.lib.parent().unwrap().join("theirs");
    std::fs::create_dir_all(theirs.join("In/Al")).unwrap();
    let library = b.store.add_library("Theirs").await.unwrap();
    let all = [FileScope::Everything];
    let mine = b.store.work_of_first();
    let none = Box::pin(within(mine, plan_into(&b.store, b.user, &all, library))).await.unwrap_err();
    assert!(none.to_string().contains("has no folder"), "{none}");
    let limit = async |bytes: u64| {
        let mut tx = b.store.write().await.unwrap();
        let change = LibraryChange { space_limit: Some(Some(bytes)), ..Default::default() };
        tx.set_library(library, change).await.unwrap();
        tx.commit().await.unwrap();
    };
    let mut tx = b.store.write().await.unwrap();
    tx.add_dir_of(Some(library), theirs.to_str().unwrap(), "Theirs").await.unwrap();
    tx.commit().await.unwrap();
    limit(1).await;
    let full = Box::pin(within(mine, plan_into(&b.store, b.user, &all, library))).await.unwrap_err();
    assert!(full.to_string().contains("space limit"), "{full}");
    limit(u64::from(u32::MAX)).await;
    std::fs::write(theirs.join("In/Al/One.wav"), "another").unwrap();
    let op = Box::pin(within(mine, plan_into(&b.store, b.user, &all, library))).await.unwrap();
    assert_eq!((op.counts.planned, op.counts.refused), (0, 1));
}

/// "Unknown artist" stands in for a name nobody gave: no folder is made of it.
#[tokio::test]
async fn a_song_without_an_artist_stays() {
    let b = Bench::new(&["In/Al/One.wav", "Loose.wav"], &[]).await;
    let (op, items) = b.plan("when always:\n  path {root}/{filed_under}/{title}\n").await;
    assert_eq!((op.counts.planned, op.counts.refused), (0, 2));
    assert_eq!(note_of(&items, "In/Al/One.wav"), "chorus doesn’t know its artist");
    assert!(note_of(&items, "Loose.wav").contains("lies in no folder"), "{items:?}");
}

/// Stopped after a song was noted as moved and before its lyrics and cover followed.
#[tokio::test]
async fn a_restart_brings_what_goes_with_a_moved_song() {
    let b = Bench::new(&["In/Al/One.wav"], &["In/Al/One.lrc", "In/Al/cover.jpg"]).await;
    let before = b.files();
    let (op, items) = b.plan(BY_ALBUM).await;
    b.begin(&op).await;
    std::fs::create_dir_all(b.lib.join("In/Sorted/Al")).unwrap();
    std::fs::rename(b.lib.join("In/Al/One.wav"), b.lib.join("In/Sorted/Al/One.wav")).unwrap();
    let mut tx = b.store.write().await.unwrap();
    let to = LibPath::existing("In/Sorted/Al/One.wav").unwrap();
    tx.file_moved(items[0].item.dir, items[0].item.file, &to).await.unwrap();
    let now = FileSeen { fp: items[0].item.seen.fp, tags: None };
    tx.library_op_item_done(op.id, items[0].seq, &Outcome::Done(now)).await.unwrap();
    tx.commit().await.unwrap();

    recover(&b.store).await.unwrap();
    assert_eq!(b.files(), ["In/Sorted/Al/One.lrc", "In/Sorted/Al/One.wav", "In/Sorted/Al/cover.jpg"]);
    assert!(!b.lib.join("In/Al").exists());
    assert_eq!(b.store.library_op(&op.uuid).await.unwrap().unwrap().state, OpState::Stopped);
    b.undo(&op.uuid).await.unwrap();
    assert_eq!(b.files(), before);
}

/// Stopped with only a copy made for another disk: it goes, the file stays. With the file gone, a copy is
/// all there is, and is never removed.
#[tokio::test]
async fn a_restart_removes_a_copy_only_while_its_file_is_there() {
    for there in [true, false] {
        let b = Bench::new(&["In/Al/One.wav"], &[]).await;
        let (op, _) = b.plan(BY_ALBUM).await;
        b.begin(&op).await;
        let copy = copy_path(&b.lib.join("In/Sorted/Al/One.wav"), &op.uuid);
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::copy(b.lib.join("In/Al/One.wav"), &copy).unwrap();
        if !there {
            std::fs::remove_file(b.lib.join("In/Al/One.wav")).unwrap();
        }
        recover(&b.store).await.unwrap();
        assert_eq!((copy.exists(), b.files().len()), (!there, 1));
        let failed = b.store.library_op_items(op.id, Some(ItemState::Failed), None, 10).await.unwrap();
        assert_eq!(failed.len(), 1);
    }
}

/// An undo that was cut short is finished by the next one, and only then is the move undone.
#[tokio::test]
async fn half_an_undo_can_be_finished() {
    let b = Bench::new(&["In/A/One.wav", "In/B/Two.wav"], &[]).await;
    let before = b.files();
    let op = b.done(BY_ALBUM).await;
    let half = super::moves::undo_plan(&b.store, b.user, &op.uuid).await.unwrap();
    // The second file is changed after the undo was planned: that one stays.
    let items = b.store.library_op_items(half.id, None, None, 10).await.unwrap();
    let last = std::fs::File::open(b.lib.join(items[1].item.path.as_path())).unwrap();
    last.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    let half = apply(&b.store, &half.uuid, &half.plan_hash).await.unwrap();
    assert_eq!((half.counts.done, half.counts.failed), (1, 1));
    let now = b.store.library_op(&op.uuid).await.unwrap().unwrap();
    assert_eq!(now.undone_by, None, "not all of it is back");

    b.scan().await;
    let rest = b.undo(&op.uuid).await.unwrap();
    assert_eq!((rest.counts.done, rest.counts.failed), (1, 0));
    assert_eq!(b.files(), before);
    let now = b.store.library_op(&op.uuid).await.unwrap().unwrap();
    assert_eq!(now.undone_by.as_deref(), Some(rest.uuid.as_str()));
    assert!(matches!(b.undo(&op.uuid).await, Err(OpError::Refused(_))), "once");
    assert_eq!(b.store.library_ops(OpKind::FileMove, 10).await.unwrap().len(), 3);
}

/// A folder that is closed now: the undo says so and puts nothing back.
#[tokio::test]
async fn an_undo_the_disk_refuses_starts_nothing() {
    let b = Bench::new(&["In/A/One.wav", "In/B/Two.wav"], &["In/B/keep.doc"]).await;
    let op = b.done(BY_ALBUM).await;
    let moved = b.files();
    if b.close("In/B") {
        let refused = b.undo(&op.uuid).await;
        assert!(matches!(&refused, Err(OpError::Refused(why)) if why.contains("nothing was put back")), "{refused:?}");
        assert_eq!(b.files(), moved);
    }
    b.open("In/B");
    assert_eq!(b.undo(&op.uuid).await.unwrap().counts.done, 2);
}

/// A name nobody has on disk may still be a missing song's: said so, not "is there already".
#[tokio::test]
async fn the_place_of_a_missing_song_is_explained() {
    let b = Bench::new(&["In/Sorted/Al/One.wav", "In/Al/Two.wav"], &[]).await;
    std::fs::remove_file(b.lib.join("In/Sorted/Al/One.wav")).unwrap();
    // Longer than the lost one, or the scan would know it for the same file, moved.
    let at = b.lib.join("In/Al/One.wav");
    wav(&at);
    let mut sound = std::fs::read(&at).unwrap();
    sound.resize(sound.len() + 1_600, 0);
    let long = u32::try_from(sound.len()).unwrap();
    sound[4..8].copy_from_slice(&(long - 8).to_le_bytes());
    sound[40..44].copy_from_slice(&(long - 44).to_le_bytes());
    std::fs::write(&at, sound).unwrap();
    b.scan().await;
    let (op, items) = b.plan(BY_ALBUM).await;
    assert_eq!((op.counts.planned, op.counts.refused), (1, 1), "{items:?}");
    assert!(note_of(&items, "In/Al/One.wav").contains("whose file is missing"), "{items:?}");
}

/// The rules a library starts with.
fn default_rules() -> String {
    PathRules::default().to_string()
}

/// Where a plan puts a file.
fn goes<'a>(items: &'a [OpItem], path: &str) -> Option<&'a str> {
    let item = items.iter().find(|i| i.item.path.as_path().to_str() == Some(path)).unwrap();
    match (&item.item.change, item.item.state) {
        (ItemChange::Move { to, .. }, ItemState::Planned) => Some(to),
        _ => None,
    }
}

const ALBUM: &str = "YTMusic/Burial/Untrue (2007)";

/// A fresh download lies where the reorganiser puts it, though older downloads share its top folder and
/// have another layout.
#[tokio::test]
async fn a_fresh_download_stays_where_it_was_put() {
    let b = Bench::new(&[], &[]).await;
    let long = "A Title That Goes On and On, Longer Than a Download's Name May Be, to the Very End of It";
    let name = NamePattern::parse(DEFAULT_PATTERN).unwrap();
    let facts = Facts { title: long, track: Some(4), ..Facts::default() };
    let long_name = name.place(&facts).name(1, "opus");
    assert!(long_name.contains('…'), "{long_name}");
    let songs = [
        ("01 Archangel.opus", "Archangel", 1, "4IJI6soiQh1"),
        ("02 Who- Me.opus", "Who: Me?", 2, "4IJI6soiQh2"),
        ("Intro.opus", "Intro", 0, "4IJI6soiQh3"),
        ("Intro (2).opus", "Intro", 0, "4IJI6soiQh4"),
        (long_name.as_str(), long, 4, "4IJI6soiQh5"),
    ];
    for (name, title, track, id) in songs {
        let path = format!("{ALBUM}/{name}");
        b.song(&path, "Untrue", title, track).await;
        b.downloaded(&path, id, Service::YouTubeMusic).await;
    }
    b.song("YTMusic/old.opus", "Untrue", "Near Dark", 3).await;
    let (op, items) = b.plan(&default_rules()).await;
    assert_eq!((op.counts.planned, op.counts.unchanged, op.counts.refused), (1, 5, 0), "{items:?}");
    let old = goes(&items, "YTMusic/old.opus");
    assert_eq!(old, Some("YTMusic/Tracks/Burial/[2007] Untrue/Untrue - Burial - 3 - Near Dark.opus"));
}

/// The songs of one album came from two services, into two folders. The next one joins the most of them,
/// and the reorganiser offers to bring the rest there; so it does for a name made before its number was
/// known.
#[tokio::test]
async fn an_album_from_two_services_becomes_one_folder() {
    let b = Bench::new(&[], &[]).await;
    let video = "YouTube/Burial/Untrue (2007)";
    for (folder, name, title, track, id, service) in [
        (ALBUM, "Archangel.opus", "Archangel", 1, "4IJI6soiQh1", Service::YouTubeMusic),
        (video, "02 Near Dark.opus", "Near Dark", 2, "4IJI6soiQh2", Service::YouTube),
        (video, "Ghost Hardware.opus", "Ghost Hardware", 3, "4IJI6soiQh3", Service::YouTube),
    ] {
        let path = format!("{folder}/{name}");
        b.song(&path, "Untrue", title, track).await;
        b.downloaded(&path, id, service).await;
    }
    let songs = b.store.tracks_page(10, 0).await.unwrap();
    let pattern = NamePattern::parse(DEFAULT_PATTERN).unwrap();
    let next = crate::downloads::place(&b.store, &pattern, &songs[0], "SoundCloud").await.unwrap();
    assert_eq!(next.at.folder(), PathBuf::from(video), "whatever service the next one comes from");

    let (op, items) = b.plan(&default_rules()).await;
    assert_eq!((op.counts.planned, op.counts.unchanged), (2, 1), "{items:?}");
    let to = |name: &str| format!("{video}/{name}");
    assert_eq!(goes(&items, &format!("{ALBUM}/Archangel.opus")), Some(to("01 Archangel.opus").as_str()));
    assert_eq!(goes(&items, &to("Ghost Hardware.opus")), Some(to("03 Ghost Hardware.opus").as_str()));
    apply(&b.store, &op.uuid, &op.plan_hash).await.unwrap();
    assert_eq!(b.plan(&default_rules()).await.0.counts.planned, 0, "once");
    assert_eq!(b.files().len(), 3);
}

/// A download its owner put in a folder of their own is not taken back.
#[tokio::test]
async fn a_download_put_elsewhere_is_the_owners() {
    let b = Bench::new(&[], &[]).await;
    b.song("Bought/Untrue/a.opus", "Untrue", "Archangel", 1).await;
    b.downloaded("Bought/Untrue/a.opus", "4IJI6soiQh1", Service::YouTubeMusic).await;
    assert_eq!(b.plan(&default_rules()).await.0.counts.unchanged, 1);
}

/// `:` and the like, dots at the end and capitals are no reason to move a file, unless the rules say so;
/// a song that comes to such a folder joins it.
#[tokio::test]
async fn harmless_characters_stay() {
    let b = Bench::new(&[], &[]).await;
    let folder = "Spotify/Tracks/burial/[2007] Untrue: Live?";
    let (one, two) = (format!("{folder}/Untrue: Live? - Burial - 1 - Who: Me?.opus"), "Spotify/in/two.opus");
    b.song(&one, "Untrue: Live?", "Who: Me?", 1).await;
    b.song(two, "Untrue: Live?", "Shell", 2).await;
    let (op, items) = b.plan(&default_rules()).await;
    assert_eq!((op.counts.planned, op.counts.unchanged), (1, 1), "{items:?}");
    assert_eq!(goes(&items, two), Some(format!("{folder}/Untrue- Live - Burial - 2 - Shell.opus").as_str()));

    let strict = default_rules().replace("characters keep", "characters change");
    let (_, items) = b.plan(&strict).await;
    let safe = "Spotify/Tracks/Burial/[2007] Untrue- Live/Untrue- Live - Burial";
    assert_eq!(goes(&items, &one), Some(format!("{safe} - 1 - Who- Me.opus").as_str()));
    assert_eq!(goes(&items, two), Some(format!("{safe} - 2 - Shell.opus").as_str()));
}

/// Songs whose names went round: each lies where another belongs. What a file says is where it lay first.
async fn mixed_up(names: &[(&str, &str)]) -> Bench {
    let b = Bench::new(&[], &[]).await;
    for (track, (is, belongs)) in (1..).zip(names) {
        b.song(&format!("In/Sorted/A/{is}.opus"), "A", belongs, track).await;
    }
    b
}

impl Bench {
    /// The song that lies at `name` now, by where it lay first.
    fn was(&self, name: &str) -> String {
        let says = std::fs::read_to_string(self.lib.join(format!("In/Sorted/A/{name}.opus"))).unwrap();
        says.trim_start_matches("In/Sorted/A/").trim_end_matches(".opus").to_owned()
    }

    /// Do the first `n` moves of `op` on the disk alone, as if the server had stopped right after them.
    async fn stopped_after(&self, op: &OpRow, n: usize) {
        self.begin(op).await;
        for i in self.store.library_op_items(op.id, None, None, 1000).await.unwrap().iter().take(n) {
            let ItemChange::Move { to, .. } = &i.item.change else { panic!("a move") };
            std::fs::rename(self.lib.join(i.item.path.as_path()), self.lib.join(to)).unwrap();
        }
        recover(&self.store).await.unwrap();
    }
}

#[tokio::test]
async fn files_exchange_their_names_and_get_them_back() {
    let b = mixed_up(&[("One", "Two"), ("Two", "One"), ("Red", "Green"), ("Green", "Blue"), ("Blue", "Red")]).await;
    let before = b.files();
    let (op, items) = b.plan(BY_ALBUM).await;
    // Five files, and one of each circle goes in two moves.
    assert_eq!((op.counts.planned, op.counts.refused), (7, 0), "{items:?}");
    let done = apply(&b.store, &op.uuid, &op.plan_hash).await.unwrap();
    assert_eq!((done.counts.done, done.counts.failed), (7, 0));
    assert_eq!(b.files(), before, "the same names, and none in between is left");
    assert_eq!(["One", "Two", "Red", "Green", "Blue"].map(|n| b.was(n)), ["Two", "One", "Blue", "Red", "Green"]);
    assert_eq!(b.plan(BY_ALBUM).await.0.counts.planned, 0, "the library knows");

    assert_eq!(b.undo(&op.uuid).await.unwrap().counts.done, 7);
    assert_eq!(b.files(), before);
    assert_eq!(["One", "Red"].map(|n| b.was(n)), ["One", "Red"]);
}

/// Stopped while a file makes room: it plays under the name it has, and goes back, also in two goes.
#[tokio::test]
async fn an_exchange_cut_short_loses_nothing() {
    let b = mixed_up(&[("One", "Two"), ("Two", "One")]).await;
    let before = b.files();
    let (op, items) = b.plan(BY_ALBUM).await;
    b.stopped_after(&op, 1).await;
    let ItemChange::Move { to: aside, .. } = &items[0].item.change else { panic!("a move") };
    assert!(b.files().contains(aside), "{:?}", b.files());
    assert_eq!(b.store.indexed_as(items[0].item.file).await.unwrap().unwrap().0, *aside);
    b.undo(&op.uuid).await.unwrap();
    assert_eq!((b.files(), b.was("One")), (before.clone(), "One".to_owned()));

    // Exchanged whole, and the way back is what stops.
    let op = b.done(BY_ALBUM).await;
    let back = super::moves::undo_plan(&b.store, b.user, &op.uuid).await.unwrap();
    b.stopped_after(&back, 1).await;
    assert_eq!(b.undo(&op.uuid).await.unwrap().counts.done, 2);
    assert_eq!((b.files(), b.was("One"), b.was("Two")), (before, "One".to_owned(), "Two".to_owned()));
}

#[tokio::test]
async fn a_file_of_several_songs_stays_where_it_is() {
    let b = Bench::new(&["CDs/Untrue/Untrue.wav", "CDs/Untrue/Other.wav"], &[]).await;
    let (old, _) = b.plan(BY_ALBUM).await;
    let sheet = "FILE \"Untrue.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\n\
                 TRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 00:00:05\n";
    b.put("CDs/Untrue/Untrue.cue", sheet);
    b.scan().await;
    let done = apply(&b.store, &old.uuid, &old.plan_hash).await.unwrap();
    assert_eq!((done.counts.done, done.counts.failed), (1, 1), "a plan made before the sheet came");
    assert!(b.lib.join("CDs/Untrue/Untrue.wav").exists() && b.lib.join("CDs/Untrue/Untrue.cue").exists());
    let (_, items) = b.plan(BY_ALBUM).await;
    let one = items.iter().find(|i| i.item.path.as_path().ends_with("Untrue.wav")).unwrap();
    assert_eq!(one.item.state, ItemState::Refused);
    assert!(one.item.note.as_deref().unwrap().contains("several songs"));
}
