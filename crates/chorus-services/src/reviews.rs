//! Albums that music magazines praise [G-184] (DISCOVERY.md §11): a shelf of the Discover home for whoever chose a
//! magazine. Its list of reviews is one question a day for the whole server; what fits whom is compared here and
//! leaves no trace outside.
//!
//! * **Which albums:** those of the last two months that are surely found at MusicBrainz or a streaming service by the
//!   names the article gives, and that fit the user ([`Fits`]). What the library has, and whom the user turned away,
//!   is left out.
//! * **In which order:** artists the user plays, then those near them, then genres they play; in each part what several
//!   magazines praise first, then the newest.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Artist;
use chorus_domain::genre::GenreKey;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::recommend::{ArtistTaste, favourites};
use chorus_domain::review::{Reviewer, Reviewers};
use chorus_domain::time::UnixMs;
use chorus_providers::http::ProviderError;
use chorus_providers::reviews::{Reader, Review, said};
use chorus_store::{PraiseRow, ReviewerAsked};
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::error::Result;
use crate::metadata::albums::album_key;
use crate::radio::Map;
use crate::recommend::{Recommend, SEEDS, strength};
use crate::services::write;
use crate::suggestions::AlbumToTry;
use crate::whole::Whole;

const DAY_MS: i64 = 86_400_000;
/// Days a review stays on the shelf.
const SHOWN_DAYS: i64 = 60;
/// Days one is kept: a list may name it until then.
const KEPT_DAYS: i64 = 90;
/// A magazine is asked again after so long: a little less than a day, so that a pass doesn't miss the time.
const ASKED_AGAIN_MS: i64 = 20 * 3_600_000;
/// An album nobody knew is looked for again after so many days: MusicBrainz often has a new one later.
const LOOKED_AGAIN_DAYS: i64 = 5;
/// Columns read of one list a day: each is a page of its own.
const COLUMNS: usize = 6;
const BETWEEN_PAGES: std::time::Duration = std::time::Duration::from_secs(3);
/// Genres that are the user's: those of their artists that weigh the most.
const GENRES: usize = 20;
/// Albums looked for in one pass.
const A_PASS: u32 = 20;

/// The album a review is about, as it was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Found {
    pub(crate) album: AlbumToTry,
    pub(crate) artist: Option<Mbid<Artist>>,
    /// The magazine's word for it, then what people say its artist plays.
    #[serde(default)]
    pub(crate) genres: Vec<String>,
}

/// Who praised it, and where to read that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Praise {
    pub by: Reviewer,
    pub url: String,
}

/// An album to try because magazines praise it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Praised {
    pub album: AlbumToTry,
    pub by: Vec<Praise>,
    /// Why it is there for this user; `None` while too little is known of what they like.
    pub fits: Option<Fits>,
}

/// What makes a praised album one for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fits {
    /// They play the artist.
    Artist,
    /// The artist is near this one of theirs.
    Near(String),
    /// They play this genre.
    Genre(String),
}

/// A magazine as the user's page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerNow {
    pub is: Reviewer,
    pub chosen: bool,
    /// Its list was asked for once.
    pub asked: bool,
    /// Why its last list didn't come, when the user chose it.
    pub trouble: Option<String>,
}

/// What the user likes, to hold an album against.
struct Likes {
    artists: HashMap<Mbid<Artist>, ArtistTaste>,
    /// Who is near one of their artists: how near, and to whom.
    near: HashMap<Mbid<Artist>, (f64, Mbid<Artist>)>,
    genres: HashSet<GenreKey>,
}

/// Why an album fits, the best reason there is; an artist still without their name.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reason {
    Artist,
    Near(Mbid<Artist>),
    Genre(String),
}

impl Likes {
    /// Nothing to go by: whoever just began.
    fn is_unknown(&self) -> bool {
        self.near.is_empty() && self.genres.is_empty() && !self.artists.values().any(ArtistTaste::is_followed)
    }

    fn reason(&self, f: &Found) -> Option<Reason> {
        if let Some(artist) = &f.artist {
            if self.artists.get(artist).is_some_and(ArtistTaste::is_followed) {
                return Some(Reason::Artist);
            }
            if let Some((_, to)) = self.near.get(artist) {
                return Some(Reason::Near(*to));
            }
        }
        let theirs = |g: &&String| GenreKey::new(g).is_some_and(|key| self.genres.contains(&key));
        f.genres.iter().find(theirs).map(|g| Reason::Genre(g.clone()))
    }
}

/// One entry per album, whoever praised it: the newest review's album, with every article.
fn by_album(rows: Vec<PraiseRow>, chosen: Reviewers) -> Vec<(Found, Vec<Praise>)> {
    let mut place: HashMap<(NameKey, String), usize> = HashMap::new();
    let mut all: Vec<(Found, Vec<Praise>)> = Vec::new();
    for r in rows.into_iter().filter(|r| chosen.has(r.by)) {
        let Some(found) = r.found.and_then(|f| serde_json::from_str::<Found>(&f).ok()) else { continue };
        let praise = Praise { by: r.by, url: r.url };
        let key = (NameKey::artist(&found.album.artist), album_key(&found.album.title));
        if let Some(i) = place.get(&key) {
            // A second article of the same magazine is no second voice.
            if all[*i].1.iter().all(|p| p.by != praise.by) {
                all[*i].1.push(praise);
            }
        } else {
            place.insert(key, all.len());
            all.push((found, vec![praise]));
        }
    }
    all
}

impl Recommend<'_> {
    /// The magazines somebody who sees this shelf chose.
    pub async fn reviewers_chosen(&self) -> Result<Reviewers> {
        let mut all = Reviewers::default();
        for u in self.store.users().await?.into_iter().filter(|u| !u.user.disabled && !u.user.standing.is_guest()) {
            all = all.and(self.store.user_settings(u.user.id).await?.reviewers);
        }
        Ok(all)
    }

    /// Those of `chosen` whose list is due: once a day, or each pass while it doesn't come.
    pub async fn reviewers_due(&self, chosen: Reviewers, now: UnixMs) -> Result<Vec<Reviewer>> {
        let asked = self.store.reviewers_asked().await?;
        let rests = |a: &ReviewerAsked| a.trouble.is_none() && now.0 - a.at.0 < ASKED_AGAIN_MS;
        Ok(chosen.iter().filter(|r| !asked.get(r).is_some_and(rests)).collect())
    }

    /// Read a magazine's list, and the columns on it that are new here; both are kept. `at`: its site.
    pub async fn read_magazine(&self, by: Reviewer, at: &str, now: UnixMs) -> Result<()> {
        let known = self.store.articles_of(by).await?;
        let answer = async {
            let site = Reader::open(by, at).await?;
            let mut list = site.list().await?;
            let oldest = UnixMs(now.0 - SHOWN_DAYS * DAY_MS);
            list.columns.retain(|c| c.published >= oldest && !known.contains(&c.url));
            for column in list.columns.iter().take(COLUMNS) {
                tokio::time::sleep(BETWEEN_PAGES).await;
                match site.column(column).await {
                    Ok(all) => list.reviews.extend(all),
                    // The list came: this one is read another day.
                    Err(e) => info!(reviewer = by.name(), error = %e, "a column can't be read today"),
                }
            }
            Ok(list.reviews)
        };
        let answer = answer.await;
        self.keep_reviews(by, now, answer).await
    }

    /// Keep what a magazine answered, or why it didn't.
    pub(crate) async fn keep_reviews(
        &self,
        by: Reviewer,
        now: UnixMs,
        answer: std::result::Result<Vec<Review>, ProviderError>,
    ) -> Result<()> {
        let oldest = UnixMs(now.0 - KEPT_DAYS * DAY_MS);
        let (rows, trouble) = match answer {
            Ok(all) => {
                let row = |r: Review| {
                    let (by, url, artist, album, genre) = (r.by, r.url, r.artist, r.album, r.genre);
                    // One dated ahead by a wrong clock isn't new for ever.
                    PraiseRow { by, url, artist, album, genre, published: r.published.min(now), found: None }
                };
                (all.into_iter().map(row).filter(|r| r.published >= oldest).collect::<Vec<_>>(), None)
            }
            Err(e) => {
                info!(reviewer = by.name(), error = %e, "no reviews this time; trying again later");
                (Vec::new(), Some(said(by, &e)))
            }
        };
        let asked = ReviewerAsked { at: now, trouble };
        write(self.store, async |tx| {
            tx.drop_reviews_before(oldest).await?;
            tx.put_reviews(&rows).await?;
            tx.note_reviewer(by, &asked).await
        })
        .await
    }

    /// Look for the albums of some reviews. Whether there may be more to look for now.
    pub async fn find_reviewed(&self, whole: &Whole<'_>, now: UnixMs) -> Result<bool> {
        let due = self.store.reviews_to_find(UnixMs(now.0 - LOOKED_AGAIN_DAYS * DAY_MS), A_PASS).await?;
        let more = u32::try_from(due.len()).is_ok_and(|n| n == A_PASS);
        let mut all = Vec::with_capacity(due.len());
        for r in due {
            let found = whole.album_named(&r.artist, &r.album).await?;
            all.push((r, found));
        }
        let artists: HashSet<String> = all.iter().filter_map(|(_, f)| Some(f.as_ref()?.artist?.to_string())).collect();
        let play = whole.genres_of_artists(&artists.into_iter().collect::<Vec<_>>()).await?;
        for (r, found) in all {
            let found = found.and_then(|f| {
                let said = f.artist.and_then(|a| play.get(&a.to_string())).into_iter().flatten().cloned();
                let genres = r.genre.iter().cloned().chain(said).collect();
                serde_json::to_string(&Found { genres, ..f }).ok()
            });
            write(self.store, async |tx| tx.found_review(&r, found.as_deref(), now).await).await?;
        }
        Ok(more)
    }

    /// The magazines, with what a page says of each to the user.
    pub async fn reviewers(&self, user: UserId) -> Result<Vec<ReviewerNow>> {
        let chosen = self.store.user_settings(user).await?.reviewers;
        let mut asked = self.store.reviewers_asked().await?;
        let one = |is: &Reviewer| {
            let (chosen, last) = (chosen.has(*is), asked.remove(is));
            ReviewerNow {
                is: *is,
                chosen,
                asked: last.is_some(),
                trouble: last.filter(|_| chosen).and_then(|a| a.trouble),
            }
        };
        Ok(Reviewer::ALL.iter().map(one).collect())
    }

    /// The albums that the magazines the user chose praise, the first `most`.
    pub async fn praised(&self, map: Option<&Map>, user: UserId, now: UnixMs, most: usize) -> Result<Vec<Praised>> {
        let chosen = self.store.user_settings(user).await?.reviewers;
        if chosen.is_empty() {
            return Ok(Vec::new());
        }
        let rows = self.store.reviews_found(UnixMs(now.0 - SHOWN_DAYS * DAY_MS)).await?;
        let mut all = by_album(rows, chosen);
        let refused = self.refused_artists(user).await?;
        all.retain(|(f, _)| f.artist.is_none_or(|a| !refused.contains(&a)));
        let likes = self.likes(map, user, now).await?;
        let mut fitting: Vec<(Found, Vec<Praise>, Option<Reason>)> = if likes.is_unknown() {
            all.into_iter().map(|(f, by)| (f, by, None)).collect()
        } else {
            all.into_iter()
                .filter_map(|(f, by)| Some((likes.reason(&f)?, f, by)))
                .map(|(r, f, by)| (f, by, Some(r)))
                .collect()
        };
        // The rows came the newest first, and the sort keeps that within each part.
        let part = |r: &Option<Reason>| match r {
            Some(Reason::Artist) => 0,
            Some(Reason::Near(_)) => 1,
            Some(Reason::Genre(_)) | None => 2,
        };
        fitting.sort_by_key(|(_, by, reason)| (part(reason), std::cmp::Reverse(by.len())));
        let mut shown = Vec::with_capacity(most);
        for (found, by, reason) in fitting {
            if shown.len() == most {
                break;
            }
            if !self.is_here(&found.album).await? {
                shown.push((found.album, by, reason));
            }
        }
        let theirs = |r: &Option<Reason>| match r {
            Some(Reason::Near(id)) => Some(*id),
            _ => None,
        };
        let named: Vec<Mbid<Artist>> = shown.iter().filter_map(|(_, _, r)| theirs(r)).collect();
        let named = self.store.artists_by_mbid(&named).await?;
        Ok(shown
            .into_iter()
            .map(|(album, by, reason)| {
                let near = theirs(&reason).and_then(|id| named.get(&id)).map(|a| Fits::Near(a.name.clone()));
                let fits = match reason {
                    Some(Reason::Artist) => Some(Fits::Artist),
                    Some(Reason::Genre(name)) => Some(Fits::Genre(name)),
                    Some(Reason::Near(_)) | None => near,
                };
                Praised { album, by, fits }
            })
            .collect())
    }

    async fn likes(&self, map: Option<&Map>, user: UserId, now: UnixMs) -> Result<Likes> {
        let artists = self.artist_taste(user, now).await?;
        let weight = |a: &Mbid<Artist>| artists.get(a).map_or(0.0, ArtistTaste::weight);
        let liked = favourites(&artists, Mbid::uuid, SEEDS);
        let mut near: HashMap<Mbid<Artist>, (f64, Mbid<Artist>)> = HashMap::new();
        let mut tell = |from: Mbid<Artist>, to: Mbid<Artist>, how: f64| {
            let says = weight(&from) * how;
            let best = near.entry(to).or_insert((says, from));
            if says > best.0 {
                *best = (says, from);
            }
        };
        for e in self.store.artist_edges(&liked).await? {
            tell(e.from, e.to, e.share * strength(e.relation));
        }
        for n in Self::near_on(map, &liked).await {
            if let (Ok(from), Ok(to)) = (Mbid::parse(&n.from), Mbid::parse(&n.to)) {
                tell(from, to, n.near);
            }
        }
        let here = self.store.artists_by_mbid(&liked).await?;
        let play = self.store.artist_genres(&here.values().map(|a| a.id).collect::<Vec<_>>()).await?;
        let mut much: HashMap<GenreKey, f64> = HashMap::new();
        for (mbid, artist) in &here {
            for g in
                play.get(&artist.id).into_iter().flat_map(|g| g.said.iter().take(5)).filter_map(|g| GenreKey::new(g))
            {
                *much.entry(g).or_default() += weight(mbid);
            }
        }
        let mut most: Vec<_> = much.into_iter().collect();
        most.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut genres: HashSet<GenreKey> = most.into_iter().map(|(g, _)| g).take(GENRES).collect();
        for (genre, say) in self.store.genre_says(user).await? {
            let Some(genre) = GenreKey::new(&genre) else { continue };
            if say < 0 {
                genres.remove(&genre);
            } else if say > 0 {
                genres.insert(genre);
            }
        }
        Ok(Likes { artists, near, genres })
    }

    /// Whether the library has a release of this name by the artist.
    async fn is_here(&self, a: &AlbumToTry) -> Result<bool> {
        let title = album_key(&a.title);
        let named = self.store.releases_of_name(&NameKey::artist(&a.artist)).await?;
        Ok(named.iter().any(|n| !n.hidden && album_key(&n.title) == title))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::settings::SettingsPatch;
    use chorus_domain::stream::{AlbumRef, ProviderId, RemoteRef};
    use chorus_domain::user::UserName;
    use chorus_providers::stream::canned::Canned;
    use chorus_store::Store;
    use chorus_store::testutil::store;

    use super::*;
    use crate::Services;
    use crate::whole::AlbumAt;

    const NOW: UnixMs = UnixMs(20_000 * DAY_MS);

    fn review(by: Reviewer, artist: &str, album: &str, days_ago: i64) -> Review {
        let url = format!("https://example.org/{}/{album}", by.as_str());
        Review {
            by,
            url,
            artist: artist.into(),
            album: album.into(),
            genre: None,
            published: UnixMs(NOW.0 - days_ago * DAY_MS),
        }
    }

    async fn person(store: &Store, name: &str, reviewers: &[Reviewer]) -> UserId {
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse(name).unwrap(), false).await.unwrap();
        let patch = SettingsPatch { reviewers: Some(reviewers.iter().copied().collect()), ..SettingsPatch::default() };
        tx.set_user_settings(user, patch).await.unwrap();
        tx.commit().await.unwrap();
        user
    }

    #[tokio::test]
    async fn a_magazine_is_asked_once_a_day_for_whoever_chose_it_and_says_why_it_gave_nothing() {
        let (store, _dir) = store().await;
        let svc = Services::new(&store).recommend();
        let me = person(&store, "me", &[Reviewer::Quietus]).await;
        let other = person(&store, "other", &[]).await;
        let chosen = svc.reviewers_chosen().await.unwrap();
        assert_eq!(svc.reviewers_due(chosen, NOW).await.unwrap(), [Reviewer::Quietus]);
        let away = ProviderError::transient("The Quietus: error sending request: connection refused");
        svc.keep_reviews(Reviewer::Quietus, NOW, Err(away)).await.unwrap();
        assert_eq!(svc.reviewers_due(chosen, NOW).await.unwrap(), [Reviewer::Quietus], "the next pass asks again");
        let quietus = async |user| -> ReviewerNow {
            svc.reviewers(user).await.unwrap().into_iter().find(|r| r.is == Reviewer::Quietus).unwrap()
        };
        let mine = quietus(me).await;
        assert_eq!((mine.chosen, mine.trouble.as_deref()), (true, Some("The Quietus doesn't answer")));
        assert_eq!(quietus(other).await.trouble, None, "nothing to whoever didn't choose it");

        svc.keep_reviews(Reviewer::Quietus, NOW, Ok(vec![])).await.unwrap();
        assert_eq!(quietus(me).await.trouble, None);
        assert_eq!(svc.reviewers_due(chosen, NOW).await.unwrap(), []);
        assert_eq!(svc.reviewers_due(chosen, UnixMs(NOW.0 + DAY_MS)).await.unwrap(), [Reviewer::Quietus]);
    }

    #[tokio::test]
    async fn praised_albums_are_found_by_their_names_and_shown_to_whoever_trusts_the_magazine() {
        let (store, dir) = store().await;
        let art = crate::art::ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let key = chorus_auth::ServerKey::load_or_create(&dir.path().join("key")).unwrap();
        let services = Services::new(&store);
        let svc = services.recommend();
        let me = person(&store, "me", &[Reviewer::Quietus, Reviewer::AngryMetalGuy]).await;
        let other = person(&store, "other", &[Reviewer::Stereogum]).await;

        let mut canned =
            Canned::ytmusic(&[("4IJI6soiQhI", "Serpent", "Qasu", 200), ("tIOBLlehkpA", "Azul", "NikNak", 200)]);
        for (row, id) in canned.rows.iter_mut().zip(["MPREb_aaaaaaaaaaa", "MPREb_bbbbbbbbbbb"]) {
            row.target = RemoteRef::Album(AlbumRef::parse(ProviderId::YtMusic, id).unwrap());
        }
        let discover = crate::discover::Discover::new(vec![std::sync::Arc::new(canned)], None);
        let whole = services.whole(&discover, None, &art, &key);
        let quietus = vec![
            review(Reviewer::Quietus, "NikNak", "Azul", 1),
            review(Reviewer::Quietus, "Qasu", "Serpent", 3),
            review(Reviewer::Quietus, "Nobody", "Nothing", 2),
            review(Reviewer::Quietus, "Qasu", "Long ago", 400),
        ];
        svc.keep_reviews(Reviewer::Quietus, NOW, Ok(quietus)).await.unwrap();
        svc.keep_reviews(Reviewer::AngryMetalGuy, NOW, Ok(vec![review(Reviewer::AngryMetalGuy, "QASU", "Serpent", 9)]))
            .await
            .unwrap();
        assert!(!svc.find_reviewed(&whole, NOW).await.unwrap(), "all of them in one pass");
        assert_eq!(store.reviews_to_find(NOW, 10).await.unwrap(), [], "what nobody has rests for some days");

        let shown = svc.praised(None, me, NOW, 10).await.unwrap();
        let titles: Vec<_> = shown.iter().map(|p| (p.album.title.as_str(), p.by.len())).collect();
        assert_eq!(titles, [("Serpent", 2), ("Azul", 1)], "what two praise comes first");
        assert_eq!(shown[0].by.iter().map(|b| b.by).collect::<Vec<_>>(), [Reviewer::Quietus, Reviewer::AngryMetalGuy]);
        assert!(shown[0].album.at.parse::<AlbumAt>().is_ok());
        assert_eq!(svc.praised(None, other, NOW, 10).await.unwrap(), []);
        assert_eq!(svc.praised(None, me, UnixMs(NOW.0 + 61 * DAY_MS), 10).await.unwrap(), [], "praise grows old");
    }

    /// Only what fits is shown, with why: an artist they play, one near theirs, a genre they play.
    #[tokio::test]
    async fn praise_is_narrowed_to_the_users_own_taste() {
        let (store, _dir) = store().await;
        let services = Services::new(&store);
        let svc = services.recommend();
        let me = person(&store, "me", &[Reviewer::BandcampDaily]).await;
        let id = |n: u32| Mbid::<Artist>::parse(&format!("{n:08x}-1111-4111-8111-111111111111")).unwrap();
        let mut tx = store.write().await.unwrap();
        for (artist, album, by, genre) in [
            ("A", "Of nobody near", Some(3), "Polka"),
            ("B", "Of their genre", None, "hip-hop"),
            ("C", "Of another genre", Some(4), "Jazz"),
        ] {
            let url = format!("https://example.org/{album}");
            let row = PraiseRow {
                by: Reviewer::BandcampDaily,
                url: url.clone(),
                artist: artist.into(),
                album: album.into(),
                genre: Some(genre.into()),
                published: NOW,
                found: None,
            };
            let to_try = AlbumToTry {
                at: format!("musicbrainz:{album}"),
                title: album.into(),
                artist: artist.into(),
                date: None,
                tracks: None,
                thumbnail: None,
            };
            let found = Found { album: to_try, artist: by.map(id), genres: vec![genre.into()] };
            tx.put_reviews(std::slice::from_ref(&row)).await.unwrap();
            tx.found_review(&row, Some(&serde_json::to_string(&found).unwrap()), NOW).await.unwrap();
        }
        tx.commit().await.unwrap();
        let titles = async || -> Vec<(String, Option<Fits>)> {
            let all = svc.praised(None, me, NOW, 10).await.unwrap();
            all.into_iter().map(|p| (p.album.title, p.fits)).collect()
        };
        assert_eq!(titles().await.len(), 3, "nothing is known of their taste yet");

        let mut tx = store.write().await.unwrap();
        tx.say_genre(me, "Hip Hop", 1).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(titles().await, [("Of their genre".to_owned(), Some(Fits::Genre("hip-hop".into())))]);

        let mut tx = store.write().await.unwrap();
        tx.say_genre(me, "Hip Hop", -1).await.unwrap();
        tx.say_genre(me, "Jazz", 1).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(titles().await, [("Of another genre".to_owned(), Some(Fits::Genre("Jazz".into())))]);

        let theirs = ArtistTaste { loved_songs: 9, stars: Some(5), starred: true, ..ArtistTaste::default() };
        assert!(theirs.is_followed());
        let likes = Likes {
            artists: HashMap::from([(id(3), theirs)]),
            near: HashMap::from([(id(4), (1.0, id(3)))]),
            genres: HashSet::new(),
        };
        let rows = store.reviews_found(UnixMs(0)).await.unwrap();
        let all = by_album(rows, [Reviewer::BandcampDaily].into_iter().collect());
        let why = |title: &str| likes.reason(&all.iter().find(|(f, _)| f.album.title == title).unwrap().0);
        assert_eq!(why("Of nobody near"), Some(Reason::Artist));
        assert_eq!(why("Of another genre"), Some(Reason::Near(id(3))));
        assert_eq!(why("Of their genre"), None);
    }
}
