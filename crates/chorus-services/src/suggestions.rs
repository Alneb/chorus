//! Albums and songs to try, prepared once a day for each user:
//! the sources are asked in the background, the Discover home only reads what was kept.
//!
//! * **Albums**: those we don't have, by the artists the user plays, from whoever lists the artist's
//!   albums (`whole.rs`). The artists in the order of the user's taste, the newest album first.
//! * **Songs**: what the song file proposes (`songs_to_try.rs`), what ListenBrainz recommends to the user, and the
//!   songs most played of the artists suggested to them, as one list ([`blend`]). One and the same recording only by
//!   its id.
//!
//! What was shown these last days goes to the end, so the shelves keep moving.

use std::collections::HashSet;

use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::{Mbid, Uid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::recommend::{ArtistTaste, Voice, blend, favourites, spread};
use chorus_domain::settings::WhoseSongs;
use chorus_domain::time::UnixMs;
use chorus_domain::title::Title;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_store::{Suggestion, SuggestionKind};
use serde::{Deserialize, Serialize};
use tracing::{debug, info};

use crate::discover::cover::Picture;
use crate::error::Result;
use crate::metadata::albums::album_key;
use crate::recommend::Recommend;
use crate::services::write;
use crate::whole::{AlbumCard, ArtistAt, ListFrom, Sight, Whole};

const DAY_MS: i64 = 86_400_000;
/// Things kept for a day's shelf.
const A_DAY: usize = 30;
/// Days after which a thing may be shown as if it were new.
pub(crate) const RESTED: i64 = 14;
/// Artists whose albums are looked at.
const ARTISTS_READ: usize = 40;
const ALBUMS_PER_ARTIST: usize = 12;
const SONGS_PER_ARTIST: usize = 2;
/// So many without a picture are looked for again at a time.
const AGAIN: usize = 8;
/// Of a day's songs, so many at most by artists the user knows, and by others, while there are both kinds: whoever
/// wants one kind first ([`WhoseSongs`]) then has some.
const OF_ONE_KIND: usize = 20;
/// A lean of an artist whose songs are mostly skipped.
const SKIPPED: f64 = -0.9;

/// An album to try, as it was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumToTry {
    /// Its page (`AlbumAt` as text).
    pub at: String,
    pub title: String,
    pub artist: String,
    pub date: Option<String>,
    pub tracks: Option<u32>,
    /// Its cover: a provider's own picture or the Cover Art Archive's, where the list came with one
    /// or a provider was asked (the catalogue file has none).
    pub thumbnail: Option<Picture>,
}

/// A song to try.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongToTry {
    /// MusicBrainz' recording.
    pub mbid: String,
    pub title: String,
    pub artist: String,
    pub artist_mbid: Option<Mbid<Artist>>,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
    /// Its cover: the one its proposal names, else looked for when the day's list is made.
    #[serde(default)]
    pub thumbnail: Option<Picture>,
    /// The provider's row that surely is it, found with the day's list ([`crate::discover::hits::keep_hits`]);
    /// empty when none is sure: it is looked for when somebody plays it.
    #[serde(default)]
    pub row: String,
    /// By an artist the user knew when the list was made.
    #[serde(default)]
    pub familiar: bool,
    /// The song of theirs that speaks most for it, when the song file proposed it.
    #[serde(default)]
    pub because: Option<Because>,
}

/// A song the user plays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Because {
    pub title: String,
    pub artist: String,
}

/// Who proposes songs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SongVoice {
    /// ListenBrainz, from what people with the same taste play.
    Recommended,
    /// The songs most played of the artists suggested to the user.
    OfArtists,
    /// The song file, from the songs and artists the user plays ([`Recommend::songs_for`]).
    SongFile,
}

impl SongVoice {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Recommended => "listenbrainz",
            Self::OfArtists => "suggested_artists",
            Self::SongFile => "song_file",
        }
    }
}

pub(crate) const fn day_of(now: UnixMs) -> i64 {
    now.0.div_euclid(DAY_MS)
}

/// What wasn't shown lately first, else in the same order.
fn rested_first<T>(list: &mut [T], lately: &HashSet<String>, item: impl Fn(&T) -> &str) {
    list.sort_by_key(|t| lately.contains(item(t)));
}

/// Those the user wants first, each kind in its order.
fn first_of(songs: &mut [SongToTry], whose: WhoseSongs) {
    match whose {
        WhoseSongs::Both => {}
        WhoseSongs::Familiar => songs.sort_by_key(|s| !s.familiar),
        WhoseSongs::New => songs.sort_by_key(|s| s.familiar),
    }
}

/// The list with what is over [`OF_ONE_KIND`] of a kind behind the rest.
fn both_kinds<T>(list: Vec<T>, familiar: impl Fn(&T) -> bool) -> Vec<T> {
    let mut there = [0_usize; 2];
    let (mut first, over): (Vec<T>, Vec<T>) = list.into_iter().partition(|t| {
        let n = &mut there[usize::from(familiar(t))];
        *n += 1;
        *n <= OF_ONE_KIND
    });
    first.extend(over);
    first
}

/// The first of each list, then the second of each, and so on.
fn in_turns<T>(lists: Vec<Vec<T>>) -> Vec<T> {
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut out = Vec::new();
    loop {
        let round: Vec<T> = lists.iter_mut().filter_map(Iterator::next).collect();
        if round.is_empty() {
            return out;
        }
        out.extend(round);
    }
}

/// The albums on an artist's page we don't have, each once whatever its editions.
fn missing(cards: Vec<AlbumCard>) -> impl Iterator<Item = AlbumCard> {
    let mut seen: HashSet<String> = cards.iter().filter(|c| c.ours.is_some()).map(|c| album_key(&c.title)).collect();
    let is_album = |c: &AlbumCard| c.kind.as_deref().is_some_and(|k| k.eq_ignore_ascii_case("album"));
    cards.into_iter().filter(move |c| c.ours.is_none() && is_album(c) && seen.insert(album_key(&c.title)))
}

impl Recommend<'_> {
    /// Whether the user has this day's suggestions already.
    pub async fn is_prepared(&self, user: UserId, kind: SuggestionKind, now: UnixMs) -> Result<bool> {
        Ok(self.store.suggested_day(user, kind).await?.is_some_and(|d| d >= day_of(now)))
    }

    pub(crate) async fn keep(
        &self,
        user: UserId,
        kind: SuggestionKind,
        now: UnixMs,
        list: &[Suggestion],
    ) -> Result<usize> {
        // An empty day would hide the last good one.
        if !list.is_empty() {
            write(self.store, async |tx| tx.put_suggestions(user, kind, day_of(now), list).await).await?;
        }
        Ok(list.len())
    }

    /// Find the day's albums for the user. How many there are.
    pub async fn prepare_albums(&self, whole: &Whole<'_>, user: UserId, now: UnixMs) -> Result<usize> {
        let taste = self.artist_taste(user, now).await?;
        let artists = favourites(&taste, Mbid::uuid, ARTISTS_READ);
        let known = self.store.known_artists(&artists).await?;
        let mut lists = Vec::new();
        for artist in artists {
            let at = match known.get(&artist) {
                Some(k) => ArtistAt::Ours(k.uid),
                None => match RecordRef::new(Source::MusicBrainz, RecordKind::Artist, artist.to_string()) {
                    Ok(r) => ArtistAt::Record(r),
                    Err(_) => continue,
                },
            };
            // One artist nobody answers for leaves the others.
            let page = match whole.artist_patiently(&at).await {
                Ok(page) => page,
                Err(e) => {
                    debug!(%artist, error = %e, "no albums to suggest");
                    continue;
                }
            };
            let source = match page.list {
                ListFrom::Ours => continue,
                ListFrom::Provider(p) => p.as_str(),
                ListFrom::Source(s) => s.as_str(),
            };
            let of = |c: AlbumCard| {
                let album = AlbumToTry {
                    at: c.at.to_string(),
                    title: c.title,
                    artist: page.name.clone(),
                    date: c.date.map(|d| d.to_string()),
                    tracks: c.tracks,
                    thumbnail: c.thumbnail,
                };
                Suggestion {
                    item: album.at.clone(),
                    artist: Some(artist),
                    shown: serde_json::to_string(&album).unwrap_or_default(),
                    sources: vec![source.to_owned()],
                }
            };
            lists.push(missing(page.albums).take(ALBUMS_PER_ARTIST).map(of).collect());
        }
        let lately = self.store.suggested_since(user, SuggestionKind::Album, day_of(now) - RESTED).await?;
        let mut all: Vec<Suggestion> = in_turns(lists);
        rested_first(&mut all, &lately, |s| &s.item);
        all.truncate(A_DAY);
        // A source's album shows its record's picture (the Cover Art Archive's, the catalogue file's),
        // fetched here so the page shows it at once; a provider is asked only when that has none (not when
        // the archive is away: the page asks it again), once per album, never at the page's request.
        for s in &mut all {
            let Ok(mut album) = serde_json::from_str::<AlbumToTry>(&s.shown) else { continue };
            if whole.sight(album.thumbnail.as_ref(), false).await == Sight::Nowhere
                && let Some(found) = whole.provider_picture(&album.artist, &album.title).await
            {
                album.thumbnail = Some(found);
                s.shown = serde_json::to_string(&album).unwrap_or_default();
            }
        }
        let n = self.keep(user, SuggestionKind::Album, now, &all).await?;
        info!(user = user.raw(), albums = n, "albums to try");
        Ok(n)
    }

    /// Make one list of the songs proposed to the user and keep it for the day. How many there are.
    pub async fn prepare_songs(
        &self,
        whole: Option<&Whole<'_>>,
        user: UserId,
        now: UnixMs,
        proposed: Vec<(SongVoice, Vec<SongToTry>)>,
    ) -> Result<usize> {
        let taste = self.artist_taste(user, now).await?;
        let lately = self.store.suggested_since(user, SuggestionKind::Song, day_of(now) - RESTED).await?;
        let known = self.known_among(user, proposed.iter().flat_map(|p| &p.1)).await?;
        let song = |mbid: &str| proposed.iter().flat_map(|p| &p.1).find(|s| s.mbid == mbid);
        let welcome = |s: &SongToTry| {
            !known.contains(&s.mbid) && s.artist_mbid.and_then(|a| taste.get(&a)).is_none_or(|t| !t.is_no())
        };
        let voices: Vec<_> = proposed
            .iter()
            .map(|(source, songs)| {
                let mut ranked: Vec<&str> = songs.iter().filter(|s| welcome(s)).map(|s| s.mbid.as_str()).collect();
                // Whom they keep skipping comes after the others, and what was shown lately last.
                ranked.sort_by_key(|m| {
                    song(m).and_then(|s| taste.get(&s.artist_mbid?)).is_some_and(|t| t.lean <= SKIPPED)
                });
                rested_first(&mut ranked, &lately, |s| s);
                Voice { source: *source, weight: 1.0, ranked }
            })
            .collect();
        let mut picked = blend(&voices, A_DAY * 3);
        spread(&mut picked, SONGS_PER_ARTIST, |p| song(p.item)?.artist_mbid);
        let familiar = |s: &SongToTry| s.artist_mbid.and_then(|a| taste.get(&a)).is_some_and(ArtistTaste::is_known);
        let picked = both_kinds(picked, |p| song(p.item).is_some_and(familiar));
        let mut list = Vec::with_capacity(A_DAY);
        // One version of a song: a source proposes a concert's take beside the song itself.
        let mut there = HashSet::new();
        for p in picked {
            if list.len() == A_DAY {
                break;
            }
            let Some(mut s) = song(p.item).cloned() else { continue };
            if !there.insert((NameKey::artist(&s.artist), Title::parse(&s.title).core_key())) {
                continue;
            }
            s.familiar = familiar(&s);
            // A provider is asked once per song here, never at the page's request.
            if let Some(whole) = whole {
                (s.row, s.thumbnail) = whole.ready(&s).await;
            }
            let Ok(shown) = serde_json::to_string(&s) else { continue };
            let sources = p.sources.iter().map(|v| v.as_str().to_owned()).collect();
            list.push(Suggestion { item: s.mbid, artist: s.artist_mbid, shown, sources });
        }
        let n = self.keep(user, SuggestionKind::Song, now, &list).await?;
        info!(user = user.raw(), songs = n, "songs to try");
        Ok(n)
    }

    /// Look again for the pictures and rows the latest suggestions lack: a service that refused when the day's list
    /// was made may answer now. A few at a time, each pass others. How many were found.
    pub async fn look_again(&self, whole: &Whole<'_>, user: UserId, now: UnixMs) -> Result<usize> {
        let mut bare = Vec::new();
        for kind in [SuggestionKind::Song, SuggestionKind::Release, SuggestionKind::Album] {
            for s in self.store.suggestions(user, kind).await? {
                let lacks = match kind {
                    SuggestionKind::Song => {
                        serde_json::from_str::<SongToTry>(&s.shown).is_ok_and(|s| s.thumbnail.is_none())
                    }
                    _ => serde_json::from_str::<AlbumToTry>(&s.shown).is_ok_and(|a| a.thumbnail.is_none()),
                };
                if lacks {
                    bare.push((kind, s));
                }
            }
        }
        let turn = usize::try_from(now.0 / (2 * 3_600_000)).unwrap_or_default() * AGAIN;
        let (many, mut found) = (bare.len(), 0);
        for (kind, s) in bare.iter().cycle().skip(turn.checked_rem(many).unwrap_or_default()).take(many.min(AGAIN)) {
            let shown = if *kind == SuggestionKind::Song {
                let Ok(mut song) = serde_json::from_str::<SongToTry>(&s.shown) else { continue };
                let (row, picture) = whole.ready(&song).await;
                if !row.is_empty() {
                    song.row = row;
                }
                song.thumbnail = picture;
                song.thumbnail.is_some().then(|| serde_json::to_string(&song))
            } else {
                let Ok(mut album) = serde_json::from_str::<AlbumToTry>(&s.shown) else { continue };
                album.thumbnail = whole.provider_picture(&album.artist, &album.title).await;
                album.thumbnail.is_some().then(|| serde_json::to_string(&album))
            };
            let Some(Ok(shown)) = shown else { continue };
            write(self.store, async |tx| tx.show_suggestion(user, *kind, &s.item, &shown).await).await?;
            found += 1;
        }
        Ok(found)
    }

    /// The edition here of an album, or with a song, of this name by the artist, for its cover: chorus often has one
    /// that no outside source does.
    pub async fn cover_here(&self, artist: &str, title: &str) -> Result<Option<Uid<Release>>> {
        let title = album_key(title);
        let named = self.store.releases_of_name(&NameKey::artist(artist)).await?;
        let Some(here) = named.iter().find(|n| album_key(&n.title) == title) else { return Ok(None) };
        Ok(self.store.uid_of(here.id).await?)
    }

    /// Those of `songs` that are nothing to try: the user heard them, whichever recording, or turned them away.
    pub(crate) async fn known_among<'s>(
        &self,
        user: UserId,
        songs: impl Iterator<Item = &'s SongToTry> + Clone,
    ) -> Result<HashSet<String>> {
        let ids: Vec<&str> = songs.clone().map(|s| s.mbid.as_str()).collect();
        let artists: Vec<Mbid<Artist>> = songs.clone().filter_map(|s| s.artist_mbid).collect();
        let met = self.store.already_met(user, &ids, &artists).await?;
        let recordings: HashSet<&str> = met.iter().filter_map(|m| m.recording.as_deref()).collect();
        let key = |title: &str| Title::parse(title).core_key();
        let titles: HashSet<_> =
            met.iter().filter_map(|m| Some((m.artist?, key(&m.title)))).filter(|(_, t)| !t.is_empty()).collect();
        let known = |s: &&SongToTry| {
            recordings.contains(s.mbid.as_str()) || s.artist_mbid.is_some_and(|a| titles.contains(&(a, key(&s.title))))
        };
        Ok(songs.filter(known).map(|s| s.mbid.clone()).collect())
    }

    /// The albums last found for the user, the first `most`.
    pub async fn albums_to_try(&self, user: UserId, most: usize) -> Result<Vec<AlbumToTry>> {
        self.kept(user, SuggestionKind::Album, most).await
    }

    /// The songs last found for the user, the first `most`.
    pub async fn songs_to_try(&self, user: UserId, most: usize) -> Result<Vec<SongToTry>> {
        let mut all: Vec<SongToTry> = self.kept(user, SuggestionKind::Song, A_DAY).await?;
        first_of(&mut all, self.store.user_settings(user).await?.songs_to_try);
        all.truncate(most);
        Ok(all)
    }

    /// Those kept by an older version that don't read any more are left out until the next day's.
    pub(crate) async fn kept<T: for<'de> Deserialize<'de>>(
        &self,
        user: UserId,
        kind: SuggestionKind,
        most: usize,
    ) -> Result<Vec<T>> {
        let all = self.store.suggestions(user, kind).await?;
        Ok(all.iter().filter_map(|s| serde_json::from_str(&s.shown).ok()).take(most).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::user::UserName;
    use chorus_store::testutil::store;

    use super::*;
    use crate::Services;
    use crate::discover::hits::open_hit;
    use crate::whole::PlayWith;

    #[test]
    fn artists_take_turns_and_what_was_shown_goes_last() {
        let mut all = in_turns(vec![vec!["a1", "a2", "a3"], vec![], vec!["b1"], vec!["c1", "c2"]]);
        assert_eq!(all, ["a1", "b1", "c1", "a2", "c2", "a3"]);
        rested_first(&mut all, &HashSet::from(["a1".to_owned(), "c1".to_owned()]), |s| s);
        assert_eq!(all, ["b1", "a2", "c2", "a3", "a1", "c1"]);
    }

    #[test]
    fn a_day_has_both_kinds_and_shows_the_wanted_one_first() {
        let kinds = both_kinds((0..60).collect(), |n| *n < 40);
        assert_eq!(kinds[..A_DAY].iter().filter(|n| **n < 40).count(), 20);
        assert_eq!(kinds.len(), 60);
        assert_eq!(both_kinds((0..40).collect(), |_| true), (0..40).collect::<Vec<_>>(), "one kind alone fills it");

        let song = |title: &str, familiar| SongToTry {
            mbid: title.into(),
            title: title.into(),
            artist: String::new(),
            artist_mbid: None,
            album: None,
            duration_ms: None,
            thumbnail: None,
            row: String::new(),
            familiar,
            because: None,
        };
        let songs = [song("new 1", false), song("old 1", true), song("new 2", false), song("old 2", true)];
        let order = |whose| {
            let mut s = songs.to_vec();
            first_of(&mut s, whose);
            s.into_iter().map(|s| s.title).collect::<Vec<_>>()
        };
        assert_eq!(order(WhoseSongs::Both), ["new 1", "old 1", "new 2", "old 2"]);
        assert_eq!(order(WhoseSongs::Familiar), ["old 1", "old 2", "new 1", "new 2"]);
        assert_eq!(order(WhoseSongs::New), ["new 1", "new 2", "old 1", "old 2"]);
    }

    #[tokio::test]
    async fn songs_of_two_sources_make_one_list_that_moves_on() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&UserName::parse("me").unwrap(), false).await.unwrap();
        let no = Mbid::parse("33333333-3333-4333-8333-333333333333").unwrap();
        tx.dismiss_artist(me, no, true).await.unwrap();
        tx.commit().await.unwrap();
        let song = |mbid: &str, artist: Option<Mbid<Artist>>| SongToTry {
            mbid: mbid.into(),
            title: mbid.to_uppercase(),
            artist: "Somebody".into(),
            artist_mbid: artist,
            album: None,
            duration_ms: None,
            thumbnail: None,
            row: String::new(),
            familiar: false,
            because: None,
        };
        let one = Mbid::parse("11111111-1111-4111-8111-111111111111").unwrap();
        let proposed = vec![
            (SongVoice::Recommended, vec![song("x", Some(one)), song("both", None), song("refused", Some(no))]),
            (SongVoice::OfArtists, vec![song("both", None), song("y", Some(one)), song("z", Some(one))]),
        ];
        let svc = Services::new(&store).recommend();
        let now = UnixMs(20_000 * DAY_MS + 5);
        let titles =
            async || -> Vec<String> { svc.songs_to_try(me, 10).await.unwrap().into_iter().map(|s| s.mbid).collect() };
        assert!(!svc.is_prepared(me, SuggestionKind::Song, now).await.unwrap());
        assert_eq!(svc.prepare_songs(None, me, now, proposed.clone()).await.unwrap(), 3);
        assert!(svc.is_prepared(me, SuggestionKind::Song, now).await.unwrap());
        assert_eq!(titles().await, ["both", "x", "y"], "two of one artist, none of who was refused");
        // The next day the one that had no place comes before those shown.
        let tomorrow = UnixMs(now.0 + DAY_MS);
        assert!(!svc.is_prepared(me, SuggestionKind::Song, tomorrow).await.unwrap());
        svc.prepare_songs(None, me, tomorrow, proposed).await.unwrap();
        assert!(titles().await.contains(&"z".to_owned()));
        // A day without an answer leaves the last good one.
        assert_eq!(svc.prepare_songs(None, me, UnixMs(tomorrow.0 + DAY_MS), Vec::new()).await.unwrap(), 0);
        assert_eq!(titles().await.len(), 3);
    }

    /// The shelf says "you never played these".
    #[tokio::test]
    async fn a_song_that_was_heard_is_nothing_to_try() {
        use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
        let (store, _dir) = store().await;
        let artist: Mbid<Artist> = Mbid::parse("11111111-1111-4111-8111-111111111111").unwrap();
        let recording = "44444444-4444-4444-8444-444444444444";
        let mut tx = store.write().await.unwrap();
        let (me, client) = chorus_store::testutil::scrobbler(&mut tx).await;
        for (n, title, id) in [(1, "Paper Moon", None), (2, "As it was once called", Some(recording))] {
            let mut text = ListenText::new("Moth Choir", title, None).unwrap();
            text.artist_mbids = vec![artist];
            text.recording_mbid = id.map(|i| Mbid::parse(i).unwrap());
            let at = UnixMs(1_700_000_000_000 + n * 3_600_000);
            let l = NewListen { user: me, at, text, origin: ListenOrigin::External { client }, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();
        let song = |mbid: &str, title: &str| SongToTry {
            mbid: mbid.into(),
            title: title.into(),
            artist: "Moth Choir".into(),
            artist_mbid: Some(artist),
            album: None,
            duration_ms: None,
            thumbnail: None,
            row: String::new(),
            familiar: false,
            because: None,
        };
        let songs = vec![song("a", "Paper Moon (Remastered)"), song(recording, "Renamed"), song("c", "Never Heard")];
        let svc = Services::new(&store).recommend();
        let now = UnixMs(20_000 * DAY_MS);
        svc.prepare_songs(None, me, now, vec![(SongVoice::OfArtists, songs)]).await.unwrap();
        let left: Vec<String> = svc.songs_to_try(me, 10).await.unwrap().into_iter().map(|s| s.title).collect();
        assert_eq!(left, ["Never Heard"]);
    }

    /// Looking for a song when it is played makes its start wait [G-378].
    #[tokio::test]
    async fn a_song_a_service_surely_has_plays_without_being_looked_for() {
        use chorus_providers::stream::canned::Canned;
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&UserName::parse("me").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let art = crate::art::ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let key = chorus_auth::ServerKey::load_or_create(&dir.path().join("key")).unwrap();
        let mut canned = Canned::ytmusic(&[("4IJI6soiQhI", "First", "Somebody", 200)]);
        canned.rows[0].thumbnail = Some("https://lh3.googleusercontent.com/first".into());
        let discover = crate::discover::Discover::new(vec![std::sync::Arc::new(canned)], None);
        let svc = Services::new(&store);
        let whole = svc.whole(&discover, None, &art, &key);
        let song = |title: &str| SongToTry {
            mbid: title.into(),
            title: title.into(),
            artist: "Somebody".into(),
            artist_mbid: None,
            album: None,
            duration_ms: Some(200_000),
            thumbnail: None,
            row: String::new(),
            familiar: false,
            because: None,
        };
        let now = UnixMs(20_000 * DAY_MS);
        let proposed = vec![(SongVoice::Recommended, vec![song("First"), song("Nowhere")])];
        svc.recommend().prepare_songs(Some(&whole), me, now, proposed).await.unwrap();
        let songs = svc.recommend().songs_to_try(me, 10).await.unwrap();
        let find = |title: &str| songs.iter().find(|s| s.title == title).unwrap();
        // Signed when it is shown: a day's list is older than an id lives.
        let later = UnixMs(now.0 + 3 * DAY_MS);
        let PlayWith::Hit(id) = whole.play_to_try(find("First"), later) else { panic!("{:?}", find("First")) };
        assert_eq!(open_hit(&key, &id, later).unwrap().title, "First");
        assert!(find("First").thumbnail.is_some(), "its cover came with it");
        assert!(matches!(whole.play_to_try(find("Nowhere"), later), PlayWith::Find(_)));
    }

    /// The owner, 2026-12-25: a whole day of songs without covers, as YouTube refused when the list was made.
    #[tokio::test]
    async fn a_picture_nobody_gave_at_first_is_looked_for_again() {
        use chorus_providers::stream::canned::Canned;
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&UserName::parse("me").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let art = crate::art::ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let key = chorus_auth::ServerKey::load_or_create(&dir.path().join("key")).unwrap();
        let svc = Services::new(&store);
        let song = |title: &str| SongToTry {
            mbid: title.into(),
            title: title.into(),
            artist: "Somebody".into(),
            artist_mbid: None,
            album: None,
            duration_ms: Some(200_000),
            thumbnail: None,
            row: String::new(),
            familiar: false,
            because: None,
        };
        let now = UnixMs(20_000 * DAY_MS);
        let proposed = vec![(SongVoice::Recommended, vec![song("First"), song("Nowhere")])];
        let away = crate::discover::Discover::new(vec![], None);
        svc.recommend().prepare_songs(Some(&svc.whole(&away, None, &art, &key)), me, now, proposed).await.unwrap();
        assert!(svc.recommend().songs_to_try(me, 10).await.unwrap().iter().all(|s| s.thumbnail.is_none()));

        let mut canned = Canned::ytmusic(&[("4IJI6soiQhI", "First", "Somebody", 200)]);
        canned.rows[0].thumbnail = Some("https://lh3.googleusercontent.com/first".into());
        let back = crate::discover::Discover::new(vec![std::sync::Arc::new(canned)], None);
        let whole = svc.whole(&back, None, &art, &key);
        assert_eq!(svc.recommend().look_again(&whole, me, now).await.unwrap(), 1);
        let songs = svc.recommend().songs_to_try(me, 10).await.unwrap();
        let found: Vec<_> =
            songs.iter().map(|s| (s.title.as_str(), s.thumbnail.is_some(), !s.row.is_empty())).collect();
        assert_eq!(found, [("First", true, true), ("Nowhere", false, false)], "in the same order");
    }
}
