//! Where a play came from, as the server sees it when the play begins (docs/design/SCROBBLES.md, "Where a play
//! came from"). Apps say nothing of it: the queue, the radio and the day's suggestions are here.

use chorus_domain::id::UserId;
use chorus_domain::key::NameKey;
use chorus_domain::listen::ListenText;
use chorus_domain::play_origin::PlayOrigin;
use chorus_domain::queue::Entry;
use chorus_domain::time::UnixMs;
use chorus_domain::title::Title;
use chorus_store::{Store, SuggestionKind, TrackListenFacts};
use tracing::warn;

use crate::error::Result;
use crate::radio::Radio;
use crate::recommend::Recommend;
use crate::suggestions::SongToTry;

/// Events this old come from an app that was offline.
const LATE_MS: i64 = 10 * 60 * 1000;

/// Where a play that begins now came from; `None` when nothing tells. A play is never refused for it.
pub(super) async fn of(
    store: &Store,
    user: UserId,
    facts: &TrackListenFacts,
    began: UnixMs,
    now: UnixMs,
) -> Option<PlayOrigin> {
    match look(store, user, facts, now.0 - began.0 > LATE_MS).await {
        Ok(origin) => origin,
        Err(e) => {
            warn!(user = user.raw(), error = %e, "where a play came from could not be read");
            None
        }
    }
}

async fn look(store: &Store, user: UserId, facts: &TrackListenFacts, late: bool) -> Result<Option<PlayOrigin>> {
    let Some(track) = store.uid_of(facts.track).await? else { return Ok(None) };
    let queue = store.queue(user).await?.queue;
    let Some(id) = queue.entry_played(track, late) else { return Ok(None) };
    let radio = Radio { store }.origin_of(user, &queue, Entry { id, track }).await?;
    if matches!(radio, Some(PlayOrigin::Radio(_))) {
        return Ok(radio);
    }
    if queue.of_no_list(id) && is_suggested(store, user, &facts.text).await? {
        return Ok(Some(PlayOrigin::Suggestion));
    }
    Ok(radio.or_else(|| queue.origin_of(id)))
}

/// Whether it is one of the user's songs to try: the same recording, or the same song by its name.
async fn is_suggested(store: &Store, user: UserId, text: &ListenText) -> Result<bool> {
    let songs: Vec<SongToTry> = Recommend { store }.kept(user, SuggestionKind::Song, usize::MAX).await?;
    let mbid = text.recording_mbid.map(|m| m.to_string());
    let key = |artist: &str, title: &str| (NameKey::artist(artist), Title::parse(title).core_key());
    let own = key(text.artist(), text.title());
    Ok(songs.iter().any(|s| Some(&s.mbid) == mbid.as_ref() || key(&s.artist, &s.title) == own))
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::device::DeviceKind;
    use chorus_domain::id::{DeviceId, TrackId, TrackUid};
    use chorus_domain::listen::{EndReason, EventSeq, PlayEvent, PlayEventKind, PlayId};
    use chorus_domain::play_origin::RadioSpot;
    use chorus_domain::queue::{ContextRef, QueueOp, QueueVersion};
    use chorus_domain::radio::{Known, Went};
    use chorus_domain::time::Position;
    use chorus_domain::user::UserName;
    use chorus_store::testutil::{add_file, file, store};
    use chorus_store::{OriginPlay, Suggestion};

    use super::super::{Scrobbles, now};
    use super::*;

    struct World {
        s: Scrobbles,
        user: UserId,
        phone: DeviceId,
        songs: Vec<(TrackId, TrackUid)>,
        _dir: tempfile::TempDir,
    }

    async fn world() -> World {
        let (store, dir) = store().await;
        let mut songs = Vec::new();
        for (n, title) in (1..).zip(["Archangel", "Near Dark", "Untrue"]) {
            let (_, track) = add_file(&store, &file(&format!("{n}.opus"), title, n, Codec::Opus)).await;
            songs.push((track, store.uid_of(track).await.unwrap().unwrap()));
        }
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("ann").unwrap(), false).await.unwrap();
        let k = DeviceKind::ChorusApp;
        let phone = tx.create_device(user, "phone", k, k.default_scopes(), false).await.unwrap();
        tx.commit().await.unwrap();
        World { s: Scrobbles::new(store), user, phone, songs, _dir: dir }
    }

    impl World {
        async fn put_on(&self, source: ContextRef, songs: &[usize]) {
            let version: QueueVersion = self.s.store.queue(self.user).await.unwrap().queue.version();
            let tracks = songs.iter().map(|s| self.songs[*s].1).collect();
            let op = QueueOp::PlayContext { source, tracks, start: Some(0), seed: 1 };
            let mut tx = self.s.store.write().await.unwrap();
            tx.edit_queue(self.user, version, op).await.unwrap().unwrap();
            tx.commit().await.unwrap();
        }

        /// A song's events, `ago` milliseconds late, and the origin that is kept of it.
        async fn play(&self, n: u128, song: usize, ago: i64) -> Option<PlayOrigin> {
            let play = PlayId::parse(&uuid::Uuid::from_u128(n).to_string()).unwrap();
            let at = UnixMs(now().0 - ago);
            let kinds = [
                PlayEventKind::Started { at: Position(0) },
                PlayEventKind::Ended { at: Position(1000), reason: EndReason::Skipped },
            ];
            let events: Vec<PlayEvent> = (0..)
                .zip(kinds)
                .map(|(seq, kind)| PlayEvent { device: self.phone, play, seq: EventSeq(seq), at, kind })
                .collect();
            let track = self.songs[song].0;
            for e in &events {
                self.s.play_events(self.user, self.phone, play, track, std::slice::from_ref(e)).await.unwrap();
            }
            let kept: Vec<OriginPlay> = self.s.store.play_origins(Some(self.user), UnixMs(at.0)).await.unwrap();
            kept.iter().find(|p| p.went != Went::Open).unwrap().origin
        }
    }

    #[tokio::test]
    async fn a_play_is_a_lists_or_somebodys_pick_and_what_the_queue_does_not_hold_is_not_known() {
        let w = world().await;
        w.put_on(ContextRef::Liked, &[0, 1]).await;
        assert_eq!(w.play(1, 0, 0).await, Some(PlayOrigin::List));
        let w = world().await;
        w.put_on(ContextRef::Search { query: "arch".into() }, &[0]).await;
        assert_eq!(w.play(1, 0, 0).await, Some(PlayOrigin::Hand));
        let w = world().await;
        w.put_on(ContextRef::Liked, &[0, 1]).await;
        assert_eq!(w.play(1, 2, 0).await, None);
        let w = world().await;
        w.put_on(ContextRef::Liked, &[0, 1]).await;
        assert_eq!(w.play(1, 0, 3 * LATE_MS).await, None, "of an hour nobody knows the queue of");
    }

    #[tokio::test]
    async fn a_song_to_try_is_a_suggestion_until_it_is_played_from_a_list() {
        let w = world().await;
        let text = w.s.store.track_listen_facts(w.songs[0].0).await.unwrap().unwrap().text;
        let song = SongToTry {
            mbid: "11111111-1111-4111-8111-111111111111".into(),
            title: text.title().into(),
            artist: text.artist().into(),
            artist_mbid: None,
            album: None,
            duration_ms: None,
            thumbnail: None,
            row: String::new(),
            familiar: false,
            because: None,
        };
        let shown = serde_json::to_string(&song).unwrap();
        let list = [Suggestion { item: song.mbid, artist: None, shown, sources: Vec::new() }];
        let mut tx = w.s.store.write().await.unwrap();
        tx.put_suggestions(w.user, SuggestionKind::Song, 20_000, &list).await.unwrap();
        tx.commit().await.unwrap();
        w.put_on(ContextRef::Tracks, &[0]).await;
        assert_eq!(w.play(1, 0, 0).await, Some(PlayOrigin::Suggestion));
        let facts = w.s.store.track_listen_facts(w.songs[0].0).await.unwrap().unwrap();
        w.put_on(ContextRef::Liked, &[0, 1]).await;
        assert_eq!(of(&w.s.store, w.user, &facts, now(), now()).await, Some(PlayOrigin::List));
    }

    #[tokio::test]
    async fn a_radios_song_keeps_its_place_and_how_far_the_radio_went() {
        let w = world().await;
        w.put_on(ContextRef::Tracks, &[0, 1, 2]).await;
        let entries = w.s.store.queue(w.user).await.unwrap().queue.entries();
        // It went on from the first song: the two others are its own.
        let placed = |n: usize, known: &str| {
            serde_json::json!({
                "entry": entries[n].id, "track": entries[n].track, "recording": n, "back": false,
                "why": chorus_domain::radio::Reason::Back { to: "x".into() }, "known": known,
            })
        };
        let body = serde_json::json!({ "planned": null, "running": {
            "of": { "kind": "song", "item": w.songs[0].1.uuid(), "name": "x" },
            "controls": { "wander": 70, "fresh": 35, "language": 30 }, "seed": 1, "since": 0,
            "placed": [placed(1, "often"), placed(2, "new")], "looked_for": [], "ended_at": null,
        }});
        let mut tx = w.s.store.write().await.unwrap();
        tx.put_radio(w.user, &body.to_string()).await.unwrap();
        tx.commit().await.unwrap();
        let facts = async |n: usize| w.s.store.track_listen_facts(w.songs[n].0).await.unwrap().unwrap();
        let of = async |n: usize| of(&w.s.store, w.user, &facts(n).await, now(), now()).await;
        assert_eq!(of(0).await, Some(PlayOrigin::Hand));
        let spot = RadioSpot { known: Known::Often, place: 1, wander: 70 };
        assert_eq!(of(1).await, Some(PlayOrigin::Radio(spot)));
        assert_eq!(w.play(1, 1, 0).await, Some(PlayOrigin::Radio(spot)), "and it is stored so");
    }
}
