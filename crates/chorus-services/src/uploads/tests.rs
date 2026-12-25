use chorus_domain::user::UserName;
use lofty::config::WriteOptions;
use lofty::tag::TagExt as _;

use super::*;

struct Home {
    uploads: Uploads,
    ann: UserId,
    ben: UserId,
    dir: tempfile::TempDir,
}

impl Home {
    async fn new() -> Self {
        let (store, dir) = chorus_store::testutil::store_with_lib().await;
        let mut tx = store.write().await.unwrap();
        let ann = tx.create_user(&UserName::parse("ann").unwrap(), true).await.unwrap();
        let ben = tx.create_user(&UserName::parse("ben").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        Self { uploads: Uploads::new(store.clone(), Scans::new(store)), ann, ben, dir }
    }

    fn lib(&self, path: &str) -> PathBuf {
        self.dir.path().join("lib").join(path)
    }

    /// Send `bytes` as the file `name`, in pieces.
    async fn send(&self, name: &str, bytes: &[u8], beside: Option<i64>) -> Result<Reached, UploadError> {
        let sent = Sent { name: name.into(), size: bytes.len() as u64, beside };
        let mut reached = self.uploads.begin(self.ann, &sent).await?;
        for (nth, piece) in bytes.chunks(1000).enumerate() {
            assert_eq!((reached.at, reached.state), (nth as u64 * 1000, State::Sending));
            reached = self.uploads.take(self.ann, reached.id, reached.at, piece.to_vec()).await?;
        }
        Ok(reached)
    }

    /// Nothing waits in the library any more.
    fn is_tidy(&self) -> bool {
        let names = std::fs::read_dir(self.lib("")).unwrap().map(|e| e.unwrap().file_name());
        names.into_iter().all(|name| !name.to_string_lossy().starts_with('.'))
    }
}

/// A song with these tags.
fn song(tags: &[(ItemKey, &str)]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.wav");
    crate::testutil::wav(&file);
    if !tags.is_empty() {
        let mut tag = Tag::new(read(&file).unwrap().primary_tag_type());
        for (key, text) in tags {
            tag.insert_text(*key, (*text).into());
        }
        tag.save_to_path(&file, WriteOptions::default()).unwrap();
    }
    std::fs::read(&file).unwrap()
}

fn archangel() -> Vec<u8> {
    song(&[
        (ItemKey::TrackTitle, "Archangel"),
        (ItemKey::TrackArtist, "Burial"),
        (ItemKey::AlbumTitle, "Untrue"),
        (ItemKey::TrackNumber, "2"),
    ])
}

#[tokio::test]
async fn a_song_is_filed_by_its_tags_and_kept_once() {
    let home = Home::new().await;
    let bytes = archangel();
    // What the sender calls it leads nowhere.
    let sent = home.send("../../etc/x.WAV", &bytes, None).await.unwrap();
    assert_eq!((sent.at, sent.state), (bytes.len() as u64, State::Added));
    let there = home.uploads.file_of(home.ann, sent.id).await.unwrap();
    assert_eq!(std::fs::read(&there).unwrap(), bytes, "it stays as it was sent");
    let place = there.strip_prefix(home.lib("").canonicalize().unwrap()).unwrap().to_string_lossy().into_owned();
    assert!(place.starts_with("Uploads/Burial/Untrue") && place.contains("Archangel"), "{place}");
    assert!(home.is_tidy());

    // Its last piece once more, as the answer got lost.
    let again = home.uploads.take(home.ann, sent.id, 0, bytes[..1000].to_vec()).await.unwrap();
    assert_eq!(again, sent);
    // The very same file, before and after a scan knows it.
    let twice = home.send("other name.wav", &bytes, None).await.unwrap();
    assert_eq!(twice.state, State::Here);
    home.uploads.0.scans.run().await;
    let thrice = home.send("another.wav", &bytes, None).await.unwrap();
    assert_eq!(thrice.state, State::Here);
    assert_eq!(std::fs::read_dir(there.parent().unwrap()).unwrap().count(), 1);

    // What belongs to it.
    let lyrics = home.send("x.lrc", b"[00:01.00]Couldn't be alone", Some(sent.id)).await.unwrap();
    assert_eq!(lyrics.state, State::Added);
    assert!(there.with_extension("lrc").is_file());
    let cover = home.send("Folder.JPG", &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3], Some(thrice.id)).await.unwrap();
    assert_eq!(cover.state, State::Added);
    assert!(there.with_file_name("cover.jpg").is_file());
    let second = home.send("back.png", b"\x89PNG....", Some(sent.id)).await.unwrap();
    assert_eq!(second.state, State::Here, "the first cover stays");
    assert!(home.is_tidy());
}

#[tokio::test]
async fn a_song_that_says_nothing_of_itself_is_unsorted() {
    let home = Home::new().await;
    let sent = home.send("01 take.wav", &song(&[]), None).await.unwrap();
    assert_eq!(sent.state, State::Added);
    assert!(home.lib("Uploads/Unsorted/01 take.wav").is_file());
    let cover = home.send("cover.png", b"\x89PNG....", Some(sent.id)).await;
    assert!(matches!(cover, Err(UploadError::Refused(_))), "of which album? {cover:?}");
}

#[tokio::test]
async fn what_is_no_music_is_refused_and_leaves_nothing() {
    let home = Home::new().await;
    for (name, bytes) in [("a.exe", &b"MZ"[..]), ("list.m3u", b"a.mp3"), ("song.mp3", b"not a song"), ("a.wav", b"")] {
        let sent = home.send(name, bytes, None).await;
        assert!(matches!(sent, Err(UploadError::Refused(_))), "{name}: {sent:?}");
    }
    let alone = home.send("a.lrc", b"[00:01.00]La", None).await;
    assert!(matches!(alone, Err(UploadError::Refused(_))), "{alone:?}");
    assert!(home.is_tidy() && !home.lib("Uploads").exists());
}

#[tokio::test]
async fn pieces_come_in_order_and_from_who_began() {
    let home = Home::new().await;
    let bytes = archangel();
    let sent = Sent { name: "a.wav".into(), size: bytes.len() as u64, beside: None };
    let id = home.uploads.begin(home.ann, &sent).await.unwrap().id;
    let take = async |user, from, piece: &[u8]| home.uploads.take(user, id, from, piece.to_vec()).await;
    assert!(matches!(take(home.ann, 10, &bytes[10..20]).await, Err(UploadError::Piece(_))), "a gap");
    assert!(matches!(take(home.ann, 0, &[]).await, Err(UploadError::Piece(_))), "nothing");
    assert!(matches!(take(home.ann, 0, &vec![0; bytes.len() + 1]).await, Err(UploadError::Piece(_))), "too much");
    assert!(matches!(take(home.ben, 0, &bytes[..10]).await, Err(UploadError::Gone)), "somebody else's");
    assert_eq!(take(home.ann, 0, &bytes[..10]).await.unwrap().at, 10);
    assert_eq!(take(home.ann, 0, &bytes[..10]).await.unwrap().at, 10, "sent twice, it counts once");
    assert!(home.uploads.give_up(home.ben, id).is_err());

    assert!(!home.is_tidy());
    home.uploads.give_up(home.ann, id).unwrap();
    assert!(home.is_tidy(), "given up, it is gone");
    assert!(matches!(take(home.ann, 10, &bytes[10..20]).await, Err(UploadError::Gone)));
}

#[tokio::test]
async fn what_another_library_has_is_added_as_anything_is() {
    let home = Home::new().await;
    let bytes = archangel();
    let theirs = home.lib("Music/theirs.wav");
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    std::fs::write(&theirs, &bytes).unwrap();
    home.uploads.0.scans.run().await;
    let bens = home.dir.path().join("ben");
    std::fs::create_dir(&bens).unwrap();
    let store = &home.uploads.0.store;
    store.found_library("Ben's", &bens.to_string_lossy(), "Ben", Some(home.ben)).await.unwrap();
    let asker = store.asker(home.ben).await.unwrap();
    assert!(asker.is_some());
    let done = chorus_store::within(asker, async {
        let sent = Sent { name: "a.wav".into(), size: bytes.len() as u64, beside: None };
        let id = home.uploads.begin(home.ben, &sent).await.unwrap().id;
        let done = home.uploads.take(home.ben, id, 0, bytes.clone()).await.unwrap();
        (done, home.uploads.file_of(home.ben, id).await.unwrap())
    });
    let (done, file) = done.await;
    assert_eq!(done.state, State::Added, "nobody is told that another library has it");
    assert!(file.starts_with(bens.canonicalize().unwrap()), "{}", file.display());
    std::fs::write(&file, b"changed").unwrap();
    assert_eq!(std::fs::read(&theirs).unwrap(), bytes, "two files, whatever they share");
}

#[tokio::test]
async fn a_library_takes_no_more_than_its_limit() {
    let home = Home::new().await;
    let bytes = archangel();
    let size = bytes.len() as u64;
    let bens = home.dir.path().join("ben");
    std::fs::create_dir(&bens).unwrap();
    let store = &home.uploads.0.store;
    let library = store.found_library("Ben's", &bens.to_string_lossy(), "Ben", Some(home.ben)).await.unwrap();
    let mut tx = store.write().await.unwrap();
    // One such song and a half.
    let change = chorus_store::LibraryChange { space_limit: Some(Some(size * 3 / 2)), ..Default::default() };
    tx.set_library(library, change).await.unwrap();
    tx.commit().await.unwrap();
    let begin = async |user: UserId| {
        let sent = Sent { name: "a.wav".into(), size, beside: None };
        chorus_store::within(store.asker(user).await.unwrap(), home.uploads.begin(user, &sent)).await
    };
    let refused = |r: Result<Reached, UploadError>| {
        let why = r.unwrap_err().to_string();
        assert!(why.contains("its space limit"), "{why}");
    };
    // What others send into their library takes nothing of it.
    begin(home.ann).await.unwrap();
    begin(home.ann).await.unwrap();
    let id = begin(home.ben).await.unwrap().id;
    refused(begin(home.ben).await);
    let asker = store.asker(home.ben).await.unwrap();
    chorus_store::within(asker, home.uploads.take(home.ben, id, 0, bytes)).await.unwrap();
    home.uploads.0.scans.run().await;
    refused(begin(home.ben).await);
    assert_eq!(chorus_store::within(asker, store.library_left()).await.unwrap(), Some(size * 3 / 2 - size));
    begin(home.ann).await.unwrap();
}
