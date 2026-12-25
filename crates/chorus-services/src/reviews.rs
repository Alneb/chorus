//! Albums that music magazines praise [G-184] (DISCOVERY.md §11): a shelf of the Discover home for whoever chose a
//! magazine. Its list of reviews is one question a day for the whole server; what fits whom is compared here and
//! leaves no trace outside.
//!
//! * **Which albums:** those of the last two months that are surely found at MusicBrainz or a streaming service by the
//!   names the article gives. What the library has, and whom the user turned away, is left out.
//! * **In which order:** artists the user follows, then the day's suggested ones, then the others; in each part what
//!   several magazines praise first, then the newest.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::review::{Reviewer, Reviewers};
use chorus_domain::time::UnixMs;
use chorus_metadata::model::RecordRef;
use chorus_providers::http::ProviderError;
use chorus_providers::reviews::Review;
use chorus_store::{ReviewRow, ReviewerAsked, SuggestionKind};
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::discover::cover::Picture;
use crate::error::Result;
use crate::metadata::albums::album_key;
use crate::recommend::Recommend;
use crate::services::write;
use crate::suggestions::AlbumToTry;
use crate::whole::{AlbumAt, Sight, Whole};

const DAY_MS: i64 = 86_400_000;
/// Days a review stays on the shelf.
const SHOWN_DAYS: i64 = 60;
/// Days one is kept: a list may name it until then.
const KEPT_DAYS: i64 = 90;
/// A magazine is asked again after so long: a little less than a day, so that a pass doesn't miss the time.
const ASKED_AGAIN_MS: i64 = 20 * 3_600_000;
/// An album nobody knew is looked for again after so many days: MusicBrainz often has a new one later.
const LOOKED_AGAIN_DAYS: i64 = 5;
/// Albums looked for in one pass.
const A_PASS: u32 = 20;

/// The album a review is about, as it was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Found {
    pub(crate) album: AlbumToTry,
    pub(crate) artist: Option<Mbid<Artist>>,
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

/// A failure in words for whoever chose the magazine.
fn said(by: Reviewer, e: &ProviderError) -> String {
    match e.status {
        Some(_) => e.message.clone(),
        None if e.message.contains("can't be read") => e.message.clone(),
        None => format!("{} doesn't answer", by.name()),
    }
}

/// One entry per album, whoever praised it: the newest review's album, with every article.
fn by_album(rows: Vec<ReviewRow>, chosen: Reviewers) -> Vec<(Found, Vec<Praise>)> {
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

    /// Keep what a magazine answered, or why it didn't.
    pub async fn keep_reviews(
        &self,
        by: Reviewer,
        now: UnixMs,
        answer: std::result::Result<Vec<Review>, ProviderError>,
    ) -> Result<()> {
        let oldest = UnixMs(now.0 - KEPT_DAYS * DAY_MS);
        let (rows, trouble) = match answer {
            Ok(all) => {
                let row = |r: Review| {
                    let (by, url, artist, album) = (r.by, r.url, r.artist, r.album);
                    // One dated ahead by a wrong clock isn't new for ever.
                    ReviewRow { by, url, artist, album, published: r.published.min(now), found: None }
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
        for r in due {
            let found = whole.album_named(&r.artist, &r.album).await?;
            let found = found.and_then(|f| serde_json::to_string(&f).ok());
            write(self.store, async |tx| tx.found_review(r.by, &r.url, found.as_deref(), now).await).await?;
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
    pub async fn praised(&self, user: UserId, now: UnixMs, most: usize) -> Result<Vec<Praised>> {
        let chosen = self.store.user_settings(user).await?.reviewers;
        if chosen.is_empty() {
            return Ok(Vec::new());
        }
        let rows = self.store.reviews_found(UnixMs(now.0 - SHOWN_DAYS * DAY_MS)).await?;
        let mut all = by_album(rows, chosen);
        let refused = self.refused_artists(user).await?;
        all.retain(|(f, _)| f.artist.is_none_or(|a| !refused.contains(&a)));
        let taste = self.artist_taste(user, now).await?;
        let near: HashSet<_> =
            self.store.suggestions(user, SuggestionKind::Artist).await?.into_iter().filter_map(|s| s.artist).collect();
        // The rows came the newest first, and the sort keeps that within each part.
        all.sort_by_key(|(f, by)| {
            let part = match f.artist {
                Some(a) if taste.get(&a).is_some_and(chorus_domain::recommend::ArtistTaste::is_followed) => 0,
                Some(a) if near.contains(&a) => 1,
                _ => 2,
            };
            (part, std::cmp::Reverse(by.len()))
        });
        let mut shown = Vec::with_capacity(most);
        for (found, by) in all {
            if shown.len() == most {
                break;
            }
            if !self.is_here(&found.album).await? {
                shown.push(Praised { album: found.album, by });
            }
        }
        Ok(shown)
    }

    /// Whether the library has a release of this name by the artist.
    async fn is_here(&self, a: &AlbumToTry) -> Result<bool> {
        let title = album_key(&a.title);
        let named = self.store.releases_of_name(&NameKey::artist(&a.artist)).await?;
        Ok(named.iter().any(|n| !n.hidden && album_key(&n.title) == title))
    }
}

impl Whole<'_> {
    /// The album of these names: MusicBrainz's, else a streaming service's; only one whose artist and title are the
    /// same. An error: MusicBrainz couldn't be asked.
    pub(crate) async fn album_named(&self, artist: &str, title: &str) -> Result<Option<Found>> {
        let of_record = match self.metadata {
            Some(m) => m.album_named(artist, title).await?,
            None => None,
        };
        if let Some(n) = of_record {
            let picture = Picture::of_record(&n.album);
            let thumbnail = match self.sight(picture.as_ref(), true).await {
                Sight::Nowhere => self.provider_picture(&n.artist, &n.title).await,
                Sight::There | Sight::Unknown => picture,
            };
            let at = AlbumAt::Record(n.album).to_string();
            let album = AlbumToTry { at, title: n.title, artist: n.artist, date: n.date, tracks: None, thumbnail };
            return Ok(Some(Found { album, artist: n.by.as_ref().and_then(mbid_of) }));
        }
        let Some((hit, thumbnail)) = self.provider_album_named(artist, title).await else { return Ok(None) };
        let (at, by) = (AlbumAt::Provider(hit.0).to_string(), hit.1.artists.join(", "));
        let date = hit.1.year.map(|y| y.to_string());
        let album = AlbumToTry { at, title: hit.1.title, artist: by, date, tracks: None, thumbnail };
        Ok(Some(Found { album, artist: None }))
    }
}

fn mbid_of(artist: &RecordRef) -> Option<Mbid<Artist>> {
    Mbid::parse(artist.external_id()).ok()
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

    const NOW: UnixMs = UnixMs(20_000 * DAY_MS);

    fn review(by: Reviewer, artist: &str, album: &str, days_ago: i64) -> Review {
        let url = format!("https://example.org/{}/{album}", by.as_str());
        Review { by, url, artist: artist.into(), album: album.into(), published: UnixMs(NOW.0 - days_ago * DAY_MS) }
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
        let me = person(&store, "me", &[Reviewer::Quietus, Reviewer::Nme]).await;
        let other = person(&store, "other", &[Reviewer::Pitchfork]).await;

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
        svc.keep_reviews(Reviewer::Nme, NOW, Ok(vec![review(Reviewer::Nme, "QASU", "Serpent", 9)])).await.unwrap();
        assert!(!svc.find_reviewed(&whole, NOW).await.unwrap(), "all of them in one pass");
        assert_eq!(store.reviews_to_find(NOW, 10).await.unwrap(), [], "what nobody has rests for some days");

        let shown = svc.praised(me, NOW, 10).await.unwrap();
        let titles: Vec<_> = shown.iter().map(|p| (p.album.title.as_str(), p.by.len())).collect();
        assert_eq!(titles, [("Serpent", 2), ("Azul", 1)], "what two praise comes first");
        assert_eq!(shown[0].by.iter().map(|b| b.by).collect::<Vec<_>>(), [Reviewer::Quietus, Reviewer::Nme]);
        assert!(shown[0].album.at.parse::<AlbumAt>().is_ok());
        assert_eq!(svc.praised(other, NOW, 10).await.unwrap(), []);
        assert_eq!(svc.praised(me, UnixMs(NOW.0 + 61 * DAY_MS), 10).await.unwrap(), [], "praise grows old");
    }
}
