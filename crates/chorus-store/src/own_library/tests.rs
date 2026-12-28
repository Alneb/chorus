use chorus_domain::audio::Codec;
use chorus_domain::catalog::HiddenRows;
use chorus_domain::id::{LibraryDirId, RecordingId};
use chorus_domain::user::UserName;

use super::*;
use crate::testutil::{DIR, artist, file, owner, store};
use crate::{AlbumOrder, Editions, ListScope, NewLocalFile, Reached, StoreOptions};

fn song(title: &str, by: &str) -> NewLocalFile {
    let mut f = file(&format!("{by}/{title}.flac"), title, 1, Codec::Flac);
    (f.tags.album, f.tags.artists, f.tags.album_artists) = (format!("{title} LP"), vec![artist(by)], vec![artist(by)]);
    f
}

async fn add_to(store: &Store, dir: LibraryDirId, f: &NewLocalFile) -> RecordingId {
    let scan = store.begin_scan(dir).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let song = tx.upsert_local_file(f, scan).await.unwrap();
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();
    song
}

/// Two people: Ann has "Hers" and "Both", Ben "His" and "Both".
struct Two {
    store: Store,
    ann: UserId,
    ben: UserId,
    bens: LibraryDirId,
    hers: RecordingId,
    both: RecordingId,
    _dir: tempfile::TempDir,
}

impl Two {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let ann = owner(&store).await;
        let hers = add_to(&store, DIR, &song("Hers", "Ada")).await;
        let both = add_to(&store, DIR, &song("Both", "Cleo")).await;
        assert_eq!(store.asker(ann).await.unwrap(), None, "one library: nothing to keep apart");

        let library = store.add_library("Ben's").await.unwrap();
        let mut tx = store.write().await.unwrap();
        let ben = tx.create_user(&UserName::parse("ben").unwrap(), false).await.unwrap();
        assert!(tx.use_library(ben, library).await.unwrap());
        let bens = tx.add_dir_of(Some(library), "/libraries/ben", "Ben").await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(add_to(&store, bens, &song("Both", "Cleo")).await, both, "one song, however many have it");
        add_to(&store, bens, &song("His", "Dov")).await;
        Self { store, ann, ben, bens, hers, both, _dir: dir }
    }

    /// The names of all that `user` finds in the library's lists.
    async fn sees(&self, user: UserId) -> Vec<String> {
        let store = &self.store;
        within(store.asker(user).await.unwrap(), async {
            let mut names: Vec<String> = store.tracks_page(9, 0).await.unwrap().into_iter().map(|t| t.title).collect();
            let albums = store.albums(AlbumOrder::Newest, Editions::Front, 0, 9).await.unwrap();
            names.extend(albums.into_iter().map(|a| a.name));
            names.extend(store.artists_page(9, 0).await.unwrap().into_iter().map(|a| a.name));
            names.extend(store.song_facts(&ListScope::default()).await.unwrap().into_iter().map(|f| f.name));
            names.sort();
            names.dedup();
            let n = store.counts().await.unwrap();
            assert_eq!((n.recordings, n.releases, n.artists, n.files), (2, 2, 2, 2));
            names
        })
        .await
    }
}

#[tokio::test]
async fn everybody_sees_their_own_library_alone() {
    let t = Two::new().await;
    assert_eq!(t.sees(t.ann).await, ["Ada", "Both", "Both LP", "Cleo", "Hers", "Hers LP"]);
    assert_eq!(t.sees(t.ben).await, ["Both", "Both LP", "Cleo", "Dov", "His", "His LP"]);
    assert_eq!(t.store.counts().await.unwrap().recordings, 3, "the server itself sees all");
}

/// The song both have is one file to each, and a folder is its library's alone.
#[tokio::test]
async fn files_and_folders_are_ones_own() {
    let t = Two::new().await;
    let library = t.store.asker(t.ben).await.unwrap();
    let seen = |song: RecordingId| {
        let store = t.store.clone();
        within(library, async move {
            let copies: i64 = sqlx::query_scalar("SELECT count(*) FROM copy WHERE recording_id = ?")
                .bind(song.raw())
                .fetch_one(store.reader())
                .await
                .unwrap();
            let playable: i64 =
                sqlx::query_scalar("SELECT count(*) FROM track_copy WHERE recording_id = ? AND playable = 1")
                    .bind(song.raw())
                    .fetch_one(store.reader())
                    .await
                    .unwrap();
            (copies, playable)
        })
    };
    assert_eq!((seen(t.hers).await, seen(t.both).await), ((1, 1), (1, 1)), "a song of hers is there once, and plays");
    let hers = within(library, t.store.playable_tracks(&[t.hers])).await.unwrap().remove(&t.hers).unwrap();
    assert!(matches!(hers.source, crate::RowSource::Stream(_)) && !hers.codec_known, "as a stream: {hers:?}");
    let copies = within(library, t.store.recordings_copies(&[t.hers], HiddenRows::Include, Some(t.ben))).await.unwrap();
    assert!(copies.is_empty(), "with no file to tell of: {copies:?}");
    let dirs = within(library, t.store.library_dirs()).await.unwrap();
    assert_eq!(dirs.iter().map(|d| d.id).collect::<Vec<_>>(), [t.bens]);
}

/// What one takes out of their library stays in the other's.
#[tokio::test]
async fn a_song_that_leaves_one_library_stays_in_the_other() {
    let t = Two::new().await;
    let mut tx = t.store.write().await.unwrap();
    tx.remove_library_dir(t.bens, true).await.unwrap();
    tx.commit().await.unwrap();
    let library = t.store.asker(t.ben).await.unwrap();
    assert_eq!(within(library, t.store.counts()).await.unwrap().recordings, 0);
    assert_eq!(t.sees(t.ann).await, ["Ada", "Both", "Both LP", "Cleo", "Hers", "Hers LP"]);
}

/// A task of its own sees what its starter saw only when told to, and a server started again keeps them apart.
#[tokio::test]
async fn it_is_passed_on_and_survives_a_start() {
    let t = Two::new().await;
    let library = t.store.asker(t.ben).await.unwrap();
    assert!(library.is_some());
    within(library, async {
        assert_eq!(tokio::spawn(pass_on(async { current() })).await.unwrap(), library.map(|a| a.library));
        assert_eq!(tokio::spawn(async { current() }).await.unwrap(), None);
    })
    .await;
    let at = t.store.database_file().await.unwrap().unwrap();
    let again = Store::open(&at, &StoreOptions::default()).await.unwrap();
    assert_eq!(again.asker(t.ben).await.unwrap(), library);
    assert_eq!(again.libraries().await.unwrap().len(), 2);
}

/// What a mirror and a search ask: of every kind there is, only what is Ben's, and what he marked himself.
#[tokio::test]
async fn one_is_told_of_ones_own_library_and_of_what_one_marked() {
    let t = Two::new().await;
    let kinds = [Reached::Track, Reached::Recording, Reached::Release, Reached::ReleaseGroup, Reached::Artist];
    let told = async |user: UserId| {
        let asker = t.store.asker(user).await.unwrap();
        within(asker, async {
            let mut n = Vec::new();
            for kind in kinds {
                n.push(t.store.told_of(kind, (1..=9).collect()).await.unwrap().len());
            }
            n
        })
        .await
    };
    assert_eq!(told(t.ben).await, [2; 5]);
    assert_eq!(told(t.ann).await, [2; 5]);
    assert_eq!(t.store.told_of(Reached::Recording, vec![7, 1]).await.unwrap(), [7, 1], "nobody asks: all is known");

    let mut tx = t.store.write().await.unwrap();
    let artist: i64 = sqlx::query_scalar(
        "SELECT p.artist_id FROM recording r JOIN artist_credit_part p ON p.credit_id = r.credit_id WHERE r.id = ?",
    )
    .bind(t.hers.raw())
    .fetch_one(tx.conn())
    .await
    .unwrap();
    assert!(tx.star_artist(t.ben, Id::from_raw(artist), true).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(told(t.ben).await, [2, 2, 2, 2, 3], "an artist followed, and none of their songs");
}

/// The first account has the server's first library. Everybody after has their own, and sees nothing until it is made;
/// whoever is to share one is said so.
#[tokio::test]
async fn a_new_account_waits_for_a_library_of_its_own() {
    let (store, _dir) = store().await;
    add_to(&store, DIR, &song("Hers", "Ada")).await;
    let mut tx = store.write().await.unwrap();
    let ann = tx.new_account(&UserName::parse("ann").unwrap(), true).await.unwrap();
    let ben = tx.new_account(&UserName::parse("ben").unwrap(), false).await.unwrap();
    let cat = tx.create_user(&UserName::parse("cat").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let songs = async |who| within(store.asker(who).await.unwrap(), store.tracks_page(9, 0)).await.unwrap().len();
    assert_eq!((songs(ann).await, songs(ben).await, songs(cat).await), (1, 0, 1));
    let waits = async |who| store.waits_for_library(who).await.unwrap();
    assert_eq!((waits(ann).await, waits(ben).await, waits(cat).await), (None, Some("ben".to_owned()), None));
    let mut tx = store.write().await.unwrap();
    assert!(tx.library_of(ben).await.is_err(), "no folder of anybody else's is taken");
    tx.set_guest(ben, true).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(waits(ben).await, None, "a guest needs none");
    let people = store.library_overviews().await.unwrap().remove(0).people;
    assert_eq!(people.len(), 2, "ann and cat");

    let mut tx = store.write().await.unwrap();
    tx.set_guest(ben, false).await.unwrap();
    tx.commit().await.unwrap();
    store.found_library("ben", "/libraries/ben", "ben", Some(ben)).await.unwrap();
    assert_eq!((waits(ben).await, songs(ben).await, songs(ann).await), (None, 0, 1));
}

/// `chorusd` is another process: what it makes while the server runs counts from the next request on.
#[tokio::test]
async fn a_library_made_by_another_process_is_seen() {
    let (server, dir) = store().await;
    let ann = crate::testutil::owner(&server).await;
    assert!(server.asker(ann).await.unwrap().is_none(), "one library: nothing to keep apart");
    let other = Store::open(&dir.path().join("chorus.db"), &crate::StoreOptions::default()).await.unwrap();
    let library = other.add_library("Ben's").await.unwrap();
    let mut tx = other.write().await.unwrap();
    let ben = tx.create_user(&chorus_domain::user::UserName::parse("ben").unwrap(), false).await.unwrap();
    assert!(tx.use_library(ben, library).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(server.asker(ben).await.unwrap().unwrap().library, library);
    assert!(server.asker(ann).await.unwrap().is_some());
}
