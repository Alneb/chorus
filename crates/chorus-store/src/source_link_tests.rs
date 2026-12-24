//! Links to the sources' records, and the questions about them.

use chorus_domain::audio::Codec;
use chorus_metadata::lookup::{Related, RelatedRecord, Stated};
use chorus_metadata::model::{Facts, ReleaseField, ReleaseGroupField, Share};

use super::*;
use crate::testutil::{add_file, file, store};

const GROUP: &str = "33333333-3333-4333-8333-333333333333";
const RELEASE: &str = "11111111-1111-4111-8111-111111111111";
const MBID_OTHER: &str = "22222222-2222-4222-8222-222222222222";
const SONG: &str = "44444444-4444-4444-8444-444444444444";

fn mb(kind: RecordKind, id: &str) -> RecordRef {
    RecordRef::new(Source::MusicBrainz, kind, id).unwrap()
}

/// A MusicBrainz release that says the album came out in Belgium and the song lasts 3:21.
fn record() -> Record {
    Record {
        reference: mb(RecordKind::Release, RELEASE),
        facts: Facts::default(),
        tracks: vec![Facts {
            title: Some("Archangel (MB)".into()),
            length: Some(chorus_metadata::normal::Length::millis(201_000)),
            mbid: Some(SONG.into()),
            ..Facts::default()
        }],
        stated: vec![Stated { field: FieldId::Release(ReleaseField::Country), value: "BE".into(), share: Share::FULL }],
        related: vec![RelatedRecord {
            relation: Related::Group,
            reference: mb(RecordKind::ReleaseGroup, GROUP),
            name: "Untrue".into(),
            credited_as: None,
            share: Share::FULL,
        }],
        payload: r#"{"id":"x"}"#.into(),
    }
}

struct Album {
    release: i64,
    song: i64,
}

async fn album(store: &Store) -> Album {
    let (song, _) = add_file(store, &file("Sync/U/1.opus", "Archangel", 1, Codec::Opus)).await;
    Album { release: text(store, "SELECT id FROM release").await.parse().unwrap(), song: song.raw() }
}

async fn text(store: &Store, sql: &str) -> String {
    sqlx::query_scalar(audited(format!("SELECT CAST(ifnull(({sql}), '') AS TEXT)")))
        .fetch_one(store.reader())
        .await
        .unwrap()
}

fn auto() -> Decision {
    Decision { actor: Actor::Auto, evidence: vec![], confidence: Some(0.95), scorer: None, features: None }
}

fn links(a: &Album) -> Vec<SourceLink> {
    let link = |entity, id, record| SourceLink { entity, id, record, method: LinkMethod::Isrc, confidence: 0.98 };
    vec![
        link(EntityKind::Release, a.release, mb(RecordKind::Release, RELEASE)),
        link(EntityKind::Recording, a.song, mb(RecordKind::Recording, SONG)),
    ]
}

async fn link(store: &Store, a: &Album, why: &Decision) -> Linked {
    let mut tx = store.write().await.unwrap();
    let done = tx.link_source((EntityKind::Release, a.release), &links(a), why).await.unwrap();
    tx.put_record_claims(&record()).await.unwrap();
    tx.commit().await.unwrap();
    done
}

/// Nobody can tell which edition this is, but the album's first year is known.
#[tokio::test]
async fn an_undated_edition_shows_the_albums_first_year() {
    let (store, _dir) = store().await;
    let a = album(&store).await;
    let group = text(&store, "SELECT release_group_id FROM release").await.parse().unwrap();
    let mut tx = store.write().await.unwrap();
    sqlx::query("UPDATE release SET date_year = NULL, date_month = NULL, date_day = NULL")
        .execute(tx.conn())
        .await
        .unwrap();
    let row = tx.put_payload(&mb(RecordKind::ReleaseGroup, GROUP), "{}").await.unwrap();
    let first = NewClaim {
        field: FieldId::ReleaseGroup(ReleaseGroupField::FirstDate),
        entity: group,
        value: "2007-11-05".into(),
        source: Source::MusicBrainz,
        share: Share::FULL,
    };
    tx.put_claims(Origin::Record(row), &[first]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(store.album_rows(&[a.release]).await.unwrap()[0].year, Some(2007));
    assert_eq!(text(&store, "SELECT first_date FROM release_group").await, "2007-11-05");
}

#[tokio::test]
async fn an_album_names_its_labels_once_a_source_does() {
    let (store, _dir) = store().await;
    let a = album(&store).await;
    let group = Id::from_raw(text(&store, "SELECT release_group_id FROM release").await.parse().unwrap());
    link(&store, &a, &auto()).await;
    assert_eq!(store.album_labels(group).await.unwrap(), [""; 0]);
    let label =
        |value: &str| Stated { field: FieldId::Release(ReleaseField::Label), value: value.into(), share: Share::FULL };
    let mut tx = store.write().await.unwrap();
    tx.put_record_claims(&Record { stated: vec![label("Quay Records"), label("Harbour")], ..record() }).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(store.album_labels(group).await.unwrap(), ["Quay Records", "Harbour"]);
}

const COUNTRY: &str = "SELECT country FROM release";
const MBID: &str = "SELECT mbid FROM recording";

#[tokio::test]
async fn a_link_brings_claims_and_ids_and_its_undo_takes_them_away_for_good() {
    let (store, _dir) = store().await;
    let a = album(&store).await;
    let done = link(&store, &a, &auto()).await;
    assert_eq!((done.added, done.blocked, done.taken), (2, 0, 0));
    assert_eq!((text(&store, COUNTRY).await.as_str(), text(&store, MBID).await.as_str()), ("BE", SONG));
    let said = store.claims(EntityKind::Recording, a.song).await.unwrap();
    assert!(said.iter().any(|c| c.value == "201000" && c.record == Some(mb(RecordKind::Release, RELEASE))), "{said:?}");
    assert_eq!(link(&store, &a, &auto()).await, Linked::default(), "linked once");
    // The server's log, 2026-12-14: a release naming one recording twice broke the whole match.
    let other = SourceLink { record: mb(RecordKind::Recording, GROUP), ..links(&a).remove(1) };
    let mut tx = store.write().await.unwrap();
    let twice = tx.link_source((EntityKind::Release, a.release), &[other.clone(), other], &auto()).await.unwrap();
    assert_eq!(twice.added, 1, "a pair named twice is one link");
    drop(tx);

    let mut tx = store.write().await.unwrap();
    tx.undo_event(done.event.unwrap(), &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!((text(&store, COUNTRY).await, text(&store, MBID).await), (String::new(), String::new()));
    assert_eq!(text(&store, "SELECT COUNT(*) FROM match_label WHERE label = 0").await, "2");
    assert_eq!(link(&store, &a, &auto()).await.blocked, 2, "no rule makes the pair again");
    assert_eq!(text(&store, COUNTRY).await, "");

    let owner = Decision { actor: Actor::User(Id::from_raw(1)), ..auto() };
    let done = link(&store, &a, &owner).await;
    assert_eq!(done.added, 2, "a person may");
    assert_eq!(text(&store, COUNTRY).await, "BE");
    let mut tx = store.write().await.unwrap();
    tx.undo_event(done.event.unwrap(), &owner.actor).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(text(&store, COUNTRY).await, "", "and take it back");
    assert_eq!(link(&store, &a, &auto()).await.blocked, 2);
}

/// One song of a right album is wrong: only its link goes, and undoing that brings it back.
#[tokio::test]
async fn one_songs_link_is_lifted_alone() {
    let (store, _dir) = store().await;
    let a = album(&store).await;
    link(&store, &a, &auto()).await;
    let mut tx = store.write().await.unwrap();
    let made = tx.unlink_source(EntityKind::Recording, a.song, Source::MusicBrainz, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!((text(&store, MBID).await.as_str(), text(&store, COUNTRY).await.as_str()), ("", "BE"));
    let current = |claims: Vec<chorus_metadata::model::Claim>| {
        claims.into_iter().filter(|c| c.is_current() && c.source == Source::MusicBrainz).count()
    };
    assert_eq!(current(store.claims(EntityKind::Recording, a.song).await.unwrap()), 0);

    let mut tx = store.write().await.unwrap();
    tx.undo_event(made[0], &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(text(&store, MBID).await, SONG);
    assert_eq!(current(store.claims(EntityKind::Recording, a.song).await.unwrap()), 3);
    assert_eq!(text(&store, "SELECT COUNT(*) FROM source_link WHERE state = 'blocked'").await, "0");
}

#[tokio::test]
async fn a_question_stays_single_and_refusing_it_blocks_its_candidates() {
    let (store, _dir) = store().await;
    let a = album(&store).await;
    let subject = (EntityKind::Release, a.release);
    let ask = || [LinkCandidate { record: mb(RecordKind::Release, RELEASE), confidence: 0.6, shown: json!({}) }];
    let mut tx = store.write().await.unwrap();
    assert!(tx.open_link_review(subject, &ask(), &[]).await.unwrap());
    assert!(tx.open_link_review(subject, &ask(), &[]).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(store.open_reviews().await.unwrap(), 1);
    let mut tx = store.write().await.unwrap();
    tx.unlink_source(subject.0, subject.1, Source::MusicBrainz, &Actor::User(Id::from_raw(1))).await.unwrap();
    assert!(!tx.open_link_review(subject, &ask(), &[]).await.unwrap(), "refused for good");
    let again = tx.unlink_source(subject.0, subject.1, Source::MusicBrainz, &Actor::Auto).await;
    assert!(matches!(again, Err(StoreError::NotFound(_))));
    tx.commit().await.unwrap();
    assert_eq!(store.open_reviews().await.unwrap(), 0);
    let links = store.source_links(EntityKind::Release, a.release).await.unwrap();
    assert!(links[0].blocked, "{links:?}");
}

/// Tidy up's "Is this album that release?": yes links it, no refuses it, both as one decision.
#[tokio::test]
async fn a_match_question_is_decided_like_any_other() {
    use chorus_domain::curation::{ReviewState, Verdict};
    let (store, _dir) = store().await;
    let a = album(&store).await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let shown = json!({"title": "Untrue", "artist": "Burial", "tracks": 13});
    let ask = [LinkCandidate { record: mb(RecordKind::Release, RELEASE), confidence: 0.6, shown }];
    tx.open_link_review((EntityKind::Release, a.release), &ask, &[]).await.unwrap();
    tx.commit().await.unwrap();
    let first =
        async || store.reviews(crate::ReviewFilter { limit: 5, ..Default::default() }).await.unwrap().0.remove(0);
    let item = first().await;
    assert_eq!(item.candidates, ask, "the item says what it proposes");
    let mut tx = store.write().await.unwrap();
    let done = tx.decide_review(item.id, Verdict::Accept, user).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(first().await.state, ReviewState::Accepted);
    assert_eq!(text(&store, "SELECT mbid FROM release").await, RELEASE);
    // Taken back, the pair is refused; asked again, "no" refuses it as well.
    let mut tx = store.write().await.unwrap();
    tx.undo_event(done.event().expect("an undoable link"), &Actor::User(user)).await.unwrap();
    let other = [LinkCandidate { record: mb(RecordKind::Release, MBID_OTHER), ..ask[0].clone() }];
    assert!(!tx.open_link_review((EntityKind::Release, a.release), &ask, &[]).await.unwrap());
    assert!(tx.open_link_review((EntityKind::Release, a.release), &other, &[]).await.unwrap());
    tx.commit().await.unwrap();
    let open = first().await;
    let mut tx = store.write().await.unwrap();
    let done = tx.decide_review(open.id, Verdict::Reject, user).await.unwrap();
    assert!(matches!(done, crate::ReviewOutcome::KeptApart { .. }), "{done:?}");
    assert!(!tx.open_link_review((EntityKind::Release, a.release), &other, &[]).await.unwrap(), "for good");
    tx.commit().await.unwrap();
    assert_eq!(text(&store, "SELECT mbid FROM release").await, "");
    // The "no" taken back: the question is open again, and so is the record [G-441].
    let mut tx = store.write().await.unwrap();
    tx.undo_event(done.event().expect("a journaled no"), &Actor::User(user)).await.unwrap();
    tx.commit().await.unwrap();
    let again = first().await;
    assert_eq!((again.id, again.state), (open.id, ReviewState::Open));
    let mut tx = store.write().await.unwrap();
    let done = tx.decide_review(again.id, Verdict::Accept, user).await.unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(done, crate::ReviewOutcome::Linked { event: Some(_) }), "{done:?}");
    assert_eq!(text(&store, "SELECT mbid FROM release").await, MBID_OTHER);
}

#[tokio::test]
async fn a_release_is_asked_about_once_until_its_tracks_change() {
    let (store, _dir) = store().await;
    let a = album(&store).await;
    let now = chorus_domain::time::UnixMs(i64::MAX / 2);
    let due = store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap();
    assert_eq!(due.iter().map(|d| d.release).collect::<Vec<_>>(), [a.release]);
    let facts = store.release_facts(a.release).await.unwrap().unwrap();
    assert_eq!((facts.query.facts.title.as_deref(), facts.recordings.len()), (Some("Untrue"), 1));
    assert_eq!(facts.query.tracks[0].title.as_deref(), Some("Archangel"));
    let mut tx = store.write().await.unwrap();
    tx.put_lookup(Source::MusicBrainz, &due[0].key, LookupAnswer::Linked).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap(), vec![]);
    add_file(&store, &file("Sync/U/2.opus", "Near Dark", 2, Codec::Opus)).await;
    assert_eq!(store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap().len(), 1);
    // Nothing found is due again later, not now.
    let key = store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap().remove(0).key;
    let mut tx = store.write().await.unwrap();
    tx.put_lookup(Source::MusicBrainz, &key, LookupAnswer::NotFound).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(store.releases_to_ask(Source::MusicBrainz, chorus_domain::time::UnixMs(0), 10).await.unwrap(), vec![]);
    assert_eq!(store.releases_to_ask(Source::MusicBrainz, now, 10).await.unwrap().len(), 1);
}

/// The linked records kept longest come first to be read again, and one looked at goes to the end [G-334].
#[tokio::test]
async fn old_linked_records_are_named_until_looked_at() {
    let (store, _dir) = store().await;
    let a = album(&store).await;
    let mut tx = store.write().await.unwrap();
    tx.put_record(&Record { reference: mb(RecordKind::Release, MBID_OTHER), ..record() }).await.unwrap();
    tx.commit().await.unwrap();
    link(&store, &a, &auto()).await;
    let old = async |before| store.records_older(Source::MusicBrainz, UnixMs(before), 10).await.unwrap();

    assert_eq!(old(i64::MAX).await, vec![mb(RecordKind::Release, RELEASE)], "only the linked one");
    assert_eq!(old(1).await, vec![], "nothing is that old");
    let mut tx = store.write().await.unwrap();
    sqlx::query("UPDATE source_record SET fetched_at = 0").execute(tx.conn()).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(old(1).await.len(), 1);
    let mut tx = store.write().await.unwrap();
    tx.record_looked_at(&mb(RecordKind::Release, RELEASE)).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(old(1).await, vec![], "not again until it is old once more");
}

/// 832 of 1,792 linked artists had nothing of their record, which was kept before they were linked (2026-12-24).
#[tokio::test]
async fn a_record_kept_before_the_link_is_still_heard() {
    let (store, _dir) = store().await;
    album(&store).await;
    let group = text(&store, "SELECT release_group_id FROM release").await.parse().unwrap();
    let stated =
        Stated { field: FieldId::ReleaseGroup(ReleaseGroupField::FirstDate), value: "2007".into(), share: Share::FULL };
    let kept = Record {
        reference: mb(RecordKind::ReleaseGroup, GROUP),
        tracks: vec![],
        stated: vec![stated],
        related: vec![],
        ..record()
    };
    let unheard = || store.links_unheard(Source::MusicBrainz, RecordKind::ReleaseGroup, 9);
    let mut tx = store.write().await.unwrap();
    tx.put_record_claims(&kept).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(unheard().await.unwrap(), [], "nothing is linked to it");
    let link = SourceLink {
        entity: EntityKind::ReleaseGroup,
        id: group,
        record: kept.reference.clone(),
        method: LinkMethod::Text,
        confidence: 0.9,
    };
    let mut tx = store.write().await.unwrap();
    tx.link_unjournaled(&link).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(unheard().await.unwrap(), std::slice::from_ref(&kept.reference));
    let mut tx = store.write().await.unwrap();
    tx.put_record_claims(&kept).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(unheard().await.unwrap(), []);
}
