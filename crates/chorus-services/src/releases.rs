//! New releases of the artists a user likes [G-182] (DISCOVERY.md §ReleaseRadar): a shelf of the
//! Discover home and a playlist, "Release Radar". The list of everything that came out is one
//! question a day for the whole server (`chorus_providers::fresh`); who likes whom is compared here
//! and leaves no trace outside.
//!
//! * **Whose:** artists the user loved a song of, starred, or played often enough to know them;
//!   never one they refused.
//! * **What:** albums, EPs and singles, one row whatever their editions, the newest first, at most
//!   [`EACH`] of one artist. What is in the library already is no news.
//! * **What is to come** in the next three months is a shelf of its own, the soonest first [G-037].
//! * **The playlist** has the first songs of each and changes only when the list does. Deleted, it
//!   stays away until it is restored like any deleted import.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::playlist::{EntryHints, Generator};
use chorus_domain::recommend::ArtistTaste;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_providers::fresh::FreshRelease;
use chorus_store::{Suggestion, SuggestionKind};
use tracing::{debug, info, warn};

use crate::discover::cover::Picture;
use crate::error::Result;
use crate::metadata::albums::album_key;
use crate::playlist_files::made;
use crate::playlist_files::sync::SyncError;
use crate::recommend::Recommend;
use crate::suggestions::AlbumToTry;
use crate::whole::{AlbumAt, Sight, Whole};

/// Releases kept for the shelf.
const MOST: usize = 30;
/// Releases of one artist: some put out one a week.
const EACH: usize = 3;
/// Songs of a release in the playlist: a single's song, an album's first ones.
const SONGS_EACH: usize = 2;
pub const PLAYLIST: &str = "Release Radar";
/// Days a release is new: a little more than the list goes back ([`chorus_providers::fresh::DAYS`]).
const NEW_FOR_DAYS: i64 = 35;
/// Second kinds that are old music again, or no music.
pub(crate) const NOT_NEW: [&str; 6] = ["compilation", "dj-mix", "interview", "audiobook", "audio drama", "spokenword"];

/// The releases of artists the user follows, one per release group: those of the artists they like most
/// first, of one artist in the order given. With each, the artist it is there for.
fn of_liked<'a>(
    fresh: &'a [FreshRelease],
    taste: &HashMap<Mbid<Artist>, ArtistTaste>,
) -> Vec<(Mbid<Artist>, &'a FreshRelease)> {
    let mut there = HashSet::new();
    let mut found = Vec::new();
    for r in fresh {
        let again = r.second_kind.as_deref().is_some_and(|k| NOT_NEW.iter().any(|n| k.eq_ignore_ascii_case(n)));
        let Some(group) = r.release_group_mbid.as_deref().filter(|_| !again) else { continue };
        let ids: Vec<Mbid<Artist>> = r.artist_mbids.iter().filter_map(|m| Mbid::parse(m).ok()).collect();
        // Somebody refused on a favourite's record is still a no.
        if ids.iter().any(|a| taste.get(a).is_some_and(ArtistTaste::is_no)) {
            continue;
        }
        let liked = ids.into_iter().filter_map(|a| Some((a, taste.get(&a).filter(|t| t.is_followed())?.weight())));
        let Some((artist, weight)) = liked.max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        if there.insert(group) {
            found.push((artist, weight, r));
        }
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.into_iter().map(|(artist, _, r)| (artist, r)).collect()
}

/// Those with a day after today's.
fn not_out(announced: &[FreshRelease], now: UnixMs) -> Vec<FreshRelease> {
    let today = now.date();
    let later = |d: &String| d.len() == today.len() && *d > today;
    announced.iter().filter(|r| r.release_date.as_ref().is_some_and(later)).cloned().collect()
}

/// Whether the playlist has songs of a release that isn't on the list any more.
fn has_gone(there: &HashSet<String>, list: &[(Suggestion, &FreshRelease)]) -> bool {
    there.iter().any(|title| !list.iter().any(|(_, r)| r.title == *title))
}

/// The songs of a release that stand for it.
fn stands_for(kind: Option<&str>) -> usize {
    if kind.is_some_and(|k| k.eq_ignore_ascii_case("single")) { 1 } else { SONGS_EACH }
}

impl Recommend<'_> {
    /// The releases of artists the user follows that the library lacks, as they are kept. `services`: a
    /// provider is asked for a cover no source has.
    async fn news<'f>(
        &self,
        whole: &Whole<'_>,
        user: UserId,
        now: UnixMs,
        fresh: &'f [FreshRelease],
        services: bool,
    ) -> Result<Vec<(Suggestion, &'f FreshRelease)>> {
        let taste = self.artist_taste(user, now).await?;
        let (mut list, mut of_one) = (Vec::new(), HashMap::<Mbid<Artist>, usize>::new());
        for (artist, r) in of_liked(fresh, &taste) {
            if list.len() == MOST {
                break;
            }
            let n = of_one.entry(artist).or_default();
            if *n == EACH || self.has_album(artist, r).await? {
                continue;
            }
            let group = r.release_group_mbid.as_deref().unwrap_or_default();
            let Ok(record) = RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, group) else { continue };
            *n += 1;
            let picture = Picture::of_record(&record);
            let thumbnail = match whole.sight(picture.as_ref(), true).await {
                Sight::Nowhere if services => whole.provider_picture(&r.artist, &r.title).await,
                Sight::Nowhere => None,
                Sight::There | Sight::Unknown => picture,
            };
            let album = AlbumToTry {
                at: AlbumAt::Record(record).to_string(),
                title: r.title.clone(),
                artist: r.artist.clone(),
                date: r.release_date.clone(),
                tracks: None,
                thumbnail,
            };
            let shown = serde_json::to_string(&album).unwrap_or_default();
            let sources = vec![Source::ListenBrainz.as_str().to_owned()];
            list.push((Suggestion { item: album.at, artist: Some(artist), shown, sources }, r));
        }
        Ok(list)
    }

    /// Find what the user's artists announced, the soonest first. How many there are.
    pub async fn prepare_coming(
        &self,
        whole: &Whole<'_>,
        user: UserId,
        now: UnixMs,
        announced: &[FreshRelease],
    ) -> Result<usize> {
        let ahead = not_out(announced, now);
        let mut list = self.news(whole, user, now, &ahead, false).await?;
        list.sort_by(|a, b| a.1.release_date.cmp(&b.1.release_date));
        let kept: Vec<Suggestion> = list.into_iter().map(|(s, _)| s).collect();
        let n = self.keep(user, SuggestionKind::Coming, now, &kept).await?;
        info!(user = user.raw(), releases = n, "releases to come of artists they like");
        Ok(n)
    }

    /// Find the new releases for the user among all of these days', and refresh their playlist when
    /// there is something else. How many there are.
    pub async fn prepare_releases(
        &self,
        whole: &Whole<'_>,
        user: UserId,
        now: UnixMs,
        fresh: &[FreshRelease],
    ) -> Result<usize> {
        let list = self.news(whole, user, now, fresh, true).await?;
        let before: Vec<String> = self.releases_shown(user).await?;
        let same = before.iter().eq(list.iter().map(|(s, _)| &s.item));
        let kept: Vec<Suggestion> = list.iter().map(|(s, _)| s.clone()).collect();
        // The playlist first: were it to fail, the next pass finds the day not prepared and tries again.
        let there = if same { self.radar_albums(user).await? } else { HashSet::new() };
        // The songs of some weren't known yet: they come when they are. Those of others have to go.
        if list.iter().any(|(_, r)| !there.contains(&r.title)) || has_gone(&there, &list) {
            self.refresh_radar(whole, user, now, &list, &there).await?;
        }
        let n = self.keep(user, SuggestionKind::Release, now, &kept).await?;
        info!(user = user.raw(), releases = n, "new releases of artists they like");
        Ok(n)
    }

    async fn releases_shown(&self, user: UserId) -> Result<Vec<String>> {
        Ok(self.store.suggestions(user, SuggestionKind::Release).await?.into_iter().map(|s| s.item).collect())
    }

    /// The releases the user's playlist has songs of, by title.
    async fn radar_albums(&self, user: UserId) -> Result<HashSet<String>> {
        let Some(radar) = self.store.generated_playlist(user, Generator::ReleaseRadar).await? else {
            return Ok(HashSet::new());
        };
        Ok(self.store.playlist_entries(user, radar).await?.into_iter().filter_map(|e| e.hints.album).collect())
    }

    /// Whether the library has a release of this name by the artist, under the credit's name or their own.
    async fn has_album(&self, artist: Mbid<Artist>, r: &FreshRelease) -> Result<bool> {
        let title = album_key(&r.title);
        let own = self.store.known_artists(&[artist]).await?.remove(&artist).map(|k| k.name);
        for name in std::iter::once(&r.artist).chain(&own) {
            let named = self.store.releases_of_name(&NameKey::artist(name)).await?;
            if named.iter().any(|n| !n.hidden && album_key(&n.title) == title) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Put the first songs of each release into the user's playlist, unless it has songs of all that have
    /// any: it is `there`.
    async fn refresh_radar(
        &self,
        whole: &Whole<'_>,
        user: UserId,
        now: UnixMs,
        list: &[(Suggestion, &FreshRelease)],
        there: &HashSet<String>,
    ) -> Result<()> {
        if self.store.generated_deleted(user, Generator::ReleaseRadar).await? {
            return Ok(());
        }
        let mut songs = Vec::new();
        for (s, r) in list {
            let Ok(at) = s.item.parse::<AlbumAt>() else { continue };
            // One release nobody has the songs of yet leaves the others.
            let album = match whole.album(&at, now).await {
                Ok(album) => album,
                Err(e) => {
                    debug!(at = s.item, error = %e, "no songs of a new release yet");
                    continue;
                }
            };
            songs.extend(album.tracks.into_iter().take(stands_for(r.kind.as_deref())).map(|t| EntryHints {
                title: Some(t.title),
                artist: Some(if t.artists.is_empty() { r.artist.clone() } else { t.artists.join(", ") }),
                album: Some(r.title.clone()),
                duration_ms: t.duration_ms,
                ..EntryHints::default()
            }));
        }
        let nothing_new = songs.iter().all(|s| s.album.as_ref().is_some_and(|a| there.contains(a)));
        if nothing_new && !has_gone(there, list) {
            return Ok(());
        }
        match made::refresh(self.store, user, Generator::ReleaseRadar, PLAYLIST, songs).await {
            Err(SyncError::Store(e)) => Err(e.into()),
            Err(e) => {
                warn!(user = user.raw(), error = %e, "the new releases' playlist could not be made");
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    /// The new releases last found for the user, the first `most`. A day without any keeps the last list, so what
    /// grew old there since is left out.
    pub async fn new_releases(&self, user: UserId, now: UnixMs, most: usize) -> Result<Vec<AlbumToTry>> {
        let oldest = UnixMs(now.0 - NEW_FOR_DAYS * 86_400_000).date();
        let all: Vec<AlbumToTry> = self.kept(user, SuggestionKind::Release, MOST).await?;
        Ok(all.into_iter().filter(|a| a.date.as_ref().is_none_or(|d| *d >= oldest)).take(most).collect())
    }

    /// What the user's artists announced, the soonest first. The list may be some days old: what came out
    /// since is left out.
    pub async fn coming_releases(&self, user: UserId, now: UnixMs, most: usize) -> Result<Vec<AlbumToTry>> {
        let today = now.date();
        let all: Vec<AlbumToTry> = self.kept(user, SuggestionKind::Coming, MOST).await?;
        Ok(all.into_iter().filter(|a| a.date.as_ref().is_some_and(|d| *d > today)).take(most).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::recommend::HeardThen;

    use super::*;

    const LOVED: &str = "11111111-1111-4111-8111-111111111111";
    const ONCE: &str = "22222222-2222-4222-8222-222222222222";
    const NO: &str = "33333333-3333-4333-8333-333333333333";

    fn release(title: &str, group: &str, artists: &[&str]) -> FreshRelease {
        FreshRelease {
            title: title.into(),
            artist: "Somebody".into(),
            artist_mbids: artists.iter().map(|a| (*a).to_owned()).collect(),
            release_date: Some("2026-12-21".into()),
            release_group_mbid: Some(group.into()),
            kind: Some("Album".into()),
            second_kind: None,
        }
    }

    #[test]
    fn only_new_records_of_liked_artists_come_and_each_once() {
        let mut heard_once = ArtistTaste::default();
        heard_once.hear(0, HeardThen { listens: 14, days: 1, counted: 3 });
        let taste_of = |loved_songs, refused| {
            let mut taste = ArtistTaste::default();
            (taste.loved_songs, taste.refused) = (loved_songs, refused);
            taste
        };
        let id = |s: &str| Mbid::parse(s).unwrap();
        let taste =
            HashMap::from([(id(LOVED), taste_of(1, false)), (id(ONCE), heard_once), (id(NO), taste_of(9, true))]);
        let hits = FreshRelease { second_kind: Some("Compilation".into()), ..release("Hits", "g4", &[LOVED]) };
        let fresh = [
            release("New", "g1", &[ONCE, LOVED]),
            release("New (Deluxe)", "g1", &[LOVED]),
            release("Of one heard once", "g2", &[ONCE]),
            release("With one refused", "g3", &[LOVED, NO]),
            hits,
            FreshRelease { release_group_mbid: None, ..release("Nowhere", "", &[LOVED]) },
            release("Newer still", "g5", &[LOVED]),
        ];
        let found: Vec<_> = of_liked(&fresh, &taste).into_iter().map(|(a, r)| (a, r.title.as_str())).collect();
        assert_eq!(found, [(id(LOVED), "New"), (id(LOVED), "Newer still")]);
        assert_eq!((stands_for(Some("Single")), stands_for(Some("EP")), stands_for(None)), (1, 2, 2));
    }

    #[test]
    fn the_most_liked_artists_come_first() {
        let id = |s: &str| Mbid::parse(s).unwrap();
        let heard = |days| {
            let mut taste = ArtistTaste::default();
            taste.hear(0, HeardThen { listens: days, days, counted: days });
            taste
        };
        let taste = HashMap::from([(id(LOVED), heard(90)), (id(ONCE), heard(4))]);
        let fresh = [
            release("Newest", "g1", &[ONCE]),
            release("A favourite's", "g2", &[LOVED]),
            release("A favourite's older", "g3", &[LOVED]),
        ];
        let found: Vec<_> = of_liked(&fresh, &taste).into_iter().map(|(_, r)| r.title.as_str()).collect();
        assert_eq!(found, ["A favourite's", "A favourite's older", "Newest"]);
    }

    /// A record is often announced before anybody has its songs.
    #[tokio::test]
    async fn songs_known_later_come_into_the_playlist_then() {
        use chorus_providers::stream::canned::Canned;
        let (store, dir) = chorus_store::testutil::store().await;
        let me = chorus_domain::user::UserName::parse("me").unwrap();
        let me = crate::services::write(&store, async |tx| tx.create_user(&me, false).await).await.unwrap();
        let art = crate::art::ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let key = chorus_auth::ServerKey::load_or_create(&dir.path().join("key")).unwrap();
        let at = chorus_domain::stream::AlbumRef::parse(chorus_domain::stream::ProviderId::YtMusic, "MPREb_new00001");
        let at = at.unwrap();
        let (svc, new) = (crate::Services::new(&store), release("New", "g1", &[LOVED]));
        let item = AlbumAt::Provider(at.clone()).to_string();
        let list = [(Suggestion { item, artist: None, shown: String::new(), sources: Vec::new() }, &new)];
        let refresh = async |discover: &crate::discover::Discover| {
            let there = svc.recommend().radar_albums(me).await.unwrap();
            let whole = svc.whole(discover, None, &art, &key);
            svc.recommend().refresh_radar(&whole, me, UnixMs(1), &list, &there).await.unwrap();
            svc.recommend().radar_albums(me).await.unwrap()
        };
        assert_eq!(refresh(&crate::discover::Discover::none()).await, HashSet::new());
        let mut canned = Canned::ytmusic(&[("4IJI6soiQhI", "First", "Somebody", 200)]);
        canned.album = Some(chorus_providers::stream::RemoteAlbum {
            target: at,
            title: "New".into(),
            artists: vec!["Somebody".into()],
            year: None,
            album_type: None,
            thumbnail: None,
            tracks: canned.rows.clone(),
            tags: Vec::new(),
        });
        let known = crate::discover::Discover::new(vec![std::sync::Arc::new(canned)], None);
        assert_eq!(refresh(&known).await, HashSet::from(["New".to_owned()]));
    }

    /// A list kept for days must not call something coming that is out.
    #[tokio::test]
    async fn what_is_to_come_leaves_the_shelf_the_day_it_is_out() {
        use chorus_store::testutil::{add_file, artist, file};
        let (store, dir) = chorus_store::testutil::store().await;
        let me = chorus_domain::user::UserName::parse("me").unwrap();
        let me = crate::services::write(&store, async |tx| tx.create_user(&me, false).await).await.unwrap();
        let loved = Mbid::parse(LOVED).unwrap();
        let mut f = file("Sync/a/1.opus", "Song", 1, chorus_domain::audio::Codec::Opus);
        f.tags.artists = vec![chorus_store::TagArtist { mbid: Some(loved), ..artist("Somebody") }];
        f.tags.album_artists.clone_from(&f.tags.artists);
        add_file(&store, &f).await;
        let theirs = crate::Services::new(&store).artist_of_name("Somebody").await.unwrap().unwrap();
        crate::services::write(&store, async |tx| tx.star_artist(me, theirs, true).await).await.unwrap();
        let art = crate::art::ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let key = chorus_auth::ServerKey::load_or_create(&dir.path().join("key")).unwrap();
        let nobody = crate::discover::Discover::none();
        let (svc, now) = (crate::Services::new(&store), UnixMs(1_798_000_000_000));
        let whole = svc.whole(&nobody, None, &art, &key);
        let day = |n: i64| UnixMs(now.0 + n * 86_400_000);
        let on = |title: &str, group: &str, date: String| FreshRelease {
            release_date: Some(date),
            ..release(title, group, &[LOVED])
        };
        let announced = [
            on("Out today", "aaaaaaaa-0000-4000-8000-000000000001", now.date()),
            on("In a month", "aaaaaaaa-0000-4000-8000-000000000002", day(30).date()),
            on("Tomorrow", "aaaaaaaa-0000-4000-8000-000000000003", day(1).date()),
            on("Some time", "aaaaaaaa-0000-4000-8000-000000000004", "2027".into()),
        ];
        assert_eq!(svc.recommend().prepare_coming(&whole, me, now, &announced).await.unwrap(), 2);
        let shelf = async |at: UnixMs| -> Vec<String> {
            let all = svc.recommend().coming_releases(me, at, 10).await.unwrap();
            all.into_iter().map(|a| a.title).collect()
        };
        assert_eq!(shelf(now).await, ["Tomorrow", "In a month"]);
        assert_eq!(shelf(day(1)).await, ["In a month"]);
    }

    /// Weeks without a new one keep the last list: it said "new" of records months old.
    #[tokio::test]
    async fn a_release_leaves_the_shelf_when_it_is_new_no_more() {
        let (store, _dir) = chorus_store::testutil::store().await;
        let me = chorus_domain::user::UserName::parse("me").unwrap();
        let me = crate::services::write(&store, async |tx| tx.create_user(&me, false).await).await.unwrap();
        let album = |date: Option<&str>| AlbumToTry {
            at: date.unwrap_or("undated").to_owned(),
            title: "New".into(),
            artist: "Somebody".into(),
            date: date.map(str::to_owned),
            tracks: None,
            thumbnail: None,
        };
        let kept = [Some("2026-12-21"), Some("2026-11-22"), None].map(|date| Suggestion {
            item: album(date).at,
            artist: None,
            shown: serde_json::to_string(&album(date)).unwrap(),
            sources: Vec::new(),
        });
        let now = UnixMs(1_798_070_400_000);
        assert_eq!(now.date(), "2026-12-24");
        let svc = crate::Services::new(&store).recommend();
        svc.keep(me, SuggestionKind::Release, now, &kept).await.unwrap();
        let shown = async |now: UnixMs| -> Vec<String> {
            svc.new_releases(me, now, 9).await.unwrap().into_iter().map(|a| a.at).collect()
        };
        assert_eq!(shown(now).await, ["2026-12-21", "2026-11-22", "undated"]);
        assert_eq!(shown(UnixMs(now.0 + 10 * 86_400_000)).await, ["2026-12-21", "undated"]);
    }
}
