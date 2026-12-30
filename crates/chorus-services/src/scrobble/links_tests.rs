//! The MusicBrainz step (with a scripted MusicBrainz) and link management, against a real
//! temporary store.

use std::sync::Mutex;

use chorus_domain::audio::Codec;
use chorus_domain::change::Change;
use chorus_domain::id::{Id, Isrc, Mbid, RecordingId, UserId};
use chorus_domain::like::{Feeling, LikeTarget};
use chorus_domain::link::{Link, LinkMethod, StreamLookup};
use chorus_domain::matching::MbRecording;
use chorus_domain::outbox::{Job, Sink};
use chorus_domain::retry::RetryClass;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::testutil::{add_file, file, store};
use chorus_store::{KeptGuess, ListenRange, MbCached, NewEntry, Place, RetryBefore};

use super::musicbrainz::{LookupError, RecordingLookup, SweepReport, link_cached, sweep_user};
use super::*;

const ARCHANGEL_MBID: &str = "4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e";
const OTHER_MBID: &str = "9d6d2a0e-7c35-4a51-9a3d-1f0d6b1f8f10";
const KINDRED: &str = "1a2b3c4d-0000-4000-8000-00000000abcd";

/// A MusicBrainz that answers every search with `hits` (or fails), counting calls.
struct FakeMb {
    hits: Vec<MbRecording>,
    fail: Option<RetryClass>,
    calls: Mutex<Vec<String>>,
}

impl FakeMb {
    fn new(hits: Vec<MbRecording>) -> Self {
        Self { hits, fail: None, calls: Mutex::new(Vec::new()) }
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn answer<T>(&self, call: String, ok: T) -> Result<T, LookupError> {
        self.calls.lock().unwrap().push(call);
        match self.fail {
            Some(class) => Err(LookupError { class, message: "MusicBrainz answered 503".to_owned() }),
            None => Ok(ok),
        }
    }
}

// Answers are ready at once; the trait's methods are async for the real client.
#[allow(clippy::unused_async_trait_impl)]
impl RecordingLookup for FakeMb {
    async fn search(&self, artist: &str, title: &str) -> Result<Vec<MbRecording>, LookupError> {
        self.answer(format!("search {artist} / {title}"), self.hits.clone())
    }
    async fn recording(
        &self,
        mbid: Mbid<chorus_domain::entity::Recording>,
    ) -> Result<Option<MbRecording>, LookupError> {
        self.answer(format!("recording {mbid}"), self.hits.iter().find(|h| h.mbid == mbid).cloned())
    }
    async fn recordings(
        &self,
        mbids: &[Mbid<chorus_domain::entity::Recording>],
    ) -> Result<Vec<MbRecording>, LookupError> {
        let found = self.hits.iter().filter(|h| mbids.contains(&h.mbid)).cloned().collect();
        self.answer(format!("recordings {}", mbids.len()), found)
    }
    async fn by_isrc(&self, isrc: &Isrc) -> Result<Vec<MbRecording>, LookupError> {
        self.answer(
            format!("isrc {}", isrc.as_str()),
            self.hits.iter().filter(|h| h.isrcs.contains(isrc)).cloned().collect(),
        )
    }
}

fn mb_hit(mbid: &str, artist: &str, title: &str, secs: u64, isrc: Option<&str>) -> MbRecording {
    MbRecording {
        mbid: Mbid::parse(mbid).unwrap(),
        title: title.to_owned(),
        artist: artist.to_owned(),
        length: Some(DurationMs(secs * 1000)),
        releases: vec!["Untrue".to_owned()],
        isrcs: isrc.map(|i| vec![Isrc::parse(i).unwrap()]).unwrap_or_default(),
        known_as: vec![vec![artist.to_owned()]],
    }
}

struct World {
    s: Scrobbles,
    user: UserId,
    pano: DeviceId,
    /// "Burial – Archangel", 200 s, ISRC GBAYE0601498, no MBID in the library.
    archangel: RecordingId,
    /// "Burial – Near Dark", MBID OTHER_MBID.
    near_dark: RecordingId,
    _dir: tempfile::TempDir,
}

async fn world() -> World {
    let (store, dir) = store().await;
    let mut f = file("Sync/archangel.opus", "Archangel", 1, Codec::Opus);
    f.tags.isrcs = vec![Isrc::parse("GBAYE0601498").unwrap()];
    let (archangel, _) = add_file(&store, &f).await;
    let mut f = file("Sync/near.opus", "Near Dark", 2, Codec::Opus);
    f.tags.recording_mbid = Some(Mbid::parse(OTHER_MBID).unwrap());
    let (near_dark, _) = add_file(&store, &f).await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let k = chorus_domain::device::DeviceKind::Scrobbler;
    let pano = tx.create_device(user, "pano", k, k.default_scopes(), false).await.unwrap();
    chorus_store::sink_test_support::add_account(&mut tx, user, Sink::ListenBrainz).await;
    tx.commit().await.unwrap();
    World { s: Scrobbles::new(store), user, pano, archangel, near_dark, _dir: dir }
}

async fn listen(w: &World, at: i64, artist: &str, title: &str, secs: Option<u64>) -> ListenText {
    heard_by(w, w.user, at, artist, title, secs).await
}

async fn heard_by(w: &World, user: UserId, at: i64, artist: &str, title: &str, secs: Option<u64>) -> ListenText {
    let mut text = ListenText::new(artist, title, None).unwrap();
    text.duration = secs.map(|s| DurationMs(s * 1000));
    let l = NewListen {
        user,
        at: UnixMs(at),
        text: text.clone(),
        origin: ListenOrigin::External { client: w.pano },
        recording: None,
    };
    w.s.submit(&[l]).await.unwrap();
    text
}

/// 1,849 of the owner's unlinked songs came with an MBID (2026-12-16), asked about one by one.
#[tokio::test]
async fn texts_with_an_mbid_are_asked_about_together() {
    let w = world().await;
    let submit = async |at: i64, title: &str, mbid: &str| {
        let mut text = ListenText::new("Someone", title, None).unwrap();
        text.recording_mbid = Some(Mbid::parse(mbid).unwrap());
        let origin = ListenOrigin::External { client: w.pano };
        let l = NewListen { user: w.user, at: UnixMs(at), text, origin, recording: None };
        w.s.submit(&[l]).await.unwrap();
    };
    let unknown = "0b0e2a4c-1111-4222-8333-944455556666";
    submit(1_700_000_000_000, "First", ARCHANGEL_MBID).await;
    submit(1_700_000_100_000, "Second", unknown).await;
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Someone", "First", 200, None)]);
    let r = sweep_user(w.s.store(), &mb, w.user, 10).await.unwrap();
    assert_eq!((r.looked_up, r.matched, r.no_match), (2, 1, 1));
    let calls = mb.calls();
    assert_eq!(calls[..2], ["recordings 2".to_owned(), format!("recording {unknown}")], "the missing one by itself");
}

#[tokio::test]
async fn musicbrainz_links_a_decorated_title_through_its_isrc_and_never_asks_twice() {
    let w = world().await;
    let store = w.s.store();
    // The library steps can't: "(2007 Remaster)" is not the library's title, nor is it as long.
    let text = listen(&w, 1_700_000_000_000, "Burial", "Archangel (2007 Remaster)", Some(207)).await;
    assert!(store.link_of(w.user, &text.key()).await.unwrap().is_none());
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Burial", "Archangel", 206, Some("GBAYE0601498"))]);
    let r = sweep_user(store, &mb, w.user, 10).await.unwrap();
    assert_eq!((r.looked_up, r.matched, r.linked, r.stopped), (1, 1, 1, None));
    assert_eq!(mb.calls(), ["search Burial / Archangel (2007 Remaster)"]);
    let link = store.link_of(w.user, &text.key()).await.unwrap().unwrap();
    assert_eq!((link.recording, link.method), (w.archangel, LinkMethod::MusicBrainz));
    let review = store.links_for_review(w.user).await.unwrap();
    assert!(review[0].why.contains("its ISRC GBAYE0601498 is on one library recording"), "{}", review[0].why);
    assert!(review[0].confidence < 0.9 && review[0].confidence > 0.7, "{}", review[0].confidence);
    // Cached: another pass asks nothing.
    let r = sweep_user(store, &mb, w.user, 10).await.unwrap();
    assert_eq!(r.looked_up, 0);
    assert_eq!(mb.calls().len(), 1);
    // The listens show the recording.
    let listens = store.recent_listens(w.user, ListenRange::Latest, 5).await.unwrap();
    assert_eq!(listens[0].recording, Some(w.archangel));
}

#[tokio::test]
async fn a_miss_is_cached_with_a_backoff_and_a_failure_is_not_cached() {
    let w = world().await;
    let store = w.s.store();
    let text = listen(&w, 1_700_000_000_000, "Unknown Band", "Nothing Like It", None).await;
    let mut down = FakeMb::new(vec![]);
    down.fail = Some(RetryClass::Transient);
    let r = sweep_user(store, &down, w.user, 10).await.unwrap();
    assert_eq!(r.looked_up, 0);
    assert!(r.stopped.is_some(), "the pass stops when MusicBrainz is down");
    assert_eq!(store.mb_cached(&text.key()).await.unwrap(), None, "a failure is not an answer");

    let empty = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Burial", "Archangel", 200, None)]);
    let r = sweep_user(store, &empty, w.user, 10).await.unwrap();
    assert_eq!((r.looked_up, r.no_match), (1, 1));
    match store.mb_cached(&text.key()).await.unwrap() {
        Some(MbCached::NoMatch { misses: 1, check_again_at }) => {
            let wait = check_again_at.0 - now().0;
            assert!((23 * 3_600_000..=24 * 3_600_000).contains(&wait), "a day: {wait}");
        }
        other => panic!("{other:?}"),
    }
    sweep_user(store, &empty, w.user, 10).await.unwrap();
    assert_eq!(empty.calls().len(), 1, "not asked again before the wait is over");
}

/// Only the most listened texts MusicBrainz knows were looked for in the library again.
#[tokio::test]
async fn cached_matches_are_checked_to_the_last_page() {
    let w = world().await;
    let store = w.s.store();
    listen(&w, 1_700_000_000_000, "Burial", "Ghost Hardware", Some(293)).await;
    listen(&w, 1_700_000_600_000, "Burial", "Ghost Hardware", Some(293)).await;
    let text = listen(&w, 1_700_001_200_000, "Burial", "Kindred", Some(690)).await;
    let hits = [(ARCHANGEL_MBID, "Ghost Hardware", 293), (KINDRED, "Kindred", 690)];
    let mb = FakeMb::new(hits.iter().map(|(id, title, secs)| mb_hit(id, "Burial", title, *secs, None)).collect());
    assert_eq!(sweep_user(store, &mb, w.user, 10).await.unwrap().matched, 2);
    let mut f = file("Sync/kindred.opus", "Kindred", 3, Codec::Opus);
    f.tags.recording_mbid = Some(Mbid::parse(KINDRED).unwrap());
    f.duration = Some(DurationMs(690_000));
    let (kindred, _) = add_file(store, &f).await;
    let mut r = SweepReport::default();
    link_cached(store, w.user, 1, &mut r).await.unwrap();
    assert_eq!(r.linked, 1);
    assert_eq!(store.link_of(w.user, &text.key()).await.unwrap().unwrap().recording, kindred);
}

/// The backlog (owner, 2026-12-15: about 3,000 songs "being identified") is asked about most listened
/// first, pass after pass, until a pass finds nothing left to ask.
#[tokio::test]
async fn a_backlog_drains_the_most_listened_first() {
    let w = world().await;
    let store = w.s.store();
    listen(&w, 1_700_000_000_000, "Band", "Once", None).await;
    for n in 0..3 {
        listen(&w, 1_700_000_600_000 + n * 600_000, "Band", "Often", None).await;
    }
    listen(&w, 1_700_009_000_000, "Band", "Again", None).await;
    let mb = FakeMb::new(vec![]);
    let first = sweep_user(store, &mb, w.user, 2).await.unwrap();
    assert!(first.is_full(2), "{first:?}");
    assert!(mb.calls()[0].ends_with("Often"), "{:?}", mb.calls());
    let second = sweep_user(store, &mb, w.user, 2).await.unwrap();
    assert_eq!((second.looked_up, second.is_full(2)), (1, false), "nothing left to ask: the sweep waits");
}

/// A stream look-up waits for MusicBrainz's answer (the length) when others are ready, and one that
/// broke off is due again long before one that was answered.
#[tokio::test]
async fn streams_are_looked_up_after_musicbrainz_and_a_failure_is_retried_sooner() {
    let w = world().await;
    let store = w.s.store();
    let often = listen(&w, 1_700_000_000_000, "Band", "Often", None).await;
    listen(&w, 1_700_000_600_000, "Band", "Often", None).await;
    let known = listen(&w, 1_700_001_200_000, "Band", "Known", None).await;
    let due = async |retry: RetryBefore| {
        let due = store.texts_to_look_up(retry, 10).await.unwrap();
        due.into_iter().map(|t| t.key).collect::<Vec<_>>()
    };
    let (long_ago, later) = (UnixMs(0), UnixMs(i64::MAX));
    let mut tx = store.write().await.unwrap();
    tx.put_mb_miss(&known.key()).await.unwrap();
    tx.commit().await.unwrap();
    let never = RetryBefore { answered: long_ago, failed: long_ago };
    assert_eq!(due(never).await, [known.key(), often.key()]);
    let mut tx = store.write().await.unwrap();
    tx.note_text_lookup(w.user, &known.key(), StreamLookup::NoResult).await.unwrap();
    tx.note_text_lookup(w.user, &often.key(), StreamLookup::Failed).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(due(never).await, [] as [chorus_domain::listen::MessyKey; 0]);
    assert_eq!(due(RetryBefore { answered: long_ago, failed: later }).await, [often.key()]);
}

/// Thousands brought from elsewhere wait for years; what somebody hears now is what they look for.
#[tokio::test]
async fn what_was_played_in_the_last_year_is_looked_up_first() {
    let w = world().await;
    for i in 0..3 {
        listen(&w, 1_500_000_000_000 + i * 600_000, "Band", "Of Old", None).await;
    }
    let lately = listen(&w, crate::scrobble::now().0 - 86_400_000, "Band", "Of Late", None).await;
    let never = RetryBefore { answered: UnixMs(0), failed: UnixMs(0) };
    let due = w.s.store().texts_to_look_up(never, 10).await.unwrap();
    assert_eq!(due.len(), 2);
    assert_eq!(due[0].key, lately.key());
}

#[tokio::test]
async fn a_cached_match_links_once_the_library_has_the_recording() {
    let w = world().await;
    let store = w.s.store();
    let text = listen(&w, 1_700_000_000_000, "Burial", "Kindred", Some(200)).await;
    let mb = FakeMb::new(vec![mb_hit(KINDRED, "Burial", "Kindred", 200, None)]);
    let r = sweep_user(store, &mb, w.user, 10).await.unwrap();
    assert_eq!((r.matched, r.linked), (1, 0), "MusicBrainz knows it; the library doesn't yet");
    let mut f = file("Sync/kindred.opus", "Kindred", 3, Codec::Opus);
    f.tags.recording_mbid = Some(Mbid::parse(KINDRED).unwrap());
    let (kindred, _) = add_file(store, &f).await;
    // The library text step would find it too; the cache must link it without asking again.
    let r = sweep_user(store, &mb, w.user, 10).await.unwrap();
    assert_eq!((r.looked_up, r.linked), (0, 1));
    assert_eq!(mb.calls().len(), 1);
    let link = store.link_of(w.user, &text.key()).await.unwrap().unwrap();
    assert_eq!((link.recording, link.method), (kindred, LinkMethod::MusicBrainz));
    // A later library-text resolution is stronger and replaces it.
    assert!(resolve::link_text(store, w.user, &text).await.unwrap());
    assert_eq!(store.link_of(w.user, &text.key()).await.unwrap().unwrap().method, LinkMethod::LibraryText);
}

#[tokio::test]
async fn a_manual_link_relinks_every_listen_logs_it_and_is_never_overwritten() {
    let w = world().await;
    let store = w.s.store();
    let a = listen(&w, 1_700_000_000_000, "Burial", "Arch Angel", None).await;
    listen(&w, 1_700_000_600_000, "Burial", "Arch Angel", None).await;
    let (groups, progress) = w.s.unlinked(w.user, None, 10, 0).await.unwrap();
    assert_eq!((progress.unlinked(), groups.len(), groups[0].listens), (1, 1, 2));
    let seq = *store.subscribe().borrow();
    let done = w.s.link_key(w.user, &a.key(), w.archangel, "owner").await.unwrap().unwrap();
    assert_eq!((done.before, done.listens), (None, 2));
    assert!(*store.subscribe().borrow() > seq, "the relink is in the change log");
    let changes = store.changes_since(w.user, seq, 10).await.unwrap();
    assert_eq!(changes.iter().filter(|c| matches!(c.change, Change::Listen { .. })).count(), 2);
    let listens = store.recent_listens(w.user, ListenRange::Latest, 5).await.unwrap();
    assert!(listens.iter().all(|l| l.recording == Some(w.archangel)));
    assert_eq!(w.s.unlinked(w.user, None, 10, 0).await.unwrap().1.unlinked(), 0);
    // Neither the resolver nor MusicBrainz moves a person's link.
    let mb = FakeMb::new(vec![mb_hit(OTHER_MBID, "Burial", "Arch Angel", 200, None)]);
    sweep_user(store, &mb, w.user, 10).await.unwrap();
    assert!(mb.calls().is_empty(), "linked keys aren't looked up");
    let mut tx = store.write().await.unwrap();
    let guess = chorus_domain::link::Link::new(w.near_dark, LinkMethod::Mbid, "a guess").unwrap();
    assert!(!tx.link_key(w.user, &a.key(), &guess).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(store.link_of(w.user, &a.key()).await.unwrap().unwrap().method, LinkMethod::Manual);
    // Unknown keys and recordings are refused.
    let nothing = ListenText::new("x", "y", None).unwrap().key();
    assert_eq!(w.s.link_key(w.user, &nothing, w.archangel, "owner").await.unwrap(), None);
    assert!(matches!(
        w.s.link_key(w.user, &a.key(), Id::from_raw(999), "owner").await,
        Err(ScrobbleError::UnknownRecording(999))
    ));
}

#[tokio::test]
async fn unlinking_can_keep_the_resolver_away_or_let_it_try_again() {
    let w = world().await;
    let store = w.s.store();
    let t = listen(&w, 1_700_000_000_000, "Burial", "Near Dark", None).await;
    assert_eq!(store.link_of(w.user, &t.key()).await.unwrap().unwrap().method, LinkMethod::LibraryText);
    let done = w.s.unlink_key(w.user, &t.key(), true).await.unwrap().unwrap();
    assert_eq!((done.before, done.listens), (Some(w.near_dark), 1));
    let r = w.s.resolve_now(w.user).await.unwrap();
    assert_eq!((r.linked, r.musicbrainz), (0, false));
    assert!(store.link_of(w.user, &t.key()).await.unwrap().is_none(), "kept unlinked");
    let (groups, _) = w.s.unlinked(w.user, None, 10, 0).await.unwrap();
    assert!(groups[0].kept_unlinked);
    // A new listen of the same text doesn't link either.
    listen(&w, 1_700_001_000_000, "Burial", "Near Dark", None).await;
    assert!(store.link_of(w.user, &t.key()).await.unwrap().is_none());
    // Without `keep`, the resolver may link it again.
    w.s.unlink_key(w.user, &t.key(), false).await.unwrap().unwrap();
    assert_eq!(w.s.resolve_now(w.user).await.unwrap().linked, 1);
    assert_eq!(store.link_of(w.user, &t.key()).await.unwrap().unwrap().recording, w.near_dark);
}

#[tokio::test]
async fn suspicious_links_are_scored_and_a_confirmation_takes_one_off_the_list() {
    let w = world().await;
    let store = w.s.store();
    let mut f = file("Sync/feat.opus", "Gimme Sympathy", 4, Codec::Opus);
    f.tags.artists = vec![
        chorus_store::TagArtist { name: "Metric".into(), join: " feat. ".into(), mbid: None },
        chorus_store::TagArtist { name: "Lou Reed".into(), join: String::new(), mbid: None },
    ];
    let (gimme, _) = add_file(store, &f).await;
    // Only the guest is missing: clear, so nobody is asked (owner, 2026-12-14).
    let mut other = file("Sync/feat2.opus", "Help I'm Alive", 5, Codec::Opus);
    other.tags.artists.clone_from(&f.tags.artists);
    add_file(store, &other).await;
    let clear = listen(&w, 1_700_000_300_000, "Metric", "Help I'm Alive", None).await;
    assert!(store.link_of(w.user, &clear.key()).await.unwrap().is_some());
    // The same, but a minute longer, and an id says that it is this one.
    let main_artist = listen(&w, 1_700_000_000_000, "Metric", "Gimme Sympathy", Some(260)).await;
    let mut tx = store.write().await.unwrap();
    let told = Link::new(gimme, LinkMethod::Mbid, "an id").unwrap();
    assert!(tx.link_key(w.user, &main_artist.key(), &told).await.unwrap());
    tx.commit().await.unwrap();
    let exact = listen(&w, 1_700_000_600_000, "Burial", "Near Dark", Some(200)).await;
    assert_eq!(store.link_of(w.user, &main_artist.key()).await.unwrap().unwrap().recording, gimme);
    let s = w.s.suspicious(w.user, links::SUSPICIOUS_BELOW, 10).await.unwrap();
    assert_eq!(s.len(), 1, "{s:?}");
    assert_eq!(w.s.suspicious(w.user, links::SUSPICIOUS_BELOW, 10).await.unwrap(), s, "and from memory");
    assert_eq!(s[0].link.key, main_artist.key());
    assert!(s[0].score.why.contains("artist exact without decorations"), "{}", s[0].score.why);
    assert!(s.iter().all(|x| x.link.key != exact.key() && x.link.key != clear.key()));
    // One read of all the songs says of each what the read of one does.
    let facts = store.facts_for_review(w.user).await.unwrap();
    assert_eq!(facts.len(), 3);
    for (id, f) in &facts {
        assert_eq!(store.recording_facts(*id).await.unwrap().as_ref(), Some(f));
    }
    // Confirmed: a manual link to the same recording.
    w.s.link_key(w.user, &main_artist.key(), gimme, "owner").await.unwrap().unwrap();
    assert_eq!(w.s.suspicious(w.user, links::SUSPICIOUS_BELOW, 10).await.unwrap().len(), 0);
}

#[tokio::test]
async fn likes_follow_a_manual_link_and_listenbrainz_hears_the_mbid() {
    let w = world().await;
    let store = w.s.store();
    let text = listen(&w, 1_700_000_000_000, "Burial", "Near Dark (live)", None).await;
    // Loved on Pano before chorus knew the track: by text, LB can't take it (no MBID).
    w.s.set_like(w.user, LikeTarget::Text(Box::new(text.clone())), Some(Feeling::Love)).await.unwrap();
    let jobs =
        store.jobs(chorus_store::sink_test_support::account_of(store, w.user, Sink::ListenBrainz).await).await.unwrap();
    assert!(matches!(&jobs[0].job, Job::Feedback { recording_mbid: None, .. }));
    // A person links the text to Near Dark, which has an MBID: the like follows and LB gets it.
    let done = w.s.link_key(w.user, &text.key(), w.near_dark, "owner").await.unwrap().unwrap();
    assert_eq!(done.listens, 1);
    assert_eq!(store.feeling_about(w.user, w.near_dark).await.unwrap(), Some(Feeling::Love));
    let jobs =
        store.jobs(chorus_store::sink_test_support::account_of(store, w.user, Sink::ListenBrainz).await).await.unwrap();
    let mbids: Vec<_> = jobs
        .iter()
        .filter_map(|j| match &j.job {
            Job::Feedback { feeling: Some(Feeling::Love), recording_mbid: Some(m), .. } => Some(m.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(mbids, [OTHER_MBID]);
    // Moved to the wrong recording and back off: the love on Near Dark's MBID is withdrawn.
    let moved = w.s.link_key(w.user, &text.key(), w.archangel, "owner").await.unwrap().unwrap();
    assert_eq!((moved.before, moved.likes), (Some(w.near_dark), 1));
    assert_eq!(store.feeling_about(w.user, w.near_dark).await.unwrap(), None);
    assert_eq!(store.feeling_about(w.user, w.archangel).await.unwrap(), Some(Feeling::Love));
    let withdrawn = store.jobs(chorus_store::sink_test_support::account_of(store, w.user, Sink::ListenBrainz).await).await.unwrap().into_iter().any(|j| {
        matches!(&j.job, Job::Feedback { feeling: None, recording_mbid: Some(m), .. } if m.to_string() == OTHER_MBID)
    });
    assert!(withdrawn);
    let unlinked = w.s.unlink_key(w.user, &text.key(), true).await.unwrap().unwrap();
    assert_eq!(unlinked.likes, 1);
    assert_eq!(store.feeling_about(w.user, w.archangel).await.unwrap(), None, "the like is unlinked again");
}

#[tokio::test]
async fn a_like_unlinked_with_its_key_stays_unlinked_when_the_resolver_runs() {
    // Review (session 004, night): the like sweep used to resolve a like's text on its own,
    // ignoring the person's "keep unlinked", so the wrong link came back with the next scan or
    // "resolve now", and ListenBrainz's withdrawn love was turned back into a love.
    let w = world().await;
    let store = w.s.store();
    let text = listen(&w, 1_700_000_000_000, "Burial", "Near Dark", None).await;
    assert_eq!(store.link_of(w.user, &text.key()).await.unwrap().unwrap().recording, w.near_dark);
    w.s.set_like(w.user, LikeTarget::Text(Box::new(text.clone())), Some(Feeling::Love)).await.unwrap();
    assert_eq!(store.feeling_about(w.user, w.near_dark).await.unwrap(), Some(Feeling::Love));
    assert_eq!(w.s.unlink_key(w.user, &text.key(), true).await.unwrap().unwrap().likes, 1);
    w.s.resolve_now(w.user).await.unwrap();
    resolve::link_unlinked_all(store, 100).await.unwrap();
    assert_eq!(store.feeling_about(w.user, w.near_dark).await.unwrap(), None, "kept unlinked");
    let open: Vec<_> = store
        .jobs(chorus_store::sink_test_support::account_of(store, w.user, Sink::ListenBrainz).await)
        .await
        .unwrap()
        .into_iter()
        .filter(|j| j.state == chorus_domain::outbox::DeliveryState::Pending)
        .filter(|j| j.subject == format!("recording:{}", w.near_dark.raw()))
        .collect();
    assert!(
        open.iter().all(|j| matches!(j.job, Job::Feedback { feeling: None, .. })),
        "LB keeps the withdrawal: {open:?}"
    );
}

/// A love of a song the library doesn't have [G-082]: ListenBrainz takes it by MBID, so it is sent
/// once MusicBrainz knows the text; one kept here on purpose is not.
#[tokio::test]
async fn a_love_of_a_song_not_owned_reaches_listenbrainz_by_musicbrainz_id() {
    let w = world().await;
    let store = w.s.store();
    let loves = async || {
        let account = chorus_store::sink_test_support::account_of(store, w.user, Sink::ListenBrainz).await;
        let mbid = |j: Job| match j {
            Job::Feedback { feeling, recording_mbid, .. } => Some((feeling, recording_mbid.map(|m| m.to_string()))),
            Job::DeleteListen { .. } => None,
        };
        store.jobs(account).await.unwrap().into_iter().filter_map(|j| mbid(j.job)).collect::<Vec<_>>()
    };
    let matched = async |text: &ListenText, id: &str| {
        let mut tx = store.write().await.unwrap();
        let hit = mb_hit(id, text.artist(), text.title(), 200, None);
        tx.put_mb_match(&text.key(), &hit, 0.95, "artist and title exact").await.unwrap();
        tx.commit().await.unwrap();
    };
    let (love, one) = (Some(Feeling::Love), "aaaaaaaa-0000-4000-8000-000000000001");
    let sung = listen(&w, 1_700_000_000_000, "Nobody", "Elsewhere", None).await;
    let target = || LikeTarget::Text(Box::new(sung.clone()));
    w.s.set_like(w.user, target(), love).await.unwrap();
    assert_eq!(loves().await, [(love, None)]);
    matched(&sung, one).await;
    assert_eq!(loves().await, [(love, Some(one.to_owned()))], "the one that waited, not a second");
    // Taken back, and loved again, with the MBID at once.
    w.s.set_like(w.user, target(), None).await.unwrap();
    assert_eq!(loves().await, [(None, Some(one.to_owned()))]);

    let quiet = listen(&w, 1_700_000_600_000, "Nobody", "At Home", None).await;
    let key = chorus_store::LikeKey { recording: None, recording_mbid: None, text: Some(quiet.clone()) };
    let mut tx = store.write().await.unwrap();
    tx.set_like_here_only(w.user, &key, love).await.unwrap();
    tx.commit().await.unwrap();
    matched(&quiet, "aaaaaaaa-0000-4000-8000-000000000002").await;
    assert_eq!(loves().await.len(), 1, "a love kept here stays here");
}

/// Ten texts nobody published cost one request, not one each; what is found among them links as before.
#[tokio::test]
async fn texts_are_searched_for_together() {
    struct Many(FakeMb);
    impl RecordingLookup for Many {
        async fn search(&self, artist: &str, title: &str) -> Result<Vec<MbRecording>, LookupError> {
            self.0.search(artist, title).await
        }
        fn search_any(
            &self,
            songs: &[(String, String)],
        ) -> impl Future<Output = Result<Option<Vec<MbRecording>>, LookupError>> + Send {
            std::future::ready(self.0.answer(format!("any {}", songs.len()), Some(self.0.hits.clone())))
        }
        async fn recording(
            &self,
            mbid: Mbid<chorus_domain::entity::Recording>,
        ) -> Result<Option<MbRecording>, LookupError> {
            self.0.recording(mbid).await
        }
        async fn by_isrc(&self, isrc: &Isrc) -> Result<Vec<MbRecording>, LookupError> {
            self.0.by_isrc(isrc).await
        }
    }
    let w = world().await;
    for (n, title) in ["Archangel (2007 Remaster)", "Home Tape", "Another Tape", "Third Tape"].into_iter().enumerate() {
        listen(&w, 1_000_000 + i64::try_from(n).unwrap() * 1000, "Burial", title, Some(207)).await;
    }
    let mb = Many(FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Burial", "Archangel", 206, Some("GBAYE0601498"))]));
    let r = sweep_user(w.s.store(), &mb, w.user, 10).await.unwrap();
    assert_eq!((r.looked_up, r.matched, r.linked), (4, 1, 1), "{r:?}");
    assert_eq!(mb.0.calls(), ["any 5"], "the title without its decoration goes along");
}

/// Guesses kept before a rule became stricter are judged by it too, from their own rows.
#[tokio::test]
async fn an_old_guess_none_of_whose_rows_could_be_the_song_goes() {
    use chorus_domain::playlist::{EntryHints, EntryMatch};
    use chorus_domain::stream::{RemoteRef, TrackKind};
    use chorus_domain::title::RecordingVersion;
    use chorus_providers::stream::RemoteHit;
    let w = world().await;
    let store = w.s.store();
    let hit = |title: &str, artist: &str| RemoteHit {
        target: RemoteRef::Track { stream: "ytmusic:4IJI6soiQhI".parse().unwrap(), kind: TrackKind::Song },
        title: title.into(),
        artists: vec![artist.into()],
        album: None,
        duration_ms: Some(200_000),
        year: None,
        thumbnail: None,
        explicit: false,
        isrc: None,
        version: RecordingVersion::Original,
        album_type: None,
        plays: None,
        pages: Vec::new(),
        album_page: None,
    };
    let of = |hits: &[RemoteHit]| KeptGuess { recording: w.archangel, others: crate::discover::hits::keep_hits(hits) };
    let rows = |title: &str, artist: &str| of(&[hit(title, artist)]);
    // An upload that may be the song doesn't speak for the service's own song beside it, which has nothing of it.
    let upload = RemoteHit {
        target: RemoteRef::Track { stream: "youtube:tIOBLlehkpA".parse().unwrap(), kind: TrackKind::Video },
        ..hit("Band - Prison Elegy", "Uploader")
    };
    let nobody = crate::discover::Discover::new(Vec::new(), None);
    let dir = tempfile::tempdir().unwrap();
    let art = crate::art::ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let key = chorus_auth::ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    let with = crate::playlists::Finder { discover: &nobody, key: &key, art: &art, now: UnixMs(1_800_000_000_000) };
    let wrong = listen(&w, 1_700_000_000_000, "Band", "Prison Elegy", None).await;
    let right = listen(&w, 1_700_000_600_000, "Band", "Known", None).await;
    let unread = listen(&w, 1_700_001_200_000, "Band", "Unread", None).await;
    let named = |title: &str| NewEntry {
        matched: EntryMatch::Unresolved,
        hints: EntryHints { title: Some(title.into()), artist: Some("Band".into()), ..EntryHints::default() },
    };
    let mut tx = store.write().await.unwrap();
    // The row's stream plays the song that was guessed.
    let row = chorus_store::NewStream {
        stream: "ytmusic:4IJI6soiQhI".parse().unwrap(),
        title: "Known".into(),
        artists: vec![chorus_store::testutil::artist("Band")],
        album: None,
        year: None,
        duration: Some(DurationMs(200_000)),
        place: chorus_store::TrackPlace::default(),
        explicit: false,
    };
    tx.stream_known(&row, w.archangel).await.unwrap();
    tx.keep_text_guess(w.user, &wrong.key(), &rows("Trip Trip Trip", "Somebody")).await.unwrap();
    tx.keep_text_guess(w.user, &right.key(), &rows("Known (Live)", "Band")).await.unwrap();
    let nothing = KeptGuess { recording: w.archangel, others: "[]".into() };
    tx.keep_text_guess(w.user, &unread.key(), &nothing).await.unwrap();
    let list = tx.create_playlist(w.user, None, "List").await.unwrap();
    let songs = [named("Prison Elegy"), named("Known")];
    let entries = tx.add_playlist_entries(w.user, list, Place::End, &songs).await.unwrap();
    tx.keep_entry_guess(entries[0], &of(&[upload, hit("Trip Trip Trip", "Somebody")])).await.unwrap();
    tx.keep_entry_guess(entries[1], &rows("Known (Live)", "Band")).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(w.s.judge_guesses_again(with).await.unwrap(), 2);
    let (a, b, c) = (wrong.key(), right.key(), unread.key());
    let texts = store.text_guesses(w.user, &[&a, &b, &c]).await.unwrap();
    assert!(!texts.contains_key(a.as_str()) && texts.contains_key(b.as_str()) && texts.contains_key(c.as_str()));
    assert_eq!(store.entry_guesses(&entries).await.unwrap().into_keys().collect::<Vec<_>>(), [entries[1]]);
    assert_eq!(store.entry_lookups(&entries).await.unwrap().get(&entries[0]), Some(&StreamLookup::NoResult));
    assert_eq!(w.s.judge_guesses_again(with).await.unwrap(), 0, "nothing left to go");
}

async fn person(w: &World, name: &str) -> UserId {
    let mut tx = w.s.store().write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse(name).unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    user
}

#[tokio::test]
async fn a_link_by_hand_serves_the_others_and_follows_a_change_of_mind() {
    let w = world().await;
    let store = w.s.store();
    let (ana, leo) = (person(&w, "ana").await, person(&w, "leo").await);
    let text = listen(&w, 1_700_000_000_000, "Burial", "Arch Angel", None).await;
    heard_by(&w, ana, 1_700_000_000_000, "Burial", "Arch Angel", None).await;
    let key = text.key();
    let of = async |user| store.link_of(user, &key).await.unwrap().map(|l| (l.recording, l.method));
    assert_eq!(of(ana).await, None);

    let done = w.s.link_key(w.user, &key, w.archangel, "owner").await.unwrap().unwrap();
    assert_eq!((done.others, of(ana).await), (1, Some((w.archangel, LinkMethod::Shared))));
    assert!(store.links_for_review(ana).await.unwrap().iter().all(|l| !l.why.contains("owner")), "it names nobody");
    // Who hears it later has it at once.
    heard_by(&w, leo, 1_700_000_600_000, "Burial", "Arch Angel", None).await;
    assert_eq!(of(leo).await, Some((w.archangel, LinkMethod::Shared)));

    // A correction goes on to them.
    let done = w.s.link_key(w.user, &key, w.near_dark, "owner").await.unwrap().unwrap();
    assert_eq!((done.others, of(ana).await), (2, Some((w.near_dark, LinkMethod::Shared))));
    // Two who differ: nobody else is told either.
    w.s.link_key(ana, &key, w.archangel, "ana").await.unwrap().unwrap();
    assert_eq!(of(w.user).await, Some((w.near_dark, LinkMethod::Manual)));
    assert_eq!((of(ana).await, of(leo).await), (Some((w.archangel, LinkMethod::Manual)), None));
    // One takes theirs back, which leaves one answer; its own text gets it too when it is looked at again.
    w.s.unlink_key(w.user, &key, false).await.unwrap().unwrap();
    assert_eq!((of(w.user).await, of(leo).await), (None, Some((w.archangel, LinkMethod::Shared))));
    assert_eq!(w.s.resolve_now(w.user).await.unwrap().linked, 1);
    assert_eq!(of(w.user).await, Some((w.archangel, LinkMethod::Shared)));
}

#[tokio::test]
async fn a_shared_link_leaves_alone_who_wants_none_and_moves_loves() {
    let w = world().await;
    let store = w.s.store();
    let (ana, leo) = (person(&w, "ana").await, person(&w, "leo").await);
    let text = listen(&w, 1_700_000_000_000, "Burial", "Near Dark", None).await;
    for user in [ana, leo] {
        heard_by(&w, user, 1_700_000_000_000, "Burial", "Near Dark", None).await;
    }
    let key = text.key();
    w.s.unlink_key(ana, &key, true).await.unwrap().unwrap();
    w.s.set_like(leo, LikeTarget::Text(Box::new(text.clone())), Some(Feeling::Love)).await.unwrap();
    assert_eq!(store.feeling_about(leo, w.near_dark).await.unwrap(), Some(Feeling::Love));

    w.s.link_key(w.user, &key, w.archangel, "owner").await.unwrap().unwrap();
    assert_eq!(store.link_of(ana, &key).await.unwrap(), None, "kept unlinked");
    assert_eq!(store.link_of(leo, &key).await.unwrap().unwrap().recording, w.archangel);
    assert_eq!(store.feeling_about(leo, w.near_dark).await.unwrap(), None);
    assert_eq!(store.feeling_about(leo, w.archangel).await.unwrap(), Some(Feeling::Love));
}

/// The names agree, and yet it was another take: minutes longer, or a concert. It is neither linked nor asked about,
/// and one linked by an older version is let go, once.
#[tokio::test]
async fn another_take_is_neither_linked_nor_asked_about() {
    let w = world().await;
    let store = w.s.store();
    let long = listen(&w, 1_700_000_000_000, "Burial", "Near Dark", Some(420)).await;
    let mut concert = ListenText::new("Burial", "Archangel", Some("Live in Lake Hall")).unwrap();
    concert.duration = None;
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Burial", "Archangel", 200, Some("GBAYE0601498"))]);
    let origin = ListenOrigin::External { client: w.pano };
    let l = NewListen { user: w.user, at: UnixMs(1_700_001_000_000), text: concert.clone(), origin, recording: None };
    w.s.submit(&[l]).await.unwrap();
    sweep_user(store, &mb, w.user, 10).await.unwrap();
    for text in [&long, &concert] {
        assert_eq!(store.link_of(w.user, &text.key()).await.unwrap(), None, "{}", text.title());
    }

    let old = |song, method| Link::new(song, method, "an older version's").unwrap();
    let mut tx = store.write().await.unwrap();
    assert!(tx.link_key(w.user, &long.key(), &old(w.near_dark, LinkMethod::LibraryText)).await.unwrap());
    assert!(tx.link_key(w.user, &concert.key(), &old(w.archangel, LinkMethod::MusicBrainz)).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(w.s.suspicious(w.user, links::SUSPICIOUS_BELOW, 10).await.unwrap(), []);
    assert_eq!(w.s.judge_links_again().await.unwrap(), (2, 0));
    resolve::link_unlinked_all(store, 100).await.unwrap();
    sweep_user(store, &mb, w.user, 10).await.unwrap();
    assert_eq!(store.links_for_review(w.user).await.unwrap(), []);
    assert_eq!(w.s.judge_links_again().await.unwrap(), (0, 0), "settled");

    // An id is somebody's word for it: that is a question.
    let mut tx = store.write().await.unwrap();
    assert!(tx.link_key(w.user, &long.key(), &old(w.near_dark, LinkMethod::Mbid)).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(w.s.judge_links_again().await.unwrap(), (0, 0));
    assert_eq!(w.s.suspicious(w.user, links::SUSPICIOUS_BELOW, 10).await.unwrap().len(), 1);
}

/// One song's listens don't all say the same length. What links a text and what takes the link back judge it by the
/// same one, and so does an answer MusicBrainz gave before: 33 links went and came back at every start (2026-12-25).
#[tokio::test]
async fn a_text_with_several_lengths_is_judged_once() {
    let w = world().await;
    let store = w.s.store();
    let at = |nth: i64| 1_700_000_000_000 + nth * 1_000_000;
    let near = store.recording_duration(w.near_dark).await.unwrap().unwrap().0 / 1000;
    let video = near + 240;
    for (nth, said) in [None, Some(video), Some(video)].into_iter().enumerate() {
        listen(&w, at(i64::try_from(nth).unwrap()), "Burial", "Near Dark", said).await;
    }
    let key = ListenText::new("Burial", "Near Dark", None).unwrap().key();
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Burial", "Near Dark", video, None)]);
    w.s.judge_links_again().await.unwrap();
    for pass in 0..2 {
        resolve::link_unlinked_all(store, 100).await.unwrap();
        sweep_user(store, &mb, w.user, 10).await.unwrap();
        assert_eq!(store.link_of(w.user, &key).await.unwrap(), None, "pass {pass}: most say it is the video");
        assert_eq!(w.s.judge_links_again().await.unwrap(), (0, 0), "pass {pass}: settled");
    }

    for nth in 3..7 {
        listen(&w, at(nth), "Burial", "Near Dark", Some(near)).await;
    }
    listen(&w, at(7), "Burial", "Near Dark", Some(video)).await;
    resolve::link_unlinked_all(store, 100).await.unwrap();
    assert_eq!(store.link_of(w.user, &key).await.unwrap().map(|l| l.recording), Some(w.near_dark));
    assert_eq!(w.s.judge_links_again().await.unwrap(), (0, 0), "one odd length takes nothing back");
    // An app that says 6:00 for whatever is longer: 79 listens of a real history lost their song for it.
    for nth in 8..14 {
        listen(&w, at(nth), "Burial", "Near Dark", Some(video)).await;
    }
    assert_eq!(w.s.judge_links_again().await.unwrap(), (0, 0), "some say the song's very length");
    assert_eq!(store.link_of(w.user, &key).await.unwrap().map(|l| l.recording), Some(w.near_dark));
}

/// Two takes on one album, and a remaster on another: the length tells them apart, and an edition's words don't matter
/// (a song played 79 times had none, 2026-12-26).
#[tokio::test]
async fn of_several_takes_the_one_as_long_was_heard() {
    let w = world().await;
    let store = w.s.store();
    let mut ids = Vec::new();
    for (nth, title, album, secs) in [
        (1, "Nightmare", "Harbour (Special Edition)", 430),
        (2, "Nightmare", "Harbour (Special Edition)", 323),
        (3, "Nightmare", "Best Of", 429),
        (4, "Heroes - 2017 Remaster", "Lake", 371),
    ] {
        let mut f = file(&format!("Takes/{nth}.opus"), title, nth, Codec::Opus);
        f.tags.album = album.to_owned();
        f.duration = Some(DurationMs(secs * 1000));
        ids.push(add_file(store, &f).await.0);
    }
    let found = async |title: &str, album: Option<&str>, secs: Option<u64>| {
        let mut text = ListenText::new("Burial", title, album).unwrap();
        text.duration = secs.map(|s| DurationMs(s * 1000));
        resolve::find(store, &text).await.unwrap().map(|l| l.found.target)
    };
    assert_eq!(found("Nightmare", Some("Harbour (Expanded & Remastered)"), Some(430)).await, Some(ids[0]));
    assert_eq!(found("Nightmare", Some("Harbour"), Some(322)).await, Some(ids[1]));
    assert_eq!(found("Nightmare", Some("Harbour"), None).await, None, "nothing tells which");
    assert_eq!(found("Nightmare", None, None).await, None);
    assert_eq!(found("Nightmare", None, Some(600)).await, None, "none is as long");
    assert_eq!(found("Heroes", None, Some(371)).await, Some(ids[3]), "a remaster is the song");
    assert_eq!(found("Heroes - 2002 Remaster", Some("Lake"), None).await, Some(ids[3]));
    assert_eq!(found("Heroes", None, None).await, None, "neither album nor length");
}

/// What a new version makes of a real history: every link that goes or comes, written to `CHORUS_HISTORY_OUT`, and
/// nothing on a second look. On a copy: it is written to.
#[tokio::test]
#[ignore = "needs a copy of a real library (CHORUS_HISTORY_DB)"]
async fn a_real_history_is_judged_once() {
    let [db, out] = ["CHORUS_HISTORY_DB", "CHORUS_HISTORY_OUT"].map(|v| std::env::var(v).expect(v));
    let store = Store::open(std::path::Path::new(&db), &chorus_store::StoreOptions::default()).await.unwrap();
    let s = Scrobbles::new(store.clone());
    let linked = async || {
        let mut all = std::collections::BTreeMap::new();
        for user in store.users_with_listens().await.unwrap() {
            for l in store.links_for_review(user).await.unwrap() {
                all.insert((user.raw(), l.key.as_str().to_owned()), l);
            }
        }
        all
    };
    let before = linked().await;
    let told = s.judge_links_again().await.unwrap();
    let after = linked().await;
    let mut lines = vec![format!("{told:?}")];
    for (sign, one, other) in [("-", &before, &after), ("+", &after, &before)] {
        for (key, l) in one.iter().filter(|(k, l)| other.get(*k).is_none_or(|o| o.recording != l.recording)) {
            let song = store.recording_facts(l.recording).await.unwrap().unwrap();
            let secs = |d: Option<DurationMs>| d.map_or(0, |d| d.0 / 1000);
            let (n, t, method) = (l.listens, &l.text, l.method.as_str());
            lines.push(format!(
                "{sign}\t{}\t{n}\t{method}\t{}\t{}\t{}\t{}\t=>\t{}\t{}\t{:?}\t{}",
                key.1,
                t.artist(),
                t.title(),
                t.release().unwrap_or(""),
                secs(t.duration),
                song.names.artist,
                song.names.titles.join(" / "),
                song.names.releases,
                secs(song.length)
            ));
        }
    }
    std::fs::write(out, lines.join("\n")).unwrap();
    assert_eq!(s.judge_links_again().await.unwrap(), (0, 0), "settled");
}

/// Last.fm's loves, brought over: nobody here listened to them.
#[tokio::test]
async fn a_love_without_a_listen_is_looked_for_too() {
    let w = world().await;
    let store = w.s.store();
    let love = async |title: &str, feeling| {
        let text = ListenText::new("Kode9", title, None).unwrap();
        w.s.set_like(w.user, LikeTarget::Text(Box::new(text.clone())), Some(feeling)).await.unwrap();
        text
    };
    let text = love("Black Sun", Feeling::Love).await;
    love("Bacteria", Feeling::Hate).await;
    let retry = RetryBefore { answered: UnixMs(0), failed: UnixMs(0) };
    let due = async || {
        let due = store.loves_to_look_up(retry, 10).await.unwrap();
        due.into_iter().map(|t| t.text.title().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(due().await, ["Black Sun"], "not the hated one");

    // MusicBrainz tells the length, though this person has no listens; then the stream is due once more.
    let mut tx = store.write().await.unwrap();
    tx.note_text_lookup(w.user, &text.key(), StreamLookup::Unsure).await.unwrap();
    tx.commit().await.unwrap();
    assert!(due().await.is_empty(), "just tried");
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Kode9", "Black Sun", 200, None)]);
    let r = super::musicbrainz::sweep(store, &mb, 10).await.unwrap();
    assert_eq!((r.looked_up, r.matched), (1, 1));
    assert_eq!(due().await, ["Black Sun"]);

    // Found: the love goes to the song and nothing is asked again.
    let link = Link::new(w.near_dark, LinkMethod::Provider, "found").unwrap();
    let mut tx = store.write().await.unwrap();
    assert!(tx.link_key(w.user, &text.key(), &link).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(store.feeling_about(w.user, w.near_dark).await.unwrap(), Some(Feeling::Love));
    assert_eq!(due().await, Vec::<String>::new());
    assert_eq!(super::musicbrainz::sweep(store, &mb, 10).await.unwrap().looked_up, 0);

    // One that was listened to waits with the listens, once.
    love("Sine", Feeling::Love).await;
    listen(&w, 1_700_000_000_000, "Kode9", "Sine", Some(200)).await;
    assert_eq!(due().await, Vec::<String>::new());
    assert_eq!(store.texts_to_look_up(retry, 10).await.unwrap().len(), 1);
}

async fn love_by_id(w: &World, id: &str) {
    w.s.set_like(w.user, LikeTarget::Mbid(Mbid::parse(id).unwrap()), Some(Feeling::Love)).await.unwrap();
}

/// The loved texts a stream is due to be looked for.
async fn loves_due(w: &World) -> Vec<String> {
    let retry = RetryBefore { answered: UnixMs(0), failed: UnixMs(0) };
    let due = w.s.store().loves_to_look_up(retry, 10).await.unwrap();
    due.into_iter().map(|t| format!("{} / {}", t.text.artist(), t.text.title())).collect()
}

/// ListenBrainz feedback names a song by its id only [G-375].
#[tokio::test]
async fn a_love_by_id_only_gets_its_names_and_is_looked_for() {
    let w = world().await;
    let store = w.s.store();
    love_by_id(&w, ARCHANGEL_MBID).await;
    assert!(loves_due(&w).await.is_empty(), "nothing to look for it by");
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Kode9", "Black Sun", 200, None)]);
    let r = super::musicbrainz::sweep(store, &mb, 10).await.unwrap();
    assert_eq!((r.looked_up, r.matched, r.linked), (1, 1, 0));
    assert_eq!(loves_due(&w).await, ["Kode9 / Black Sun"]);

    // No service has it: neither they nor MusicBrainz are asked again at once.
    let key = ListenText::new("Kode9", "Black Sun", None).unwrap().key();
    let mut tx = store.write().await.unwrap();
    tx.note_text_lookup(w.user, &key, StreamLookup::NoResult).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(loves_due(&w).await, [""; 0]);
    assert_eq!(super::musicbrainz::sweep(store, &mb, 10).await.unwrap().looked_up, 0);
    assert_eq!(mb.calls(), [format!("recording {ARCHANGEL_MBID}")]);

    // Found: the love goes to a song without that id, and is still taken back by it.
    let link = Link::new(w.near_dark, LinkMethod::Provider, "found").unwrap();
    let mut tx = store.write().await.unwrap();
    assert!(tx.link_key(w.user, &key, &link).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(store.feeling_about(w.user, w.near_dark).await.unwrap(), Some(Feeling::Love));
    w.s.set_like(w.user, LikeTarget::Mbid(Mbid::parse(ARCHANGEL_MBID).unwrap()), None).await.unwrap();
    assert_eq!(store.likes(w.user, 10).await.unwrap().len(), 0);
}

#[tokio::test]
async fn a_love_by_id_only_goes_to_the_song_the_library_has() {
    let w = world().await;
    love_by_id(&w, ARCHANGEL_MBID).await;
    // The library's copy has no MusicBrainz id, but the ISRC.
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Burial", "Archangel", 200, Some("GBAYE0601498"))]);
    assert_eq!(sweep_user(w.s.store(), &mb, w.user, 10).await.unwrap().linked, 1);
    assert_eq!(w.s.store().feeling_about(w.user, w.archangel).await.unwrap(), Some(Feeling::Love));
    assert_eq!(loves_due(&w).await, [""; 0]);
}

#[tokio::test]
async fn a_loved_id_musicbrainz_does_not_know_waits() {
    let w = world().await;
    let store = w.s.store();
    love_by_id(&w, ARCHANGEL_MBID).await;
    let down = FakeMb { fail: Some(RetryClass::Transient), ..FakeMb::new(Vec::new()) };
    let r = sweep_user(store, &down, w.user, 10).await.unwrap();
    assert!(r.stopped.is_some() && r.looked_up == 0, "being down is no answer: {r:?}");

    let mb = FakeMb::new(Vec::new());
    let r = sweep_user(store, &mb, w.user, 10).await.unwrap();
    assert_eq!((r.looked_up, r.no_match), (1, 1));
    assert_eq!(sweep_user(store, &mb, w.user, 10).await.unwrap(), SweepReport::default());
    assert_eq!(mb.calls().len(), 1, "not asked again in the next pass");
    assert_eq!(loves_due(&w).await, [""; 0]);
    assert_eq!(store.likes(w.user, 10).await.unwrap().len(), 1, "the love stays");
    let in_two_days = UnixMs(super::now().0 + 2 * 24 * 3_600_000);
    assert_eq!(store.loves_without_names(w.user, in_two_days, 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn loved_ids_are_asked_about_together_and_leave_half_of_a_pass() {
    let w = world().await;
    for n in 1..=3 {
        love_by_id(&w, &format!("aaaaaaaa-0000-4000-8000-00000000000{n}")).await;
    }
    love_by_id(&w, ARCHANGEL_MBID).await;
    listen(&w, 1_700_000_000_000, "Nobody", "At Home", None).await;
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Kode9", "Black Sun", 200, None)]);
    let r = sweep_user(w.s.store(), &mb, w.user, 2).await.unwrap();
    assert_eq!((r.looked_up, r.matched, r.no_match), (3, 1, 2), "one found together, one alone, one text");
    let calls = mb.calls();
    assert_eq!(calls[0], "recordings 4");
    assert!(calls[1].starts_with("recording aaaaaaaa"), "{calls:?}");
    assert_eq!(calls[2..], ["search Nobody / At Home"]);
}

#[tokio::test]
async fn a_love_by_id_and_one_by_text_become_one() {
    let w = world().await;
    let text = ListenText::new("Kode9", "Black Sun", None).unwrap();
    w.s.set_like(w.user, LikeTarget::Text(Box::new(text)), Some(Feeling::Love)).await.unwrap();
    love_by_id(&w, ARCHANGEL_MBID).await;
    let mb = FakeMb::new(vec![mb_hit(ARCHANGEL_MBID, "Kode9", "Black Sun", 200, None)]);
    sweep_user(w.s.store(), &mb, w.user, 10).await.unwrap();
    let likes = w.s.store().likes(w.user, 10).await.unwrap();
    assert_eq!(likes.len(), 1);
    assert_eq!(likes[0].recording_mbid, Some(Mbid::parse(ARCHANGEL_MBID).unwrap()));
    assert_eq!(loves_due(&w).await, ["Kode9 / Black Sun"]);
}
