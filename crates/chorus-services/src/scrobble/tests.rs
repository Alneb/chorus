//! The scrobble use cases end to end against a real (temporary) store, with a fake sink.

use std::sync::Mutex;

use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::{Mbid, RecordingId};
use chorus_domain::like::{Feeling, LikeTarget};
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::{EndReason, EventSeq, ImportSource, PlayEventKind};
use chorus_domain::outbox::{DeliveryState, Job, Outcome, Sink};
use chorus_domain::retry::RetryClass;
use chorus_domain::time::Position;
use chorus_store::ListenRange;
use chorus_store::testutil::{add_file, file, store};

use super::outbox::{ScrobbleSink, deliver_due};
use super::*;

struct World {
    s: Scrobbles,
    user: UserId,
    phone: DeviceId,
    pano: DeviceId,
    track: TrackId,
    recording: RecordingId,
    _dir: tempfile::TempDir,
}

async fn world() -> World {
    let (store, dir) = store().await;
    let mut f = file("Sync/archangel.opus", "Archangel", 1, Codec::Opus);
    f.tags.recording_mbid = Some(Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e").unwrap());
    let (recording, track) = add_file(&store, &f).await;
    add_file(&store, &file("Sync/near.opus", "Near Dark", 2, Codec::Opus)).await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let k = DeviceKind::ChorusApp;
    let phone = tx.create_device(user, "phone", k, k.default_scopes(), false).await.unwrap();
    let k = DeviceKind::Scrobbler;
    let pano = tx.create_device(user, "pano", k, k.default_scopes(), false).await.unwrap();
    chorus_store::sink_test_support::add_account(&mut tx, user, Sink::ListenBrainz).await;
    chorus_store::sink_test_support::add_account(&mut tx, user, Sink::LastFm).await;
    tx.commit().await.unwrap();
    World { s: Scrobbles::new(store), user, phone, pano, track, recording, _dir: dir }
}

fn play() -> PlayId {
    PlayId::parse("0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c11").unwrap()
}

fn ev(w: &World, seq: u32, at: i64, kind: PlayEventKind) -> PlayEvent {
    PlayEvent { device: w.phone, play: play(), seq: EventSeq(seq), at: UnixMs(at), kind }
}

fn external(w: &World, at: i64, artist: &str, title: &str) -> NewListen {
    NewListen {
        user: w.user,
        at: UnixMs(at),
        text: ListenText::new(artist, title, None).unwrap(),
        origin: ListenOrigin::External { client: w.pano },
        recording: None,
    }
}

/// Five stars are a love, so a person who owns what they love gets the song too.
#[tokio::test]
async fn five_stars_own_a_streamed_song_as_a_heart_does() {
    let w = world().await;
    let mut tx = w.s.store.write().await.unwrap();
    let new = chorus_store::NewStream {
        stream: "ytmusic:4IJI6soiQhI".parse().unwrap(),
        title: "Raver".into(),
        artists: vec![chorus_store::testutil::artist("Burial")],
        album: None,
        year: None,
        duration: None,
        place: chorus_store::TrackPlace::default(),
        explicit: false,
    };
    let streamed = tx.materialise_stream(&new).await.unwrap().recording;
    let owns = chorus_domain::settings::SettingsPatch { like_owns: Some(true), ..Default::default() };
    tx.set_user_settings(w.user, owns).await.unwrap();
    tx.commit().await.unwrap();
    let stars = |n| chorus_domain::rating::Stars::new(n);
    w.s.rate_recording(w.user, streamed, stars(4)).await.unwrap();
    assert!(w.s.store.downloads(5).await.unwrap().is_empty(), "four are no love");
    w.s.rate_recording(w.user, streamed, stars(5)).await.unwrap();
    assert_eq!(w.s.store.downloads(5).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_play_counts_once_however_its_events_arrive() {
    let w = world().await;
    let start = now().0;
    // The library track is 200 s long; 60 s heard is not a listen yet.
    let first = [ev(&w, 0, start, PlayEventKind::Started { at: Position(0) })];
    let r = w.s.play_events(w.user, w.phone, play(), w.track, &first).await.unwrap();
    assert_eq!((r.listens_total, r.new_listens.len()), (0, 0));
    assert!(w.s.now_playing(w.user, UnixMs(start + 1_000)).is_some(), "an open play is now playing");
    let more = [
        ev(&w, 1, start + 120_000, PlayEventKind::Seeked { from: Position(120_000), to: Position(10_000) }),
        ev(&w, 2, start + 130_000, PlayEventKind::Ended { at: Position(20_000), reason: EndReason::Stopped }),
    ];
    let r = w.s.play_events(w.user, w.phone, play(), w.track, &more).await.unwrap();
    assert_eq!((r.heard, r.listens_total, r.new_listens.len(), r.ended), (130_000, 1, 1, true));
    // The whole batch again, from a reconnecting client: nothing new.
    let all = [first.as_slice(), &more].concat();
    let r = w.s.play_events(w.user, w.phone, play(), w.track, &all).await.unwrap();
    assert_eq!((r.new_events, r.new_listens.len(), r.listens_total), (0, 0, 1));
    assert!(w.s.now_playing(w.user, UnixMs(start + 131_000)).is_none(), "an ended play is not");
    let listens = w.s.store().recent_listens(w.user, ListenRange::Latest, 10).await.unwrap();
    assert_eq!(listens.len(), 1);
    assert_eq!((listens[0].at, listens[0].recording), (UnixMs(start), Some(w.recording)));
    assert_eq!(listens[0].origin, ListenOrigin::Played { device: w.phone });
    let went = listens[0].play.unwrap();
    assert_eq!((went.ended, went.heard), (Some(EndReason::Stopped), DurationMs(130_000)));
    assert!(listens[0].device.is_some(), "it says where");
    assert_eq!(listens[0].text.page, None, "a file has no page");
}

/// A song put on and skipped at once is no listen; it is told as a skip [G-056].
#[tokio::test]
async fn a_song_skipped_early_is_counted_as_a_skip() {
    use chorus_store::{HeardOrder, HeardQuery, StatsQuery};
    let w = world().await;
    let start = now().0;
    let events = [
        ev(&w, 0, start, PlayEventKind::Started { at: Position(0) }),
        ev(&w, 1, start + 9_000, PlayEventKind::Ended { at: Position(9_000), reason: EndReason::Skipped }),
    ];
    w.s.play_events(w.user, w.phone, play(), w.track, &events).await.unwrap();
    let store = w.s.store();
    let q = HeardQuery {
        order: HeardOrder::Skipped,
        since: UnixMs(0),
        until: UnixMs(i64::MAX),
        owned: None,
        limit: 10,
        offset: 0,
    };
    let skips = store.heard_songs(w.user, q).await.unwrap();
    assert_eq!(skips.iter().map(|h| (h.item.id, h.plays)).collect::<Vec<_>>(), [(w.track, 1)]);
    let heard = store.heard_songs(w.user, HeardQuery { order: HeardOrder::Most, ..q }).await.unwrap();
    assert!(heard.is_empty(), "a skip is no listen");
    let sum = StatsQuery { since: None, until: UnixMs(start + 10_000), utc_offset_minutes: 0 };
    assert_eq!(store.listen_stats(w.user, sum).await.unwrap().skipped, 1);
}

/// A phone back online sends last week's play, cut off without its end: it isn't playing now, here
/// or at the services, and doesn't replace what is.
#[tokio::test]
async fn an_old_play_sent_late_is_not_playing_now() {
    let w = world().await;
    let mut playing = w.s.forward_now_playing(4);
    let current = ListenText::new("Burial", "Near Dark", None).unwrap();
    w.s.set_now_playing(w.user, NowPlaying { text: current.clone(), device: w.pano, since: now(), track: None });
    let old = now().0 - 7 * 86_400_000;
    let r = w
        .s
        .play_events(w.user, w.phone, play(), w.track, &[ev(&w, 0, old, PlayEventKind::Started { at: Position(0) })])
        .await
        .unwrap();
    assert!(!r.ended);
    assert_eq!(w.s.now_playing(w.user, now()).map(|np| np.text), Some(current));
    assert_eq!(playing.recv().await.unwrap().text.title(), "Near Dark");
    assert!(playing.try_recv().is_err(), "the old play is not reported to the services");
    // Resumed a week later, it is.
    let resumed = [ev(&w, 1, now().0, PlayEventKind::Resumed { at: Position(1_000) })];
    w.s.play_events(w.user, w.phone, play(), w.track, &resumed).await.unwrap();
    assert_eq!(playing.recv().await.unwrap().text.title(), "Archangel");
}

#[tokio::test]
async fn pano_reporting_the_same_play_is_deduplicated() {
    let w = world().await;
    let start = 1_700_000_000_000;
    let evs = [
        ev(&w, 0, start, PlayEventKind::Started { at: Position(0) }),
        ev(&w, 1, start + 200_000, PlayEventKind::Ended { at: Position(200_000), reason: EndReason::Completed }),
    ];
    w.s.play_events(w.user, w.phone, play(), w.track, &evs).await.unwrap();
    // Pano saw the phone's notification and stamps the start too, 3 s off, with its own spelling.
    let pano = external(&w, start + 3_000, "Burial", "Archangel");
    let r = w.s.submit(&[pano]).await.unwrap();
    assert!(matches!(r[0], ListenInsert::Duplicate(_)));
    // A Subsonic app without `time` reports at the end; the start is estimated a length earlier.
    let r = w.s.library_listen(w.user, w.pano, w.track, None).await.unwrap();
    assert!(matches!(r, ListenInsert::Inserted(_)), "that one is now, so a new play");
    assert_eq!(estimated_start(UnixMs(500_000), Some(DurationMs(200_000))), UnixMs(300_000));
}

#[tokio::test]
async fn the_resolver_links_by_mbid_then_text_and_leaves_ambiguity_alone() {
    let w = world().await;
    // Text only, different case and punctuation: linked by text.
    w.s.submit(&[external(&w, 1_000_000_000_000, "BURIAL", "near dark!")]).await.unwrap();
    // An MBID beats the text, even with a different spelling.
    let mut by_mbid = external(&w, 1_000_100_000_000, "Burial", "Archangel (Remastered)");
    by_mbid.text.recording_mbid = Some(Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e").unwrap());
    w.s.submit(&[by_mbid.clone()]).await.unwrap();
    // Something not in the library stays unlinked.
    w.s.submit(&[external(&w, 1_000_200_000_000, "Burial", "Kindred")]).await.unwrap();
    let store = w.s.store();
    let near = store.link_of(w.user, &ListenText::new("Burial", "Near Dark", None).unwrap().key()).await.unwrap();
    assert_eq!(near.map(|l| l.method), Some(LinkMethod::LibraryText));
    let arch = store.link_of(w.user, &by_mbid.text.key()).await.unwrap().unwrap();
    assert_eq!((arch.recording, arch.method), (w.recording, LinkMethod::Mbid));
    assert_eq!(store.unlinked_keys(w.user, None, 10).await.unwrap().len(), 1);
    assert_eq!(resolve::link_unlinked(store, w.user, 10).await.unwrap(), 0);
    // Q28: "Archangel" first linked by its text; a later listen of the same text carrying the
    // recording MBID upgrades the link to `mbid`.
    w.s.submit(&[external(&w, 1_000_300_000_000, "Burial", "Archangel")]).await.unwrap();
    let plain = ListenText::new("Burial", "Archangel", None).unwrap().key();
    assert_eq!(store.link_of(w.user, &plain).await.unwrap().map(|l| l.method), Some(LinkMethod::LibraryText));
    let mut later = external(&w, 1_000_400_000_000, "Burial", "Archangel");
    later.text.recording_mbid = by_mbid.text.recording_mbid;
    w.s.submit(&[later]).await.unwrap();
    let upgraded = store.link_of(w.user, &plain).await.unwrap().unwrap();
    assert_eq!((upgraded.recording, upgraded.method), (w.recording, LinkMethod::Mbid));
    // A feat. credit matches its first artist only at a word boundary.
    let mut f = file("Sync/feat.opus", "Help I'm Alive", 3, Codec::Opus);
    f.tags.artists = vec![
        chorus_store::TagArtist { name: "Metric".into(), join: " feat. ".into(), mbid: None },
        chorus_store::TagArtist { name: "Brie".into(), join: String::new(), mbid: None },
    ];
    add_file(store, &f).await;
    let found = resolve::find(store, &ListenText::new("metric", "help im alive", None).unwrap()).await.unwrap();
    assert!(found.is_some());
    let found = resolve::find(store, &ListenText::new("met", "help im alive", None).unwrap()).await.unwrap();
    assert!(found.is_none());
}

/// Real misses: a service credits the guest and the file doesn't [G-085], the title's
/// apostrophe is the typographic one, or its capitals aren't ASCII [G-083].
#[tokio::test]
async fn guests_apostrophes_and_foreign_capitals_find_the_library() {
    let w = world().await;
    let store = w.s.store();
    let add = async |path: &str, artist: &str, title: &str, n: u32| {
        let mut f = file(path, title, n, Codec::Opus);
        f.tags.artists = vec![chorus_store::testutil::artist(artist)];
        add_file(store, &f).await.0
    };
    let find = async |artist: &str, title: &str| {
        let text = ListenText::new(artist, title, None).unwrap();
        resolve::find(store, &text).await.unwrap().map(|l| l.found.target)
    };
    let ali = add("Sync/ali.opus", "ALI", "LOST IN PARADISE", 5).await;
    assert_eq!(find("ALI feat. AKLO", "Lost in Paradise").await, Some(ali));
    assert_eq!(find("Alison feat. AKLO", "Lost in Paradise").await, None);
    // Once the library has the credited one, that is the one.
    let with_guest = add("Sync/aklo.opus", "ALI feat. AKLO", "LOST IN PARADISE", 6).await;
    assert_eq!(find("ALI feat. AKLO", "Lost in Paradise").await, Some(with_guest));
    let moon = add("Sync/moon.opus", "Ghost", "Hunter\u{2019}s Moon", 7).await;
    assert_eq!(find("Ghost", "Hunter's Moon").await, Some(moon));
    let ather = add("Sync/ather.opus", "Die Ärzte", "ÄTHER", 8).await;
    assert_eq!(find("die ärzte", "äther").await, Some(ather));
}

/// A client sent the studio song's MBID with its live take: the length tells which was played.
#[tokio::test]
async fn an_id_of_another_version_gives_way_to_the_song_that_was_played() {
    let w = world().await;
    let store = w.s.store();
    let studio = Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4f").unwrap();
    let mut f = file("Sync/raver.opus", "Raver", 3, Codec::Opus);
    f.tags.recording_mbid = Some(studio);
    let (album, _) = add_file(store, &f).await;
    let said = |at: i64, title: &str, ms: Option<u64>| {
        let mut l = external(&w, at, "Burial", title);
        l.text.recording_mbid = Some(studio);
        l.text.duration = ms.map(DurationMs);
        l
    };
    let live = said(1_000_000_000_000, "Raver - Tide Hall Sessions", Some(260_000));
    // Only the studio take is here, so the id is the best there is.
    w.s.submit(&[live.clone(), said(1_000_100_000_000, "Raver", Some(201_000))]).await.unwrap();
    assert_eq!(store.link_of(w.user, &live.text.key()).await.unwrap().unwrap().recording, album);

    let mut f = file("Live/raver.opus", "Raver - Tide Hall Sessions", 1, Codec::Opus);
    f.tags.album = "Tide Hall Sessions".into();
    f.duration = Some(DurationMs(260_500));
    let (played, _) = add_file(store, &f).await;
    assert_eq!(resolve::relink_by_id(store, w.user).await.unwrap(), 1);
    assert_eq!(store.link_of(w.user, &live.text.key()).await.unwrap().unwrap().recording, played);
    let plain = said(0, "Raver", None).text;
    assert_eq!(store.link_of(w.user, &plain.key()).await.unwrap().unwrap().recording, album, "the studio one stays");
    assert_eq!(resolve::relink_by_id(store, w.user).await.unwrap(), 0, "settled");
    // Neither length fits, or none is said: the id stands.
    for ms in [Some(230_000), None] {
        let text = said(0, "Raver - Tide Hall Sessions", ms).text;
        assert_eq!(resolve::find(store, &text).await.unwrap().unwrap().found.target, album);
    }
}

/// A slowed upload and a song that only shares "- Live" were taken for the one heard.
#[tokio::test]
async fn a_song_found_that_is_another_one_is_let_go_and_looked_up_again() {
    let w = world().await;
    let store = w.s.store();
    let mut linked = Vec::new();
    for (at, (id, heard, ms, found, found_ms)) in [
        ("4IJI6soiQhI", "Raver", None, "Raver (Slowed + Reverb)", 240_000),
        ("aaaaaaaaaaa", "Etched - Live", None, "Untold Story - Live", 300_000),
        // What was heard was this very upload.
        ("tIOBLlehkpA", "Endorphin", Some(180_000), "Endorphin (Tide Mashup)", 181_000),
        ("ccccccccccc", "Homeless - Live", None, "Homeless (Live at Tide Hall)", 200_000),
        ("ddddddddddd", "Shell of Light", None, "Shell Of Light", 280_000),
        ("eeeeeeeeeee", "Forgive", None, "Forgive (KITE flip)", 150_000),
    ]
    .into_iter()
    .enumerate()
    {
        let mut l = external(&w, 1_000_000_000_000 + i64::try_from(at).unwrap() * 1_000_000, "Burial", heard);
        l.text.duration = ms.map(DurationMs);
        w.s.submit(std::slice::from_ref(&l)).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let song = tx
            .materialise_stream(&chorus_store::NewStream {
                stream: format!("ytmusic:{id}").parse().unwrap(),
                title: found.into(),
                artists: vec![chorus_store::testutil::artist("Burial")],
                album: None,
                year: None,
                duration: Some(DurationMs(found_ms)),
                place: chorus_store::TrackPlace::default(),
                explicit: false,
            })
            .await
            .unwrap();
        let link = Link::new(song.recording, LinkMethod::Provider, "found").unwrap();
        assert!(tx.link_key(w.user, &l.text.key(), &link).await.unwrap(), "{heard}");
        tx.note_text_lookup(w.user, &l.text.key(), chorus_domain::link::StreamLookup::Found).await.unwrap();
        tx.commit().await.unwrap();
        linked.push(l.text);
    }
    assert_eq!(resolve::drop_other_songs(store, w.user).await.unwrap(), 3);
    let mut kept = Vec::new();
    for text in &linked {
        if store.link_of(w.user, &text.key()).await.unwrap().is_some() {
            kept.push(text.title());
        }
    }
    assert_eq!(kept, ["Endorphin", "Homeless - Live", "Shell of Light"]);
    let never = chorus_store::RetryBefore { answered: UnixMs(0), failed: UnixMs(0) };
    let due = store.texts_to_look_up(never, 10).await.unwrap();
    assert_eq!(due.len(), 3, "looked up anew, though all were found before");
    assert_eq!(resolve::drop_other_songs(store, w.user).await.unwrap(), 0, "settled");
}

/// Texts the library never gets must not keep newer ones from being tried after a scan.
#[tokio::test]
async fn relinking_looks_past_the_first_page() {
    let w = world().await;
    let text = |i: i64, title: &str| external(&w, 1_000_000_000_000 + i * 1_000_000, "Kode9", title);
    let mut listens: Vec<NewListen> = (0..5).map(|i| text(i, &format!("Nowhere {i}"))).collect();
    listens.push(text(9, "Black Sun"));
    w.s.submit(&listens).await.unwrap();
    for l in &listens {
        w.s.set_like(w.user, LikeTarget::Text(Box::new(l.text.clone())), Some(Feeling::Love)).await.unwrap();
    }
    let mut f = file("Sync/black.opus", "Black Sun", 3, Codec::Opus);
    f.tags.artists = vec![chorus_store::testutil::artist("Kode9")];
    let (black, _) = add_file(w.s.store(), &f).await;
    assert_eq!(resolve::link_unlinked(w.s.store(), w.user, 2).await.unwrap(), 1);
    assert_eq!(w.s.store().feeling_about(w.user, black).await.unwrap(), Some(Feeling::Love), "the like followed");
    // A like without a listen is reached too.
    let alone = ListenText::new("Kode9", "Bacteria", None).unwrap();
    w.s.set_like(w.user, LikeTarget::Text(Box::new(alone)), Some(Feeling::Love)).await.unwrap();
    f.path = file("Sync/bacteria.opus", "Bacteria", 4, Codec::Opus).path;
    f.tags.title = "Bacteria".into();
    f.tags.track = Some(4);
    add_file(w.s.store(), &f).await;
    assert_eq!(super::likes::link_unlinked_likes(w.s.store(), w.user, 2).await.unwrap(), 1);
}

/// A song that was downloaded between two scans: neither of them brings it, and the listens of it that were
/// imported long before find it all the same [G-137].
#[tokio::test]
async fn a_song_that_came_between_scans_gets_its_old_listens() {
    let w = world().await;
    let store = w.s.store();
    let dir = tempfile::tempdir().unwrap();
    crate::testutil::wav(&dir.path().join("Artist/Album/01 Alpha.wav"));
    let mut tx = store.write().await.unwrap();
    tx.add_library_dir(&dir.path().to_string_lossy(), "Music").await.unwrap();
    tx.commit().await.unwrap();
    let scan = async || {
        let (ears, stop) = (crate::hearing::Ears::default(), tokio_util::sync::CancellationToken::new());
        crate::scans::scan_dirs_and_relink(store, None, &ears, &stop).await.unwrap().1
    };
    let heard = external(&w, 1_000_000_000_000, "Kode9", "Black Sun");
    w.s.submit(std::slice::from_ref(&heard)).await.unwrap();
    assert_eq!(scan().await, 0, "it isn't in the library");
    let mut f = file("Sync/black.opus", "Black Sun", 3, Codec::Opus);
    f.tags.artists = vec![chorus_store::testutil::artist("Kode9")];
    let (black, _) = add_file(store, &f).await;
    assert_eq!(scan().await, 1);
    assert_eq!(store.link_of(w.user, &heard.text.key()).await.unwrap().unwrap().recording, black);
    assert_eq!(scan().await, 0);
}

#[tokio::test]
async fn imports_are_stored_but_never_forwarded() {
    let w = world().await;
    let mut l = external(&w, 1_000_000_000_000, "Burial", "Archangel");
    l.origin = ListenOrigin::Imported { source: ImportSource::LastFm };
    w.s.submit(&[l]).await.unwrap();
    let sink = FakeSink::new(Sink::ListenBrainz, vec![]);
    let r = deliver_due(w.s.store(), &sink, UnixMs(i64::MAX / 2)).await.unwrap();
    assert_eq!(r.claimed, 0);
}

#[tokio::test]
async fn an_import_is_forwarded_when_asked_but_not_to_where_it_came_from() {
    let w = world().await;
    let mut l = external(&w, 1_000_000_000_000, "Burial", "Archangel");
    l.origin = ListenOrigin::Imported { source: ImportSource::LastFm };
    // Heard live: queued by itself.
    w.s.submit(&[external(&w, 1_000_100_000_000, "Burial", "Untrue")]).await.unwrap();
    // First imported without asking, then again asking.
    w.s.submit(std::slice::from_ref(&l)).await.unwrap();
    let wake = w.s.outbox_wake();
    wake.notified().await;
    let r = w.s.submit_import(&[l], &mut resolve::FindCache::default(), true).await.unwrap();
    assert!(matches!(r[..], [ListenInsert::Duplicate(_)]));
    tokio::time::timeout(std::time::Duration::from_secs(1), wake.notified()).await.expect("woken");
    let at = UnixMs(i64::MAX / 2);
    let lb = FakeSink::new(Sink::ListenBrainz, vec![]);
    assert_eq!(deliver_due(w.s.store(), &lb, at).await.unwrap().sent, 2);
    let lastfm = FakeSink::new(Sink::LastFm, vec![]);
    assert_eq!(deliver_due(w.s.store(), &lastfm, at).await.unwrap().sent, 1, "Last.fm has its own history");
}

/// A sink that answers from a script, one answer per call, and records what it was sent.
struct FakeSink {
    which: Sink,
    script: Mutex<Vec<Option<RetryClass>>>,
    calls: Mutex<Vec<usize>>,
    jobs: Mutex<Vec<Job>>,
}

impl FakeSink {
    fn new(which: Sink, script: Vec<Option<RetryClass>>) -> Self {
        Self { which, script: Mutex::new(script), calls: Mutex::default(), jobs: Mutex::default() }
    }
}

// The trait is async because real sinks do HTTP; the fake answers at once.
#[allow(clippy::unused_async_trait_impl)]
impl ScrobbleSink for FakeSink {
    fn sink(&self) -> Sink {
        self.which
    }

    async fn submit(
        &self,
        _account: chorus_domain::id::ScrobbleAccountId,
        listens: &[chorus_store::OutgoingListen],
    ) -> Vec<Outcome> {
        self.calls.lock().unwrap().push(listens.len());
        let next = {
            let mut s = self.script.lock().unwrap();
            if s.is_empty() { None } else { s.remove(0) }
        };
        let o = next.map_or(Outcome::Accepted, |class| Outcome::Refused { class, reason: "scripted".into() });
        vec![o; listens.len()]
    }

    async fn now_playing(&self, _user: UserId, _text: &ListenText) -> Result<(), RetryClass> {
        Ok(())
    }

    async fn run_job(&self, _account: chorus_domain::id::ScrobbleAccountId, job: &Job) -> Outcome {
        self.jobs.lock().unwrap().push(job.clone());
        let next = {
            let mut s = self.script.lock().unwrap();
            if s.is_empty() { None } else { s.remove(0) }
        };
        next.map_or(Outcome::Accepted, |class| Outcome::Refused { class, reason: "scripted".into() })
    }
}

/// Each like would wait out its own timeout, and the listens after them.
#[tokio::test]
async fn an_outage_is_not_asked_about_for_every_like() {
    let w = world().await;
    for i in 0..10 {
        let text = ListenText::new("Burial", &format!("Song {i}"), None).unwrap();
        w.s.set_like(w.user, LikeTarget::Text(Box::new(text)), Some(Feeling::Love)).await.unwrap();
    }
    let down = Some(RetryClass::Transient);
    let lastfm = FakeSink::new(Sink::LastFm, vec![down, down, None, down, down, down]);
    let t = super::now().0;
    let r = deliver_due(w.s.store(), &lastfm, UnixMs(t + 1_000)).await.unwrap();
    assert_eq!((r.jobs, r.sent, r.retrying), (10, 1, 9));
    assert_eq!(lastfm.jobs.lock().unwrap().len(), 6, "an answer between is no outage; three in a row are");
    let r = deliver_due(w.s.store(), &lastfm, UnixMs(t + 3_600_000)).await.unwrap();
    assert_eq!((r.jobs, r.sent), (9, 9), "none is lost");
}

#[tokio::test]
async fn the_outbox_survives_an_outage_and_sends_each_listen_once() {
    let w = world().await;
    let listens: Vec<NewListen> =
        (0..120).map(|i| external(&w, 1_000_000_000_000 + i * 1_000_000, "Burial", &format!("Track {i}"))).collect();
    w.s.submit(&listens).await.unwrap();
    // Last.fm takes 50 per request; the network is down for the first pass.
    let lastfm = FakeSink::new(Sink::LastFm, vec![Some(RetryClass::Transient); 3]);
    let t0 = super::now();
    let r = deliver_due(w.s.store(), &lastfm, UnixMs(t0.0 + 1_000)).await.unwrap();
    assert_eq!((r.claimed, r.retrying, r.sent), (120, 120, 0));
    // Review (session 004, night): after the first request failed as a whole, the user's other
    // batches get the same answer without a request (each used to wait out its own timeout,
    // stalling the pass, the other sink and shutdown for up to 30 s per batch).
    assert_eq!(*lastfm.calls.lock().unwrap(), [50]);
    lastfm.script.lock().unwrap().clear();
    // Nothing is due until the backoff passes.
    assert_eq!(deliver_due(w.s.store(), &lastfm, UnixMs(t0.0 + 2_000)).await.unwrap().claimed, 0);
    let later = UnixMs(t0.0 + 10 * 60_000);
    let r = deliver_due(w.s.store(), &lastfm, later).await.unwrap();
    assert_eq!((r.claimed, r.sent), (120, 120));
    assert_eq!(deliver_due(w.s.store(), &lastfm, UnixMs(i64::MAX / 2)).await.unwrap().claimed, 0, "never resent");
    // ListenBrainz refuses the token: everything waits for new credentials.
    let lb = FakeSink::new(Sink::ListenBrainz, vec![Some(RetryClass::Auth)]);
    let r = deliver_due(w.s.store(), &lb, later).await.unwrap();
    assert_eq!(r.held, 120);
    assert_eq!(deliver_due(w.s.store(), &lb, UnixMs(i64::MAX / 2)).await.unwrap().claimed, 0);
    let mut tx = w.s.store().write().await.unwrap();
    tx.release_held(chorus_store::sink_test_support::account_of(w.s.store(), w.user, Sink::ListenBrainz).await)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let r = deliver_due(w.s.store(), &lb, UnixMs(i64::MAX / 2)).await.unwrap();
    assert_eq!(r.sent, 120);
    assert_eq!(w.s.store().outbox_counts(Sink::ListenBrainz).await.unwrap(), [(DeliveryState::Sent, 120)]);
}

#[tokio::test]
async fn forwarded_listens_wake_the_outbox_and_new_tracks_are_reported_as_playing() {
    let w = world().await;
    let wake = w.s.outbox_wake();
    let mut playing = w.s.forward_now_playing(4);
    let now_ms = now().0;
    w.s.submit(&[external(&w, now_ms - 600_000, "Burial", "Archangel")]).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(1), wake.notified()).await.expect("woken by a live listen");

    let mut imported = external(&w, now_ms - 900_000, "Burial", "Etched Headplate");
    imported.origin = ListenOrigin::Imported { source: ImportSource::Spotify };
    w.s.submit(&[imported]).await.unwrap();
    let waited = tokio::time::timeout(std::time::Duration::from_millis(100), wake.notified()).await;
    assert!(waited.is_err(), "imports never wake the outbox");

    let np = |title: &str| NowPlaying {
        text: ListenText::new("Burial", title, None).unwrap(),
        device: w.phone,
        since: now(),
        track: None,
    };
    w.s.set_now_playing(w.user, np("Near Dark"));
    w.s.set_now_playing(w.user, np("Near Dark"));
    w.s.set_now_playing(w.user, np("Untrue"));
    let first = playing.recv().await.unwrap();
    assert_eq!((first.user, first.text.title()), (w.user, "Near Dark"));
    assert_eq!(playing.recv().await.unwrap().text.title(), "Untrue", "the repeat of Near Dark is not forwarded");
    assert!(playing.try_recv().is_err());
}

#[tokio::test]
async fn a_star_reaches_each_service_once_and_an_unstar_follows() {
    let w = world().await;
    let wake = w.s.outbox_wake();
    let r = w.s.star_track(w.user, w.track, true).await.unwrap();
    assert_eq!((r.recording, r.before, r.after, r.changed), (Some(w.recording), None, Some(Feeling::Love), true));
    tokio::time::timeout(std::time::Duration::from_secs(1), wake.notified()).await.expect("woken by a like");
    assert!(!w.s.star_track(w.user, w.track, true).await.unwrap().changed, "starring again changes nothing");
    let later = UnixMs(now().0 + 1_000);
    for sink in [Sink::ListenBrainz, Sink::LastFm] {
        let fake = FakeSink::new(sink, vec![]);
        let r = deliver_due(w.s.store(), &fake, later).await.unwrap();
        assert_eq!((r.jobs, r.sent), (1, 1), "{sink}");
        let jobs = fake.jobs.lock().unwrap().clone();
        let Job::Feedback { feeling, recording_mbid, artist, title } = &jobs[0] else { panic!("{jobs:?}") };
        assert_eq!(*feeling, Some(Feeling::Love));
        assert_eq!(recording_mbid.unwrap().to_string(), "4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e");
        assert_eq!((artist.as_deref(), title.as_deref()), (Some("Burial"), Some("Archangel")));
        assert_eq!(deliver_due(w.s.store(), &fake, UnixMs(i64::MAX / 2)).await.unwrap().claimed, 0, "never resent");
    }
    let r = w.s.star_track(w.user, w.track, false).await.unwrap();
    assert_eq!((r.before, r.after), (Some(Feeling::Love), None));
    let lb = FakeSink::new(Sink::ListenBrainz, vec![]);
    deliver_due(w.s.store(), &lb, UnixMs(now().0 + 1_000)).await.unwrap();
    assert!(matches!(lb.jobs.lock().unwrap()[..], [Job::Feedback { feeling: None, .. }]));
}

#[tokio::test]
async fn unstar_leaves_a_hate_and_text_likes_find_the_library() {
    let w = world().await;
    let hate = w.s.set_like(w.user, LikeTarget::Recording(w.recording), Some(Feeling::Hate)).await.unwrap();
    assert!(hate.changed);
    assert!(!w.s.star_track(w.user, w.track, false).await.unwrap().changed, "a hate is not a star");
    assert_eq!(w.s.store().feeling_about(w.user, w.recording).await.unwrap(), Some(Feeling::Hate));
    // A Last.fm love by text: the resolver finds the library recording.
    let text = ListenText::new("Burial", "Near Dark", None).unwrap();
    let r = w.s.set_like(w.user, LikeTarget::Text(Box::new(text)), Some(Feeling::Love)).await.unwrap();
    assert!(r.recording.is_some());
    // One the library doesn't have stays unlinked but is still forwarded.
    let text = ListenText::new("Kode9", "Black Sun", None).unwrap();
    let r = w.s.set_like(w.user, LikeTarget::Text(Box::new(text)), Some(Feeling::Love)).await.unwrap();
    assert_eq!(r.recording, None);
    assert_eq!(w.s.store().unlinked_likes(w.user, 0, 10).await.unwrap().len(), 1);
    let lfm = FakeSink::new(Sink::LastFm, vec![]);
    let rep = deliver_due(w.s.store(), &lfm, UnixMs(now().0 + 1_000)).await.unwrap();
    assert_eq!(rep.jobs, 3);
    // The same track arrives in the library: the sweep after a scan links the like.
    add_file(w.s.store(), &{
        let mut f = file("Sync/black.opus", "Black Sun", 3, Codec::Opus);
        f.tags.artists = vec![chorus_store::testutil::artist("Kode9")];
        f
    })
    .await;
    assert_eq!(super::likes::link_unlinked_likes(w.s.store(), w.user, 100).await.unwrap(), 1);
    assert_eq!(w.s.store().unlinked_likes(w.user, 0, 10).await.unwrap().len(), 0);
}

#[tokio::test]
async fn a_deleted_listen_is_deleted_at_listenbrainz_only_if_it_had_it() {
    let w = world().await;
    let ids =
        w.s.submit(&[
            external(&w, 1_700_000_000_000, "Burial", "Archangel"),
            external(&w, 1_700_000_900_000, "Burial", "Untrue"),
        ])
        .await
        .unwrap();
    // Only the first reaches ListenBrainz before the deletes; Last.fm gets both.
    let at = UnixMs(now().0 + 1_000);
    let lfm = FakeSink::new(Sink::LastFm, vec![]);
    deliver_due(w.s.store(), &lfm, at).await.unwrap();
    let mut tx = w.s.store().write().await.unwrap();
    let claimed = tx.claim_due(Sink::ListenBrainz, at, 1, 1_000).await.unwrap();
    tx.settle(
        claimed[0].listen.id,
        claimed[0].account,
        &claimed[0].delivery.clone().after(Outcome::Accepted, at),
        None,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let done = w.s.delete_listen(w.user, ids[0].id().unwrap()).await.unwrap().unwrap();
    let protocols = |v: &[chorus_store::AccountRef]| v.iter().map(|a| a.protocol).collect::<Vec<_>>();
    assert_eq!(
        (protocols(&done.deleting_at), protocols(&done.kept_at)),
        (vec![Sink::ListenBrainz], vec![Sink::LastFm])
    );
    let done = w.s.delete_listen(w.user, ids[1].id().unwrap()).await.unwrap().unwrap();
    assert_eq!(done.deleting_at.len(), 0, "never sent to ListenBrainz: nothing to delete there");
    assert!(w.s.delete_listen(w.user, ids[1].id().unwrap()).await.unwrap().is_none(), "already gone");
    let lb = FakeSink::new(Sink::ListenBrainz, vec![]);
    let r = deliver_due(w.s.store(), &lb, UnixMs(now().0 + 1_000)).await.unwrap();
    assert_eq!((r.claimed, r.jobs, r.sent), (1, 1, 1), "one delete, and the undelivered listen went with its row");
    assert!(matches!(&lb.jobs.lock().unwrap()[..], [Job::DeleteListen { title, .. }] if title == "Archangel"));

    // Q15: a client sending a deleted listen again is ignored (the tombstone), 20 s off or not;
    // a later play of the same song still counts.
    let again = w.s.submit(&[external(&w, 1_700_000_000_000, "Burial", "Archangel")]).await.unwrap();
    assert_eq!(again, [ListenInsert::Tombstoned]);
    let near = w.s.submit(&[external(&w, 1_700_000_020_000, "Burial", "Archangel")]).await.unwrap();
    assert_eq!(near, [ListenInsert::Tombstoned]);
    let later = w.s.submit(&[external(&w, 1_700_000_300_000, "Burial", "Archangel")]).await.unwrap();
    assert!(matches!(later[..], [ListenInsert::Inserted(_)]), "{later:?}");
}

/// What happens to the account or the listen while a request to the service is on the wire.
#[derive(Clone, Copy)]
enum Meanwhile {
    /// The person deletes the listen being sent.
    Deleted,
    /// The person stores a new credential.
    NewCredential,
}

/// A sink during whose request something happens, and which then answers `answer`.
struct SlowSink<'a> {
    w: &'a World,
    meanwhile: Meanwhile,
    answer: Outcome,
    jobs: Mutex<Vec<Job>>,
}

impl SlowSink<'_> {
    async fn happen(&self) {
        match self.meanwhile {
            Meanwhile::Deleted => {
                let sent = self.w.s.store().recent_listens(self.w.user, ListenRange::Latest, 1).await.unwrap();
                let done = self.w.s.delete_listen(self.w.user, sent[0].id).await.unwrap().unwrap();
                assert!(done.deleting_at.is_empty(), "no acknowledgement yet");
            }
            Meanwhile::NewCredential => {
                let mut tx = self.w.s.store().write().await.unwrap();
                chorus_store::sink_test_support::add_account(&mut tx, self.w.user, Sink::ListenBrainz).await;
                tx.commit().await.unwrap();
            }
        }
    }
}

impl ScrobbleSink for SlowSink<'_> {
    fn sink(&self) -> Sink {
        Sink::ListenBrainz
    }

    async fn submit(
        &self,
        _account: chorus_domain::id::ScrobbleAccountId,
        listens: &[chorus_store::OutgoingListen],
    ) -> Vec<Outcome> {
        self.happen().await;
        vec![self.answer.clone(); listens.len()]
    }

    async fn now_playing(&self, _user: UserId, _text: &ListenText) -> Result<(), RetryClass> {
        self.happen().await;
        Ok(())
    }

    async fn run_job(&self, _account: chorus_domain::id::ScrobbleAccountId, job: &Job) -> Outcome {
        self.jobs.lock().unwrap().push(job.clone());
        if matches!(self.meanwhile, Meanwhile::NewCredential) {
            self.happen().await;
        }
        self.answer.clone()
    }
}

/// A listen deleted while ListenBrainz is taking it is deleted there too [G-048], and the next
/// listen (which would get the deleted one's row id again) still goes out.
#[tokio::test]
async fn a_listen_deleted_while_being_sent_is_deleted_there_too() {
    let w = world().await;
    let old = w.s.submit(&[external(&w, 1_700_000_000_000, "Burial", "Archangel")]).await.unwrap();
    let slow = SlowSink { w: &w, meanwhile: Meanwhile::Deleted, answer: Outcome::Accepted, jobs: Mutex::default() };
    let r = deliver_due(w.s.store(), &slow, UnixMs(now().0 + 1_000)).await.unwrap();
    assert_eq!((r.claimed, r.stale, r.jobs, r.sent), (2, 1, 1, 1), "the listen, then its delete");
    assert!(matches!(&slow.jobs.lock().unwrap()[..], [Job::DeleteListen { title, .. }] if title == "Archangel"));
    let new = w.s.submit(&[external(&w, 1_700_000_900_000, "Burial", "Untrue")]).await.unwrap();
    assert_ne!(new[0].id(), old[0].id(), "a listen's id is never used again");
    let lb = FakeSink::new(Sink::ListenBrainz, vec![]);
    let r = deliver_due(w.s.store(), &lb, UnixMs(now().0 + 1_000)).await.unwrap();
    assert_eq!((r.claimed, r.sent), (1, 1));
}

/// The service refuses the old token after the person already stored a new one: the delivery goes
/// again with the new one, instead of waiting for a credential nobody will be asked for.
#[tokio::test]
async fn an_answer_about_a_replaced_credential_holds_nothing() {
    let w = world().await;
    w.s.submit(&[external(&w, 1_700_000_000_000, "Burial", "Archangel")]).await.unwrap();
    let refused = Outcome::Refused { class: RetryClass::Auth, reason: "bad token".into() };
    let slow = SlowSink { w: &w, meanwhile: Meanwhile::NewCredential, answer: refused, jobs: Mutex::default() };
    let r = deliver_due(w.s.store(), &slow, UnixMs(now().0 + 1_000)).await.unwrap();
    assert_eq!((r.claimed, r.held, r.retrying), (1, 0, 1));
    let lb = FakeSink::new(Sink::ListenBrainz, vec![]);
    let r = deliver_due(w.s.store(), &lb, UnixMs(now().0 + 1_000)).await.unwrap();
    assert_eq!((r.claimed, r.sent), (1, 1));
    // Jobs follow the same rule.
    w.s.star_track(w.user, w.track, true).await.unwrap();
    let r = deliver_due(w.s.store(), &slow, UnixMs(now().0 + 1_000)).await.unwrap();
    assert_eq!((r.jobs, r.held, r.retrying), (1, 0, 1));
    let r = deliver_due(w.s.store(), &lb, UnixMs(now().0 + 1_000)).await.unwrap();
    assert_eq!((r.jobs, r.sent), (1, 1));
}

/// Open question 25: an import resolves each distinct text once (`FindCache`), and that gives
/// exactly what resolving every listen did: the same links found, the same listens stored.
#[tokio::test]
async fn cached_lookups_match_the_per_listen_path() {
    let mbid = Mbid::parse("4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e").unwrap();
    let variants = |w: &World, i: i64| {
        let at = 1_000_000_000_000 + i * 600_000;
        let mut l = match i % 6 {
            0 => external(w, at, "Burial", "Near Dark"),
            1 => external(w, at, "BURIAL", "near dark!"),
            2 | 3 => external(w, at, "Burial", "Archangel"),
            4 => external(w, at, "Burial", "Kindred"),
            _ => external(w, at, "Burial", "Archangel (Remastered)"),
        };
        if i % 6 == 3 || i % 6 == 5 {
            l.text.recording_mbid = Some(mbid);
        }
        l.origin = ListenOrigin::Imported { source: ImportSource::ListenBrainz };
        l
    };
    let (a, b) = (world().await, world().await);
    let listens_a: Vec<NewListen> = (0..300).map(|i| variants(&a, i)).collect();
    let listens_b: Vec<NewListen> = (0..300).map(|i| variants(&b, i)).collect();

    // The lookups themselves agree, one by one.
    let mut cache = resolve::FindCache::default();
    for l in &listens_a {
        let per_listen = resolve::find(a.s.store(), &l.text).await.unwrap();
        assert_eq!(cache.find(a.s.store(), &l.text).await.unwrap(), per_listen, "{:?}", l.text);
    }
    assert_eq!((cache.misses, cache.hits), (5, 295), "one library lookup per distinct text");

    // And so does what gets stored: the same batches through one cache, or each listen looked up
    // (`submit`). Same batches on both sides: batching itself matters, since a key linked in an
    // earlier batch is not looked up again (`link_of`), so a later listen's MBID doesn't upgrade it.
    let mut cache = resolve::FindCache::default();
    for batch in listens_a.chunks(50) {
        a.s.submit_with(batch, &mut cache).await.unwrap();
    }
    for batch in listens_b.chunks(50) {
        b.s.submit(batch).await.unwrap();
    }
    let (sa, sb) = (stored_summary(&a).await, stored_summary(&b).await);
    assert_eq!(sa.len(), 300);
    // Recording ids are the same in both worlds (same files added in the same order).
    assert_eq!(sa, sb);
}

/// Each stored listen: time, title, recording, and its key's link.
async fn stored_summary(w: &World) -> Vec<(UnixMs, String, Option<RecordingId>, Option<(LinkMethod, RecordingId)>)> {
    let mut out = Vec::new();
    for l in w.s.store().recent_listens(w.user, ListenRange::Latest, 1_000).await.unwrap() {
        let link = w.s.store().link_of(w.user, &l.text.key()).await.unwrap();
        out.push((l.at, l.text.title().to_owned(), l.recording, link.map(|k| (k.method, k.recording))));
    }
    out
}

/// A backlog bigger than one pass says so (`full`), so the delivery task passes again at once
/// instead of waiting its interval (measured: 10k pending listens took 30 s, 5,000 per interval).
#[tokio::test]
async fn a_pass_that_hits_its_limit_asks_for_another() {
    let w = world().await;
    let n = i64::from(super::outbox::PASS_LIMIT) + 1;
    let listens: Vec<NewListen> = (0..n)
        .map(|i| {
            let mut l = external(&w, 1_000_000_000_000 + i * 1_000_000, "Burial", "Archangel");
            l.recording = Some(w.recording); // known recording: no resolver work in this test
            l
        })
        .collect();
    for chunk in listens.chunks(1_000) {
        w.s.submit(chunk).await.unwrap();
    }
    let lb = FakeSink::new(Sink::ListenBrainz, Vec::new());
    let later = UnixMs(now().0 + 1_000);
    let r = deliver_due(w.s.store(), &lb, later).await.unwrap();
    assert_eq!((r.sent, r.full), (super::outbox::PASS_LIMIT as usize, true));
    let r = deliver_due(w.s.store(), &lb, later).await.unwrap();
    assert_eq!((r.sent, r.full), (1, false));
}
