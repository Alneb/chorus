//! Which stream is the song a playlist entry (or a listen) names [G-318]: search the providers for
//! its artist and title, and judge every row by title, artist, length and version with the shared
//! matcher (`chorus_domain::stream_match`, streaming rules). A sure row is taken without asking;
//! the rest are offered for a person to choose from, the likeliest first. Only a service's own page of the song or the
//! artist's own channel is ever sure: somebody else's upload is a guess at most ([`best_guessed`]).

use std::time::Duration;

use chorus_domain::matching::CLEAR_LENGTH_MS;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::{ProviderId, RemoteRef};
use chorus_domain::stream_evidence::Reading;
use chorus_domain::stream_match::{
    AliasRelation, AliasSource, Aliases, ArtistBasis, Kin, MatchProfile, Offer, OfferKind, Pick, Poster, SongOrigin,
    StreamScore, VersionAgreement, Wanted, could_be, kind_of, may_be_guessed, played_by_many, played_by_others,
    player_is_known, rank_versions, rank_with, read_as, same_but_for_script, score_with,
};
use chorus_providers::stream::{Kinds, RemoteHit, Tongue};
use chorus_store::{Store, StoreError};

use super::readings::other_words;
use super::search::ProviderOutcome;
use super::{Discover, SearchAnswer, SearchStatus};
use crate::error::Result;

/// Longer than a typed search waits: nobody looks at it, and an answer is kept.
const DEADLINE: Duration = Duration::from_secs(8);
const ROWS: u8 = 10;
/// Offered to choose from when none is sure.
const OFFERED: usize = 6;

/// Tell `names` what else the library calls the artist of this name: a service may write them in another
/// script, or by a name of before.
pub(crate) async fn add_library_names(store: &Store, artist: &str, names: &mut Aliases) -> Result<(), StoreError> {
    for other in store.artist_names(artist).await? {
        names.add(artist, &other, AliasRelation::Same, AliasSource::Library);
    }
    Ok(())
}

/// What the library calls the artist `hints` name.
pub(crate) async fn names_of(store: &Store, hints: &EntryHints) -> Result<Aliases, StoreError> {
    let mut names = Aliases::default();
    if let Some(artist) = &hints.artist {
        add_library_names(store, artist, &mut names).await?;
    }
    Ok(names)
}

/// What the providers have for a song.
#[derive(Debug, Clone, PartialEq)]
pub enum Identified {
    /// This row is the song.
    Sure(Box<RemoteHit>),
    /// Rows that may be it, the likeliest first. `partly`: a provider was silent, and the song may be
    /// there, so this is worth asking again soon.
    Unsure {
        hits: Vec<RemoteHit>,
        partly: bool,
    },
    NotFound(NotFound),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotFound {
    /// The entry names no title or no artist: nothing to search for.
    NoName,
    /// Every provider answered, none has it.
    NoResult,
    /// Those that answered don't have it, but not all did: worth asking again soon.
    Partly,
    /// No provider could answer: worth asking again later.
    NoProvider,
}

fn offer(h: &RemoteHit) -> Offer<'_> {
    // Albums and artists aren't judged.
    let kind = match &h.target {
        RemoteRef::Track { stream, kind } => kind_of(stream.provider(), *kind, !h.pages.is_empty()),
        RemoteRef::Album(_) | RemoteRef::Artist(_) => OfferKind::Upload,
    };
    Offer {
        title: &h.title,
        artists: &h.artists,
        album: h.album.as_deref(),
        duration_ms: h.duration_ms,
        version: h.version,
        kind,
    }
}

/// An upload called "Artist - Song" as the song it is, by its artist; a cover stays with who uploaded it.
fn cleaned(kin: Kin, hit: RemoteHit, wanted: &Wanted<'_>) -> VersionHit {
    let read = chorus_domain::upload::as_wanted(&hit.title, wanted.title, wanted.artist);
    let (title, artists) = match read {
        Some(read) if kin == Kin::Cover => (read.title, hit.artists.clone()),
        Some(read) => (read.title, vec![read.artist]),
        None => (hit.title.clone(), hit.artists.clone()),
    };
    VersionHit { kin, title, artists, hit }
}

/// Which row to take for a song whose length nobody told: its title and artist as asked for, a song and
/// not an upload, and every such row as long as the others. They are one recording then; a concert or a
/// long version among them would show by its length, and leaves the choice to a person.
fn agreed(ranked: &[(usize, StreamScore)], offers: &[Offer<'_>]) -> Option<usize> {
    let same = ranked.iter().filter(|(_, s)| {
        s.exact
            && s.basis == ArtistBasis::Credited
            && s.kind == OfferKind::Song
            && s.version != VersionAgreement::Conflicting
    });
    let mut lengths = Vec::new();
    let mut first = None;
    for (i, _) in same {
        lengths.push(offers[*i].duration_ms?);
        first = first.or(Some(*i));
    }
    let apart = lengths.iter().max()? - lengths.iter().min()?;
    first.filter(|_| apart <= CLEAR_LENGTH_MS)
}

/// The rows of two searches, each once.
fn once_each(hits: Vec<RemoteHit>) -> Vec<RemoteHit> {
    let mut all: Vec<RemoteHit> = Vec::with_capacity(hits.len());
    for h in hits {
        if !all.iter().any(|a| a.target == h.target) {
            all.push(h);
        }
    }
    all
}

/// Songs `told` in another language, beside the rows `known` in English: the same song is one id, so it goes by the
/// title of either with the artist of either, as a playlist may write it.
fn told_twice(known: &[RemoteHit], told: Vec<RemoteHit>) -> Vec<RemoteHit> {
    let mut all = Vec::new();
    for own in told {
        // First, as of rows that fit equally well the first is taken.
        all.push(own.clone());
        if let Some(english) = known.iter().find(|k| k.target == own.target) {
            all.push(RemoteHit { artists: english.artists.clone(), plays: english.plays, ..own.clone() });
            all.push(RemoteHit { artists: own.artists, ..english.clone() });
        }
    }
    all.retain(|h| !known.contains(h));
    all
}

/// The names of artists and albums `told` in another language, each with the one a service gives by default.
#[derive(Default)]
struct UsualNames(Vec<(String, String)>);

impl UsualNames {
    /// From the songs that are in both answers.
    fn from_both(known: &[RemoteHit], told: &[RemoteHit]) -> Self {
        let mut pairs = Vec::new();
        let by_page = known.iter().flat_map(|k| k.pages.iter().zip(&k.artists));
        let usual_of = |page: &String| by_page.clone().find(|(p, _)| *p == page).map(|(_, name)| name.clone());
        for own in told {
            // An artist's page is the same in both, whichever songs they have.
            let paged = own.artists.iter().zip(&own.pages);
            pairs.extend(paged.filter_map(|(name, page)| Some((name.clone(), usual_of(page)?))));
            let Some(usual) = known.iter().find(|k| k.target == own.target) else { continue };
            pairs.extend(own.album.clone().zip(usual.album.clone()));
            if own.artists.len() == usual.artists.len() {
                pairs.extend(own.artists.iter().cloned().zip(usual.artists.iter().cloned()));
            }
        }
        Self(pairs)
    }

    fn of(&self, name: &str) -> String {
        self.0.iter().find(|(own, _)| own == name).map_or(name, |(_, usual)| usual).to_owned()
    }

    /// `hit` by the artist and on the album as every other song and page of the service names them, so that a
    /// second language makes no second artist or album. Its title stays in the language of who asked.
    fn put_on(&self, hit: &mut RemoteHit) {
        hit.artists = hit.artists.iter().map(|a| self.of(a)).collect();
        hit.album = hit.album.as_deref().map(|a| self.of(a));
    }

    fn put_on_found(&self, found: &mut Identified) {
        match found {
            Identified::Sure(hit) => self.put_on(hit),
            Identified::Unsure { hits, .. } => hits.iter_mut().for_each(|h| self.put_on(h)),
            Identified::NotFound(_) => {}
        }
    }
}

/// [`judge_read`] over the rows `known` by their usual names and those `told` in the song's language.
fn judge_twice(
    hints: &EntryHints,
    readings: &[Reading],
    names: &Aliases,
    known: &[RemoteHit],
    told: Vec<RemoteHit>,
) -> Identified {
    let usual = UsualNames::from_both(known, &told);
    let rows = [known, &told_twice(known, told)].concat();
    let mut found = judge_read(hints, readings, names, &rows);
    usual.put_on_found(&mut found);
    found
}

/// The first `OFFERED` songs of a ranking, each once, by the names that fit best.
fn offered(ranked: &[(usize, StreamScore)], playable: &[&RemoteHit]) -> Vec<RemoteHit> {
    let mut hits = once_each(ranked.iter().map(|(i, _)| playable[*i].clone()).collect());
    hits.truncate(OFFERED);
    hits
}

/// A hint that says something.
fn said(t: Option<&str>) -> Option<&str> {
    t.map(str::trim).filter(|t| !t.is_empty())
}

/// Other words for a song its artist and title didn't find: with the first of many artists alone, else with its album.
fn fewer_words(title: &str, artist: &str, album: Option<&str>) -> Option<String> {
    let mut all = artist.split([',', ';']).map(str::trim).filter(|n| !n.is_empty());
    match (all.next(), all.count()) {
        (Some(first), others) if others >= 2 => Some(format!("{first} {title}")),
        _ => album.map(|album| format!("{title} {album}")),
    }
}

/// The title and the artist, when they say something. A program that knew neither may write "undefined" for both.
fn named(hints: &EntryHints) -> Option<(&str, &str)> {
    let (title, artist) = (said(hints.title.as_deref())?, said(hints.artist.as_deref())?);
    (title != artist || !["undefined", "null"].contains(&title)).then_some((title, artist))
}

/// [`judge_as`] for the song `hints` name, which is also called as `readings` say.
pub(super) fn judge_read(hints: &EntryHints, readings: &[Reading], names: &Aliases, rows: &[RemoteHit]) -> Identified {
    match wanted_of(hints) {
        Some(wanted) => judge_as(&wanted, readings, names, rows),
        None => Identified::NotFound(NotFound::NoName),
    }
}

/// The song `hints` name, to match rows against; `None`: they name none.
pub(crate) fn wanted_of(hints: &EntryHints) -> Option<Wanted<'_>> {
    let (title, artist) = named(hints)?;
    let (album, duration_ms) = (said(hints.album.as_deref()), hints.duration_ms);
    Some(Wanted { title, artist, album, duration_ms, origin: SongOrigin::Release })
}

/// The verdict over the rows (playable ones; albums and artists are not asked for). `names`: what else
/// the artists are called. A row that has too little in common with the song is no answer ([`could_be`]).
fn judge_as(wanted: &Wanted<'_>, readings: &[Reading], names: &Aliases, hits: &[RemoteHit]) -> Identified {
    let playable: Vec<&RemoteHit> =
        hits.iter().filter(|h| matches!(h.target, RemoteRef::Track { .. }) && !h.artists.is_empty()).collect();
    let offers: Vec<Offer<'_>> = playable.iter().map(|h| offer(h)).collect();
    let mut ranked = rank_with(wanted, readings, &offers, names);
    let read: Vec<Wanted<'_>> = readings.iter().filter_map(|r| read_as(wanted, r)).collect();
    ranked.retain(|(i, s)| std::iter::once(wanted).chain(&read).any(|w| could_be(w, &offers[*i], s)));
    // A service's own page before the artist's channel, whichever fits a little better.
    let takes = ranked.iter().filter(|(_, s)| s.pick(MatchProfile::Stream) == Pick::Take);
    let sure = takes.min_by_key(|(_, s)| s.poster).map(|(i, _)| *i);
    // Without a length to compare, a same-titled other recording can't be told apart, unless there is none.
    let sure = match wanted.duration_ms {
        Some(_) => sure,
        None => sure.filter(|_| wanted.album.is_some()).or_else(|| agreed(&ranked, &offers)),
    };
    let told = |i: usize| matches!(offers[i].kind, OfferKind::Song | OfferKind::Page);
    let sure = sure.or_else(|| {
        ranked.iter().find(|(i, s)| told(*i) && same_but_for_script(wanted, &offers[*i], s)).map(|(i, _)| *i)
    });
    // Of a piece only its composer's name is known: any orchestra's would do, and be wrong.
    let rows: Vec<_> = ranked.iter().map(|(i, s)| (&offers[*i], s)).collect();
    let many = sure.is_some() && played_by_many(wanted, &rows, names);
    let sure = sure.filter(|sure| {
        !many || ranked.iter().any(|(i, s)| i == sure && player_is_known(wanted, &offers[*i], s, names))
    });
    let other = |i: usize| ranked.iter().any(|(r, s)| *r == i && played_by_others(wanted, &offers[i], s, names));
    match sure.filter(|i| !other(*i)) {
        Some(i) => Identified::Sure(Box::new(playable[i].clone())),
        None if ranked.is_empty() => Identified::NotFound(NotFound::NoResult),
        None => Identified::Unsure { hits: offered(&ranked, &playable), partly: false },
    }
}

/// The row of `hits` that plays for the song until a person says which it is: of those that may ([`may_be_guessed`])
/// the best trusted, then the first. `asked`: what it was looked for as, one way or another.
pub(crate) fn best_guessed<'a>(asked: &[EntryHints], names: &Aliases, hits: &'a [RemoteHit]) -> Option<&'a RemoteHit> {
    let poster = |hit: &RemoteHit| {
        let offer = offer(hit);
        let scores = asked.iter().filter_map(wanted_of).map(|w| score_with(&w, &offer, names));
        scores.filter(|s| may_be_guessed(&offer, s)).map(|s| s.poster).min()
    };
    let tracks = hits.iter().filter(|h| matches!(h.target, RemoteRef::Track { .. }));
    tracks.filter_map(|h| Some((poster(h)?, h))).min_by_key(|(poster, _)| *poster).map(|(_, hit)| hit)
}

/// What a service's own search gave for a song that an upload plays.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Official {
    pub hit: Option<RemoteHit>,
    /// Every service answered: when there is no row, none has it.
    pub whole: bool,
}

/// One of a song's versions at a provider, called as the song is.
#[derive(Debug, Clone, PartialEq)]
pub struct VersionHit {
    pub kin: Kin,
    pub title: String,
    pub artists: Vec<String>,
    /// As the provider lists it.
    pub hit: RemoteHit,
}

/// What the providers have of a song, for its page.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Versions {
    /// The same title by the same artist (an upload counts when its title names them): studio, live,
    /// remix, whoever uploaded it. The same recording first, then by length; covers last.
    pub hits: Vec<VersionHit>,
    /// Providers that gave no answer: the list may lack theirs.
    pub silent: Vec<chorus_domain::stream::ProviderId>,
}

/// Rows of each provider looked through for versions.
const VERSION_ROWS: u8 = 20;

impl Discover {
    /// Every version the providers have of the song `wanted` names. Unlike [`Self::identify`] it
    /// doesn't choose, so a concert or a fan's upload is listed too.
    pub async fn versions(&self, wanted: &Wanted<'_>) -> Result<Versions> {
        let words = format!("{} {}", wanted.artist, wanted.title);
        let answer = self.search(&words, Kinds::TRACKS, VERSION_ROWS, DEADLINE).await?;
        let silent = answer.providers.iter().filter(|p| !matches!(p.status, SearchStatus::Ok { .. }));
        let silent = silent.map(|p| p.provider).collect();
        let offers: Vec<Offer<'_>> = answer.hits.iter().map(offer).collect();
        let hits = rank_versions(wanted, &offers)
            .iter()
            .map(|(i, kin)| cleaned(*kin, answer.hits[*i].clone(), wanted))
            .collect();
        Ok(Versions { hits, silent })
    }

    /// Which row is the song `hints` name, knowing what the library calls its artist.
    pub async fn identify(&self, store: &Store, hints: &EntryHints) -> Result<Identified> {
        self.identify_as(hints, &names_of(store, hints).await?).await
    }

    /// YouTube Music's or Bandcamp's own row of the song `hints` name, by its artist: never an upload. `None`: YouTube
    /// Music, which has most songs, didn't answer.
    pub(crate) async fn official_row(&self, hints: &EntryHints, names: &Aliases) -> Result<Option<Official>> {
        let Some(wanted) = wanted_of(hints) else { return Ok(Some(Official { hit: None, whole: false })) };
        let words = format!("{} {}", wanted.artist, wanted.title);
        let shops = |p| matches!(p, ProviderId::YtMusic | ProviderId::Bandcamp);
        let answer = self.search_at(shops, &words, Kinds::TRACKS, ROWS, DEADLINE).await?;
        let answered = |p: &ProviderOutcome| matches!(p.status, SearchStatus::Ok { .. });
        if !answer.providers.iter().any(|p| p.provider == ProviderId::YtMusic && answered(p)) {
            return Ok(None);
        }
        let own = |h: &RemoteHit| {
            let s = score_with(&wanted, &offer(h), names);
            s.poster == Poster::Service && s.basis == ArtistBasis::Credited
        };
        let mut rows: Vec<RemoteHit> = answer.hits.iter().filter(|h| own(h)).cloned().collect();
        let readings = self.readings(hints, names).await;
        let mut found = judge_read(hints, &readings, names, &rows);
        if !matches!(found, Identified::Sure(_)) {
            self.learn_length(&wanted, names, &mut rows).await;
            found = judge_read(hints, &readings, names, &rows);
        }
        let hit = match found {
            Identified::Sure(hit) => Some(*hit),
            Identified::Unsure { .. } | Identified::NotFound(_) => None,
        };
        Ok(Some(Official { hit, whole: answer.providers.iter().all(answered) }))
    }

    /// Learn the length of the first of `rows` that is the song in all but that: Bandcamp's search tells none, its page does.
    pub(super) async fn learn_length(&self, wanted: &Wanted<'_>, names: &Aliases, rows: &mut [RemoteHit]) {
        let is_it = |h: &RemoteHit| {
            let s = score_with(wanted, &offer(h), names);
            s.exact && s.poster == Poster::Service
        };
        let row = rows.iter_mut().find(|h| h.duration_ms.is_none() && is_it(h));
        if let Some(row) = row
            && let RemoteRef::Track { stream, .. } = &row.target
            && let Ok(audio) = self.audio(stream).await
        {
            row.duration_ms = audio.resolved().duration_ms;
        }
    }

    /// The verdict over rows kept from an earlier search: no provider is asked.
    pub(crate) async fn judge_kept(&self, hints: &EntryHints, names: &Aliases, rows: &[RemoteHit]) -> Identified {
        judge_read(hints, &self.readings(hints, names).await, names, rows)
    }

    /// As [`Self::identify`], with these names for the artists.
    pub async fn identify_as(&self, hints: &EntryHints, names: &Aliases) -> Result<Identified> {
        self.identify_by(hints, names, true).await
    }

    /// `answer` with what the services have for `words` too, each row once.
    async fn also_searched(&self, mut answer: SearchAnswer, words: &str) -> Result<SearchAnswer> {
        answer.hits.extend(self.search(words, Kinds::TRACKS, ROWS, DEADLINE).await?.hits);
        answer.hits = once_each(answer.hits);
        Ok(answer)
    }

    /// As [`Self::identify_as`]. The other names the song has by its ISRC always count for the rows; the services are
    /// asked once more in those words only if `ask_again`.
    pub(crate) async fn identify_by(&self, hints: &EntryHints, names: &Aliases, ask_again: bool) -> Result<Identified> {
        let Some((title, artist)) = named(hints) else {
            return Ok(Identified::NotFound(NotFound::NoName));
        };
        let readings = self.readings(hints, names).await;
        let mut answer = self.search(&format!("{artist} {title}"), Kinds::TRACKS, ROWS, DEADLINE).await?;
        let mut found = judge_read(hints, &readings, names, &answer.hits);
        if ask_again
            && !matches!(found, Identified::Sure(_))
            && let Some(words) = other_words(hints, &readings)
        {
            answer = self.also_searched(answer, &words).await?;
            found = judge_read(hints, &readings, names, &answer.hits);
        }
        // A long list of names hides the song from a search: once more by fewer, or by its album.
        if matches!(found, Identified::NotFound(NotFound::NoResult))
            && let Some(words) = fewer_words(title, artist, said(hints.album.as_deref()))
        {
            answer = self.also_searched(answer, &words).await?;
            found = judge_read(hints, &readings, names, &answer.hits);
        }
        let names_of = [Some(title), Some(artist), said(hints.album.as_deref())];
        if !matches!(found, Identified::Sure(_))
            && let Some(tongue) = Tongue::of(names_of.into_iter().flatten())
        {
            let own = self.songs_told_in(tongue, &format!("{artist} {title}"), ROWS, DEADLINE).await?;
            found = judge_twice(hints, &readings, names, &answer.hits, own.hits);
            answer.providers.extend(own.providers);
        }
        let answered = answer.providers.iter().filter(|p| matches!(p.status, SearchStatus::Ok { .. })).count();
        if answered == 0 && !matches!(found, Identified::Sure(_)) {
            return Ok(Identified::NotFound(NotFound::NoProvider));
        }
        Ok(match found {
            Identified::NotFound(NotFound::NoResult) if answered < answer.providers.len() => {
                Identified::NotFound(NotFound::Partly)
            }
            Identified::Unsure { hits, .. } => Identified::Unsure { hits, partly: answered < answer.providers.len() },
            found => found,
        })
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::stream::TrackKind;
    use chorus_domain::title::RecordingVersion;

    use super::*;

    fn judge(wanted: &Wanted<'_>, names: &Aliases, hits: &[RemoteHit]) -> Identified {
        judge_as(wanted, &[], names, hits)
    }

    fn judge_hints(hints: &EntryHints, names: &Aliases, rows: &[RemoteHit]) -> Identified {
        judge_read(hints, &[], names, rows)
    }

    fn row(title: &str, artist: &str, ms: u64, version: RecordingVersion) -> RemoteHit {
        RemoteHit {
            target: RemoteRef::Track { stream: "ytmusic:4IJI6soiQhI".parse().unwrap(), kind: TrackKind::Song },
            title: title.into(),
            version,
            artists: vec![artist.into()],
            album: None,
            duration_ms: Some(ms),
            year: None,
            thumbnail: None,
            explicit: false,
            isrc: None,
            album_type: None,
            plays: None,
            pages: Vec::new(),
            album_page: None,
        }
    }

    #[test]
    fn a_song_not_found_is_looked_for_in_fewer_words() {
        let words = |artist, album| fewer_words("Harbour", artist, album);
        assert_eq!(words("Ada, Ben, Cleo", Some("Tide")).as_deref(), Some("Ada Harbour"));
        assert_eq!(words("Ada; Ben; Cleo", None).as_deref(), Some("Ada Harbour"));
        assert_eq!(words("Ada, Ben", Some("Tide")).as_deref(), Some("Harbour Tide"), "a band may be called so");
        assert_eq!(words("Ada", Some("Tide")).as_deref(), Some("Harbour Tide"));
        assert_eq!(words("Ada", None), None, "nothing else is known of it");
    }

    const WANTED: Wanted<'static> = Wanted {
        title: "Karma Police",
        artist: "Radiohead",
        album: None,
        duration_ms: Some(264_000),
        origin: SongOrigin::Release,
    };

    /// Godspeed You! Black Emperor, 2026-12-14: not on YouTube Music, only uploads on YouTube.
    #[tokio::test]
    async fn versions_list_uploads_and_concerts_but_no_other_songs() {
        let video = |id: &str, title: &str, channel: &str, ms| RemoteHit {
            target: RemoteRef::Track { stream: format!("youtube:{id}").parse().unwrap(), kind: TrackKind::Video },
            version: chorus_domain::title::Title::parse(title).version(),
            ..row(title, channel, ms, RecordingVersion::Original)
        };
        let mut canned = super::super::Canned::ytmusic(&[]);
        canned.id = chorus_domain::stream::ProviderId::YouTube;
        canned.rows = vec![
            video("4IJI6soiQhI", "Godspeed You! Black Emperor - East Hastings", "some fan", 1_078_000),
            video("tIOBLlehkpA", "Godspeed You! Black Emperor - East Hastings (Live)", "another fan", 1_200_000),
            video("aaaaaaaaaaa", "Godspeed You! Black Emperor - East Hastings Street walk", "a third", 900_000),
        ];
        let d = Discover::new(vec![std::sync::Arc::new(canned)], None);
        let wanted = Wanted {
            title: "East Hastings",
            artist: "Godspeed You! Black Emperor",
            album: None,
            duration_ms: Some(1_078_000),
            origin: SongOrigin::Release,
        };
        let found = d.versions(&wanted).await.unwrap();
        let titles: Vec<&str> = found.hits.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles.len(), 2, "{titles:?}");
        assert_eq!(titles, ["East Hastings", "East Hastings (Live)"], "without the artist an upload writes before it");
        assert_eq!(found.hits[0].artists, ["Godspeed You! Black Emperor"]);
        assert_eq!(found.hits.iter().map(|h| h.kin).collect::<Vec<_>>(), [Kin::Same, Kin::Version]);
    }

    /// "Mala Vida" by Mano Negra was a stranger's mashup at SoundCloud, though YouTube Music has the song (owner,
    /// 2026-12-26).
    #[test]
    fn a_services_own_row_is_taken_and_a_strangers_is_a_guess_at_most() {
        let at = |stream: &str, title: &str, by: &str| RemoteHit {
            target: RemoteRef::Track { stream: stream.parse().unwrap(), kind: TrackKind::Upload },
            ..row(title, by, 264_000, RecordingVersion::Unknown)
        };
        let video = |id: &str, title: &str, by: &str| RemoteHit {
            target: RemoteRef::Track { stream: format!("youtube:{id}").parse().unwrap(), kind: TrackKind::Video },
            ..at("soundcloud:1", title, by)
        };
        let mashup = at("soundcloud:2", "Radiohead Vs Moth - Karma Police", "DJ Somebody");
        let fan = at("soundcloud:3", "Radiohead - Karma Police", "Somebody");
        let named = at("soundcloud:4", "Karma Police", "Radiohead");
        let channel = video("aaaaaaaaaaa", "Karma Police", "Radiohead");
        // Longer by two seconds: the others fit better.
        let own = row("Karma Police", "Radiohead", 266_000, RecordingVersion::Original);
        let none = Aliases::default();
        let sure = |rows: &[&RemoteHit]| {
            let rows: Vec<RemoteHit> = rows.iter().map(|h| (*h).clone()).collect();
            match judge(&WANTED, &none, &rows) {
                Identified::Sure(hit) => Some(hit.target.provider()),
                _ => None,
            }
        };
        assert_eq!(sure(&[&mashup, &fan, &named, &channel, &own]), Some(ProviderId::YtMusic));
        assert_eq!(sure(&[&mashup, &fan, &named, &channel]), Some(ProviderId::YouTube), "the artist's channel");
        assert_eq!(sure(&[&mashup, &fan, &named]), None, "anybody may take a band's name there");
        let asked = [EntryHints {
            title: Some("Karma Police".into()),
            artist: Some("Radiohead".into()),
            duration_ms: Some(264_000),
            ..EntryHints::default()
        }];
        assert_eq!(best_guessed(&asked, &none, &[mashup.clone(), fan.clone()]), Some(&fan));
        assert_eq!(best_guessed(&asked, &none, &[fan.clone(), own.clone()]), Some(&own));
        assert_eq!(best_guessed(&asked, &none, &[mashup]), None);
        // An account SoundCloud vouches for is the artist's.
        let vouched = RemoteHit { pages: vec!["77".into()], ..named };
        assert_eq!(sure(&[&fan, &vouched]), Some(ProviderId::SoundCloud));
    }

    #[test]
    fn title_artist_and_length_together_make_a_row_sure() {
        let live = row("Karma Police", "Radiohead", 301_000, RecordingVersion::Live);
        let right = row("Karma Police", "Radiohead", 263_500, RecordingVersion::Original);
        assert_eq!(
            judge(&WANTED, &Aliases::default(), &[live.clone(), right.clone()]),
            Identified::Sure(Box::new(right.clone()))
        );
        let cover = RemoteHit {
            target: RemoteRef::Track { stream: "ytmusic:tIOBLlehkpA".parse().unwrap(), kind: TrackKind::Song },
            ..row("Karma Police", "The Cover Band", 264_000, RecordingVersion::Original)
        };
        let Identified::Unsure { hits: offered, .. } = judge(&WANTED, &Aliases::default(), &[cover, live]) else {
            panic!("neither is sure")
        };
        assert_eq!(offered.len(), 2);
        assert_eq!(judge(&WANTED, &Aliases::default(), &[]), Identified::NotFound(NotFound::NoResult));
        // No length and no album: sure when every row of the song is one recording…
        let vague = Wanted { duration_ms: None, ..WANTED };
        let judged = |rows: &[RemoteHit]| judge(&vague, &Aliases::default(), rows);
        let single = row("Karma Police", "Radiohead", 260_000, RecordingVersion::Original);
        assert_eq!(judged(&[right.clone(), single]), Identified::Sure(Box::new(right.clone())));
        // …and a person chooses between two takes.
        let long = row("Karma Police", "Radiohead", 420_000, RecordingVersion::Original);
        assert!(matches!(judged(&[right, long]), Identified::Unsure { .. }));
        let upload = RemoteHit {
            target: RemoteRef::Track { stream: "youtube:4IJI6soiQhI".parse().unwrap(), kind: TrackKind::Video },
            ..row("Radiohead - Karma Police", "some fan", 264_000, RecordingVersion::Original)
        };
        assert!(matches!(judged(&[upload]), Identified::Unsure { .. }), "an upload says too little");
    }

    /// Songs of a soundtrack whose composer the text and the service write in two scripts (2026-12-23).
    #[test]
    fn a_song_is_the_same_when_only_the_script_of_its_artist_differs() {
        let album = "Jujutsu Kaisen (Original Television Soundtrack)";
        let wanted = |duration_ms| Wanted {
            title: "Working Overtime",
            artist: "照井順政",
            album: Some(album),
            duration_ms,
            origin: SongOrigin::Release,
        };
        let on = |artist: &str, album: &str| RemoteHit {
            album: Some(album.into()),
            ..row("Working Overtime", artist, 130_000, RecordingVersion::Original)
        };
        let is = |ms, hit: RemoteHit| matches!(judge(&wanted(ms), &Aliases::default(), &[hit]), Identified::Sure(_));
        assert!(is(Some(129_000), on("Yoshimasa Terui", album)));
        assert!(is(None, on("Yoshimasa Terui", album)));
        assert!(!is(Some(200_000), on("Yoshimasa Terui", album)), "another length");
        assert!(!is(None, on("Yoshimasa Terui", "Another Album")), "another album");
        assert!(!is(None, on("別の人", album)), "another name in the same script");
    }

    #[test]
    fn undefined_by_undefined_names_no_song() {
        let song = |title: &str, artist: &str| EntryHints {
            title: Some(title.into()),
            artist: Some(artist.into()),
            ..EntryHints::default()
        };
        let rows = [row("Undefined", "Somebody", 200_000, RecordingVersion::Original)];
        let found = |hints| judge_hints(&hints, &Aliases::default(), &rows);
        assert_eq!(found(song("undefined", "undefined")), Identified::NotFound(NotFound::NoName));
        assert_ne!(found(song("Undefined", "Somebody")), Identified::NotFound(NotFound::NoName));
        assert_eq!(named(&song("Weezer", "Weezer")), Some(("Weezer", "Weezer")));
    }

    /// A search answers with something for any words: another song is no guess for one no service has.
    #[test]
    fn rows_that_have_nothing_of_the_song_are_no_answer() {
        let other = row("Trip Trip Trip", "Some Band", 263_000, RecordingVersion::Original);
        let same_people = row("Creep", "Radiohead", 238_000, RecordingVersion::Original);
        assert_eq!(
            judge(&WANTED, &Aliases::default(), &[other, same_people]),
            Identified::NotFound(NotFound::NoResult)
        );
    }

    /// "少年の朝の歌" by 平野義久 (2026-12-22): the service writes the artist in Latin letters.
    #[test]
    fn an_artist_goes_by_every_name_known_for_them() {
        let wanted = Wanted {
            title: "少年の朝の歌",
            artist: "平野義久",
            album: None,
            duration_ms: Some(120_000),
            origin: SongOrigin::Release,
        };
        let found = row("少年の朝の歌", "Yoshihisa Hirano", 121_000, RecordingVersion::Original);
        let rows = [found.clone()];
        assert!(matches!(judge(&wanted, &Aliases::default(), &rows), Identified::Unsure { .. }));
        let mut names = Aliases::default();
        names.add("平野義久", "Yoshihisa Hirano", AliasRelation::Same, AliasSource::MusicBrainz);
        assert_eq!(judge(&wanted, &names, &rows), Identified::Sure(Box::new(found)));
    }

    /// YouTube Music on 2026-12-24: one song, told in English and in Japanese.
    #[tokio::test]
    async fn a_song_is_known_by_the_name_it_has_in_its_own_language() {
        let is = |id: &str, title: &str, artist: &str, album: &str, ms| RemoteHit {
            target: RemoteRef::Track { stream: format!("ytmusic:{id}").parse().unwrap(), kind: TrackKind::Song },
            album: Some(album.into()),
            ..row(title, artist, ms, RecordingVersion::Original)
        };
        let english = [is("3coZho08LJ4", "夜明け前 - before the dawn", "kensuke ushio", "Bakebake", 119_000)];
        let own = is("3coZho08LJ4", "夜明け前", "牛尾憲輔", "ばけばけ", 119_000);
        // Only the Japanese answer has it; the artist and the album are known by the song in both.
        let second = is("tIOBLlehkpA", "霧の朝", "牛尾憲輔", "ばけばけ", 150_000);
        let told = vec![is("Auk6Q8zcNwo", "夜明け", "牛尾憲輔", "平家物語", 290_000), second.clone(), own.clone()];
        let wanted = |title: &str, artist: &str, ms| EntryHints {
            title: Some(title.into()),
            artist: Some(artist.into()),
            duration_ms: Some(ms),
            ..EntryHints::default()
        };
        let none = Aliases::default();
        let judged = |w: &EntryHints| judge_twice(w, &[], &none, &english, told.clone());
        let japanese = wanted("夜明け前", "牛尾憲輔", 119_500);
        assert!(!matches!(judge_hints(&japanese, &none, &english), Identified::Sure(_)), "English doesn't tell");
        for (w, song) in [(&japanese, &own), (&wanted("霧の朝", "牛尾憲輔", 150_400), &second)] {
            let Identified::Sure(hit) = judged(w) else { panic!("{:?}", judged(w)) };
            assert_eq!((&hit.target, &hit.title), (&song.target, &song.title));
            let on = (hit.artists[0].as_str(), hit.album.as_deref());
            assert_eq!(on, ("kensuke ushio", Some("Bakebake")), "as the artist's other songs are kept");
        }
        let Identified::Unsure { hits, .. } = judged(&wanted("夜明け前", "牛尾憲輔", 200_000)) else {
            panic!("another length is no sure match")
        };
        assert_eq!(hits.len(), once_each(hits.clone()).len(), "each song is offered once");

        // The question is asked: only the answer in Japanese has the song here.
        let mut canned = super::super::Canned::ytmusic(&[]);
        let nothing = Discover::new(vec![std::sync::Arc::new(canned.clone())], None);
        canned.told = told.clone();
        let service = Discover::new(vec![std::sync::Arc::new(canned)], None);
        let found = service.identify_as(&japanese, &none).await.unwrap();
        assert_eq!(found, Identified::Sure(Box::new(own)));
        let found = nothing.identify_as(&japanese, &none).await.unwrap();
        assert_eq!(found, Identified::NotFound(NotFound::NoResult));
    }

    #[test]
    fn two_answers_about_one_song_are_told_apart_by_its_id_only() {
        let english = row("One Summer's Day", "Joe Hisaishi", 240_000, RecordingVersion::Original);
        let own = row("あの夏へ", "久石譲", 240_000, RecordingVersion::Original);
        let names: Vec<_> = told_twice(std::slice::from_ref(&english), vec![own.clone()])
            .into_iter()
            .map(|h| (h.title, h.artists.concat()))
            .collect();
        let pair = |t: &str, a: &str| (t.to_owned(), a.to_owned());
        assert_eq!(
            names,
            [pair("あの夏へ", "久石譲"), pair("あの夏へ", "Joe Hisaishi"), pair("One Summer's Day", "久石譲")]
        );
        assert!(told_twice(std::slice::from_ref(&english), vec![english.clone()]).is_empty(), "told alike: once");
        assert_eq!(told_twice(&[], vec![own.clone()]), std::slice::from_ref(&own));
        // No song is in both answers, but one of each is by the artist of one page.
        let paged = |hit: &RemoteHit, id: &str| RemoteHit {
            target: RemoteRef::Track { stream: format!("ytmusic:{id}").parse().unwrap(), kind: TrackKind::Song },
            pages: vec!["UChisaishi".into()],
            ..hit.clone()
        };
        let usual = UsualNames::from_both(&[paged(&english, "3coZho08LJ4")], &[paged(&own, "Auk6Q8zcNwo")]);
        assert_eq!((usual.of("久石譲"), usual.of("あの夏へ")), ("Joe Hisaishi".into(), "あの夏へ".into()));
    }

    /// A song of the public test set, and what YouTube Music answered for it on 2026-12-24.
    #[derive(serde::Deserialize)]
    struct Case {
        title: String,
        artist: String,
        album: Option<String>,
        secs: u64,
        /// What is hard about it.
        why: String,
        /// The rows that are the song, marked by hand. None: whatever is taken is wrong.
        right: Vec<usize>,
        /// The rows that are the song for somebody who only gave its names, where `right` is of one take of it.
        #[serde(default)]
        by_name: Option<Vec<usize>>,
        rows: Vec<Row>,
    }

    /// Title, artists, album and seconds.
    type Row = (String, Vec<String>, Option<String>, Option<u64>);

    /// A wrong song is worse than a question [G-171]. How many are sure may only rise.
    #[test]
    fn the_public_test_set_is_never_answered_wrong() {
        let set = include_str!("../../tests/fixtures/stream-search.jsonl");
        let set: Vec<Case> = set.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let could = set.iter().filter(|c| !c.right.is_empty()).count();
        let mut wrong = Vec::new();
        let mut asked = Vec::new();
        // All that a playlist can say; without the album; and only the names, as in a list of listens.
        for (says, album, length, at_least) in
            [("all", true, true, 40), ("no album", false, true, 40), ("names", false, false, 34)]
        {
            let mut sure = 0;
            for c in &set {
                let right = c.by_name.as_ref().filter(|_| !length).unwrap_or(&c.right);
                let rows: Vec<RemoteHit> = c
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(i, (title, artists, album, secs))| RemoteHit {
                        target: RemoteRef::Track {
                            stream: format!("ytmusic:row{i:08}").parse().unwrap(),
                            kind: TrackKind::Song,
                        },
                        version: chorus_domain::title::Title::parse(title).version(),
                        artists: artists.clone(),
                        album: album.clone(),
                        duration_ms: secs.map(|s| s * 1000),
                        ..row(title, "", 0, RecordingVersion::Original)
                    })
                    .collect();
                let wanted = Wanted {
                    title: &c.title,
                    artist: &c.artist,
                    album: c.album.as_deref().filter(|_| album),
                    duration_ms: length.then_some(c.secs * 1000),
                    origin: SongOrigin::Release,
                };
                match judge(&wanted, &Aliases::default(), &rows) {
                    Identified::Sure(hit) => {
                        let at = rows.iter().position(|r| r.target == hit.target).unwrap();
                        sure += 1;
                        if !right.contains(&at) {
                            wrong.push(format!("{says}: {} by {} ({}): {}", c.title, c.artist, c.why, hit.title));
                        }
                    }
                    _ if right.is_empty() => {}
                    _ => asked.push(format!("{says}: {} by {} ({})", c.title, c.artist, c.why)),
                }
            }
            println!("{says}: {sure} sure of {could}");
            assert!(sure >= at_least, "{says}: only {sure} sure of {could}; asked: {asked:#?}");
        }
        println!("asked: {asked:#?}");
        assert_eq!(wrong, [""; 0], "a wrong song is taken");
    }
}
