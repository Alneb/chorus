//! Correcting a song, an album or an artist, for everybody on the server: its names, genres and picture, and the
//! records of other sources it was matched with. Only for who may (`Me::curate`): a guest never, so nobody else is told
//! here what a source or a file says. Each correction is one the library's history can take back.

use std::sync::Arc;

use chorus_client_core::api::{Api, Failure};
use chorus_client_core::cover::Of;
use chorus_client_core::format::clock;
use chorus_domain::catalog::ArtistKind;
use chorus_domain::curation::LibraryEntity;
use chorus_domain::id::{ArtistUid, EventUid, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_domain::rating::TargetKind;
use chorus_domain::release::PrimaryType;
use chorus_domain::source::Source;
use chorus_domain::title::RecordingVersion;
use chorus_wire::edits::{ArtistEdit, CreditPartIn, RecordingEdit, ReleaseEdit, ReleaseGroupEdit};
use chorus_wire::info::InfoDto;
use chorus_wire::metadata::{EntitySources, UseClaimIn};

use crate::app::{Chorus, recording_of};
use crate::live::Live;
use crate::shelf::capital;
use crate::views::{Place, Trouble};

/// More changes than one correction makes to one thing.
const CHANGES: u32 = 20;
/// What the server takes as a picture.
const LARGEST: usize = 20 * 1024 * 1024;

/// What can be corrected of a song, an album or an artist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CorrectPart {
    Title,
    /// Who an album is by.
    By,
    Name,
    SortedAs,
    /// What tells two artists of one name apart.
    WhichOne,
    Version,
    Kind,
    Genres,
}

/// One of the values a part can have.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OneOf {
    pub value: String,
    pub says: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToCorrect {
    pub part: CorrectPart,
    pub label: String,
    pub now: String,
    /// How it is written; empty where that is plain.
    pub hint: String,
    /// It may be emptied: then the sources say it, or nobody.
    pub may_be_empty: bool,
    /// It is one of these; empty: any words.
    pub of: Vec<OneOf>,
}

/// What one source says of one field.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Claimed {
    pub source: String,
    /// For [`Chorus::use_claim`].
    pub source_id: String,
    pub value: String,
    /// `value`, for people: a length as "3:41".
    pub says: String,
    pub shown: bool,
}

/// A field on which the sources disagree.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Disputed {
    pub field: String,
    pub label: String,
    pub claims: Vec<Claimed>,
}

/// The record of another source this was matched with.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Matched {
    pub source: String,
    /// For [`Chorus::not_this_match`].
    pub source_id: String,
    /// Its page, where it has one to look at.
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Correcting {
    pub title: String,
    /// "song", "album" or "artist".
    pub kind: String,
    pub parts: Vec<ToCorrect>,
    /// It has a picture of its own to choose; `Some(true)`: a person chose the one shown.
    pub own_picture: Option<bool>,
    pub disputed: Vec<Disputed>,
    pub matched: Vec<Matched>,
}

/// Something that can be corrected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Thing {
    Song(RecordingUid),
    Album(ReleaseGroupUid),
    Artist(ArtistUid),
}

impl Thing {
    async fn of(live: &Live, place: &Place) -> Result<Self, Trouble> {
        Ok(match place {
            Place::Song { id } => Self::Song(recording_of(live, id.parse().map_err(Trouble::of)?).await?),
            Place::Album { id } => Self::Album(id.parse().map_err(Trouble::of)?),
            Place::Artist { id } => Self::Artist(id.parse().map_err(Trouble::of)?),
            _ => return Err(Trouble::of("Only a song, an album or an artist can be corrected.")),
        })
    }

    const fn kind(self) -> TargetKind {
        match self {
            Self::Song(_) => TargetKind::Recording,
            Self::Album(_) => TargetKind::ReleaseGroup,
            Self::Artist(_) => TargetKind::Artist,
        }
    }

    const fn entity(self) -> LibraryEntity {
        match self {
            Self::Song(_) => LibraryEntity::Recording,
            Self::Album(_) => LibraryEntity::ReleaseGroup,
            Self::Artist(_) => LibraryEntity::Artist,
        }
    }

    fn id(self) -> String {
        match self {
            Self::Song(id) => id.to_string(),
            Self::Album(id) => id.to_string(),
            Self::Artist(id) => id.to_string(),
        }
    }

    /// Where its picture is chosen; a song shows its album's.
    fn picture(self) -> Result<String, Trouble> {
        match self {
            Self::Song(_) => Err(Trouble::of("A song shows its album’s cover.")),
            Self::Album(id) => Ok(format!("release-groups/{id}")),
            Self::Artist(id) => Ok(format!("artists/{id}")),
        }
    }
}

#[uniffi::export]
impl Chorus {
    /// What is said of it now, and by whom.
    pub async fn correcting(self: Arc<Self>, place: Place) -> Result<Correcting, Trouble> {
        self.curating(place, async |live, thing| correcting(&live, thing).await).await
    }

    /// Give a part of it another value; empty: none by hand. Answers what [`Self::take_back_corrections`] takes.
    pub async fn correct(
        self: Arc<Self>,
        place: Place,
        part: CorrectPart,
        value: String,
    ) -> Result<Vec<String>, Trouble> {
        self.curating(place, async move |live, thing| correct(&live, thing, part, value.trim()).await).await
    }

    /// Show what this source says of a field.
    pub async fn use_claim(
        self: Arc<Self>,
        place: Place,
        field: String,
        source: String,
        value: String,
    ) -> Result<Vec<String>, Trouble> {
        self.with_source(place, source, Some((field, value))).await
    }

    /// It isn't what this source has under that record: they are taken apart for good, unless a person takes it back.
    pub async fn not_this_match(self: Arc<Self>, place: Place, source: String) -> Result<Vec<String>, Trouble> {
        self.with_source(place, source, None).await
    }

    /// Take corrections back, as they were answered.
    pub async fn take_back_corrections(self: Arc<Self>, changes: Vec<String>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            for change in changes {
                let id: EventUid = change.parse().map_err(Trouble::of)?;
                live.session.client.api().undo_event(id).await.map_err(Trouble::of)?;
            }
            Ok(())
        })
        .await
    }

    /// Show this picture of an artist, or as the cover of an album, before any other.
    pub async fn choose_picture(self: Arc<Self>, place: Place, picture: Vec<u8>) -> Result<(), Trouble> {
        if picture.len() > LARGEST {
            return Err(Trouble::of("A picture may have 20 MB at most."));
        }
        self.curating(place, async move |live, thing| {
            live.session.client.api().choose_picture(&thing.picture()?, picture).await.map_err(Trouble::of)?;
            another_picture(&live, thing).await
        })
        .await
    }

    /// The picture its files or a source have again.
    pub async fn unchoose_picture(self: Arc<Self>, place: Place) -> Result<(), Trouble> {
        self.curating(place, async move |live, thing| {
            live.session.client.api().unchoose_picture(&thing.picture()?).await.map_err(Trouble::of)?;
            another_picture(&live, thing).await
        })
        .await
    }
}

impl Chorus {
    /// Take what a source says of a field, else take the thing and the source's record apart.
    async fn with_source(
        self: Arc<Self>,
        place: Place,
        source: String,
        says: Option<(String, String)>,
    ) -> Result<Vec<String>, Trouble> {
        let source = Source::parse(&source).ok_or_else(|| Trouble::of("This app doesn’t know that source."))?;
        self.curating(place, async move |live, thing| {
            let before = Before::of(&live, thing.entity(), thing.id()).await?;
            let (api, kind, id) = (live.session.client.api(), thing.kind(), thing.id());
            match says {
                Some((field, value)) => {
                    api.use_entity_claim(kind, &id, &field, &UseClaimIn { source, value }).await.map(drop)
                }
                None => api.unlink_entity_source(kind, &id, source).await.map(drop),
            }
            .map_err(Trouble::of)?;
            before.changes(&live).await
        })
        .await
    }

    /// Do something with a thing of the library that only who may correct it does. The server is asked who that is: a
    /// page left open may be of somebody who became a guest since.
    async fn curating<T: Send + 'static, F>(
        self: Arc<Self>,
        place: Place,
        work: impl FnOnce(Live, Thing) -> F + Send + 'static,
    ) -> Result<T, Trouble>
    where
        F: Future<Output = Result<T, Trouble>> + Send,
    {
        let live = self.signed_in()?;
        self.on_core(async move {
            if !live.session.client.api().me().await.map_err(Trouble::of)?.curate {
                return Err(Trouble::Refused { why: "Your account may not correct this library.".to_owned() });
            }
            let thing = Thing::of(&live, &place).await?;
            work(live, thing).await
        })
        .await
    }
}

/// This phone kept the picture of before, and would show it for another day.
async fn another_picture(live: &Live, thing: Thing) -> Result<(), Trouble> {
    let of: Vec<Of> = match thing {
        Thing::Song(_) => Vec::new(),
        Thing::Album(id) => {
            let page = live.session.client.api().release_group(id).await.map_err(Trouble::of)?;
            page.editions.iter().map(|e| Of::Edition(e.id)).collect()
        }
        // What stands in for a missing portrait doesn't name the kept file.
        Thing::Artist(artist) => vec![Of::Artist { artist, otherwise: ReleaseUid::from_uuid(uuid::Uuid::nil()) }],
    };
    of.into_iter().try_for_each(|of| live.session.covers.forget(of)).map_err(Trouble::of)
}

async fn correcting(live: &Live, thing: Thing) -> Result<Correcting, Trouble> {
    let api = live.session.client.api();
    let said = api.entity_sources(thing.kind(), &thing.id()).await.map_err(Trouble::of)?;
    let (kind, now) = match thing {
        Thing::Song(id) => ("song", song_now(api, id).await),
        Thing::Album(id) => ("album", album_now(api, id).await),
        Thing::Artist(id) => ("artist", artist_now(api, id).await),
    };
    let Now { title, parts, own_picture } = now.map_err(Trouble::of)?;
    let (disputed, matched) = sources(&said);
    Ok(Correcting { title, kind: kind.to_owned(), parts, own_picture, disputed, matched })
}

/// What a thing is called now, and what can be corrected of it.
struct Now {
    title: String,
    parts: Vec<ToCorrect>,
    own_picture: Option<bool>,
}

async fn song_now(api: &Api, id: RecordingUid) -> Result<Now, Failure> {
    let (song, genres) = (api.recording(id).await?, api.recording_genres(id).await?.genres);
    let versions = RecordingVersion::ALL.iter().filter(|v| **v != RecordingVersion::Unknown);
    let parts = vec![
        part(CorrectPart::Title, "Title", Some(&song.title)).kept(),
        part(CorrectPart::Version, "Version", song.version.map(RecordingVersion::as_str))
            .one_of(versions.map(|v| v.as_str())),
        genres_now(&genres),
    ];
    Ok(Now { title: song.title, parts, own_picture: None })
}

async fn album_now(api: &Api, id: ReleaseGroupUid) -> Result<Now, Failure> {
    let (album, genres) = (api.release_group(id).await?.group, api.release_group_genres(id).await?.genres);
    let by = album.credit.iter().map(|c| c.credited_as.as_str()).collect::<Vec<_>>().join("; ");
    let kinds = PrimaryType::ALL.iter().map(|k| k.as_str());
    let parts = vec![
        part(CorrectPart::Title, "Title", Some(&album.title)).kept(),
        part(CorrectPart::By, "By", Some(&by)).kept().hinted("One; another"),
        part(CorrectPart::Kind, "Kind", album.primary_type.map(PrimaryType::as_str)).one_of(kinds),
        genres_now(&genres),
    ];
    let own_picture = Some(chosen(&api.release_group_info(id).await?));
    Ok(Now { title: album.title, parts, own_picture })
}

async fn artist_now(api: &Api, id: ArtistUid) -> Result<Now, Failure> {
    let artist = api.artist_profile(id).await?;
    let kinds = ArtistKind::ALL.iter().map(|k| k.as_str());
    let parts = vec![
        part(CorrectPart::Name, "Name", Some(&artist.name)).kept(),
        part(CorrectPart::SortedAs, "Sorted as", artist.sort_name.as_deref()).hinted("Beatles, The"),
        part(CorrectPart::WhichOne, "Which one", artist.disambiguation.as_deref()).hinted("US grunge band"),
        part(CorrectPart::Kind, "Kind", artist.kind.map(ArtistKind::as_str)).one_of(kinds),
        genres_now(&artist.genres),
    ];
    let own_picture = Some(chosen(&api.artist_info(id).await?));
    Ok(Now { title: artist.name, parts, own_picture })
}

/// A person chose the picture it has.
fn chosen(info: &InfoDto) -> bool {
    info.picture.as_ref().is_some_and(|p| p.source == Source::User)
}

fn part(part: CorrectPart, label: &str, now: Option<&str>) -> ToCorrect {
    let now = now.unwrap_or_default().to_owned();
    ToCorrect { part, label: label.to_owned(), now, hint: String::new(), may_be_empty: true, of: Vec::new() }
}

impl ToCorrect {
    /// There always is one.
    fn kept(mut self) -> Self {
        self.may_be_empty = false;
        self
    }

    fn hinted(mut self, hint: &str) -> Self {
        hint.clone_into(&mut self.hint);
        self
    }

    fn one_of(mut self, all: impl Iterator<Item = &'static str>) -> Self {
        self.of = all.map(|v| OneOf { value: v.to_owned(), says: spelt(v) }).collect();
        self
    }
}

fn genres_now(genres: &[String]) -> ToCorrect {
    part(CorrectPart::Genres, "Genres", Some(&genres.join("; "))).hinted("The main one first, with ; between")
}

/// A name of the API's in words: "a_cappella" as "A cappella".
fn spelt(name: &str) -> String {
    match name {
        "ep" => "EP".to_owned(),
        "dj_mix" => "DJ mix".to_owned(),
        "re_recording" => "Re-recording".to_owned(),
        other => capital(&other.replace('_', " ")),
    }
}

/// The sources whose name isn't their id in words (web/src/lib/tidy.ts).
const NAMES: [(Source, &str); 15] = [
    (Source::User, "Set here"),
    (Source::FileTag, "The file’s tags"),
    (Source::FilePath, "The file’s name"),
    (Source::Sidecar, "A file beside it"),
    (Source::Audio, "The sound itself"),
    (Source::Cd, "The CD"),
    (Source::MusicBrainz, "MusicBrainz"),
    (Source::ITunes, "iTunes"),
    (Source::AcoustId, "AcoustID"),
    (Source::ListenBrainz, "ListenBrainz"),
    (Source::LastFm, "Last.fm"),
    (Source::YouTubeMusic, "YouTube Music"),
    (Source::YouTube, "YouTube"),
    (Source::SoundCloud, "SoundCloud"),
    (Source::CoverArtArchive, "Cover Art Archive"),
];

fn source_said(s: Source) -> String {
    NAMES.iter().find(|(of, _)| *of == s).map_or_else(|| spelt(s.as_str()), |(_, name)| (*name).to_owned())
}

/// Where the sources disagree, and what it is matched with now.
fn sources(said: &EntitySources) -> (Vec<Disputed>, Vec<Matched>) {
    let disputed = said.fields.iter().filter(|f| f.disagreement).map(|f| {
        let claims = f.claims.iter().filter(|c| c.superseded_at.is_none()).map(|c| Claimed {
            source: source_said(c.source),
            source_id: c.source.as_str().to_owned(),
            value: c.value.clone(),
            says: c.value.parse().ok().filter(|_| f.field == "duration").map_or_else(|| c.value.clone(), clock),
            shown: f.shown_from == Some(c.source),
        });
        Disputed { field: f.field.clone(), label: spelt(&f.field), claims: claims.collect() }
    });
    let matched = said.links.iter().filter(|l| !l.blocked).map(|l| Matched {
        source: source_said(l.record.source),
        source_id: l.record.source.as_str().to_owned(),
        link: page_of(l.record.source, &l.record.kind, &l.record.external_id),
    });
    (disputed.collect(), matched.collect())
}

/// The page of a source's record, for a person to look at.
fn page_of(source: Source, kind: &str, id: &str) -> Option<String> {
    match source {
        Source::MusicBrainz => Some(format!("https://musicbrainz.org/{}/{id}", kind.replace('_', "-"))),
        _ => None,
    }
}

async fn correct(live: &Live, thing: Thing, part: CorrectPart, value: &str) -> Result<Vec<String>, Trouble> {
    let api = live.session.client.api();
    if let (Thing::Album(id), CorrectPart::Title) = (thing, part) {
        return rename_album(live, id, filled(value)?).await;
    }
    let before = Before::of(live, thing.entity(), thing.id()).await?;
    match thing {
        Thing::Song(id) => api.edit_recording(id, &song_edit(part, value)?).await.map(drop),
        Thing::Album(id) => api.edit_release_group(id, &album_edit(part, value)?).await.map(drop),
        Thing::Artist(id) => api.edit_artist(id, &artist_edit(part, value)?).await.map(drop),
    }
    .map_err(Trouble::of)?;
    before.changes(live).await
}

fn song_edit(part: CorrectPart, value: &str) -> Result<RecordingEdit, Trouble> {
    let mut edit = RecordingEdit::default();
    match part {
        CorrectPart::Title => edit.title = Some(filled(value)?),
        CorrectPart::Version => edit.version = Some(one(value, RecordingVersion::parse)?),
        CorrectPart::Genres => edit.genres = Some(several(value)),
        _ => return Err(no_such()),
    }
    Ok(edit)
}

fn album_edit(part: CorrectPart, value: &str) -> Result<ReleaseGroupEdit, Trouble> {
    let mut edit = ReleaseGroupEdit::default();
    match part {
        CorrectPart::By => edit.artists = Some(credits(&filled(value)?)),
        CorrectPart::Kind => edit.primary_type = Some(one(value, PrimaryType::parse)?),
        CorrectPart::Genres => edit.genres = Some(several(value)),
        _ => return Err(no_such()),
    }
    Ok(edit)
}

fn artist_edit(part: CorrectPart, value: &str) -> Result<ArtistEdit, Trouble> {
    let mut edit = ArtistEdit::default();
    match part {
        CorrectPart::Name => edit.name = Some(filled(value)?),
        CorrectPart::SortedAs => edit.sort_name = Some(filled(value).ok()),
        CorrectPart::WhichOne => edit.disambiguation = Some(filled(value).ok()),
        CorrectPart::Kind => edit.kind = Some(one(value, ArtistKind::parse)?),
        CorrectPart::Genres => edit.genres = Some(several(value)),
        _ => return Err(no_such()),
    }
    Ok(edit)
}

/// An album is called what its first edition is called; the others of that name follow, whichever is shown first later.
async fn rename_album(live: &Live, id: ReleaseGroupUid, title: String) -> Result<Vec<String>, Trouble> {
    let api = live.session.client.api();
    let page = api.release_group(id).await.map_err(Trouble::of)?;
    let (first, called) = (page.group.default_edition, page.group.title);
    let mut done = Vec::new();
    for edition in page.editions.into_iter().filter(|e| Some(e.id) == first || e.title == called) {
        let before = Before::of(live, LibraryEntity::Release, edition.id.to_string()).await?;
        let edit = ReleaseEdit { title: Some(title.clone()), ..Default::default() };
        api.edit_release(edition.id, &edit).await.map_err(Trouble::of)?;
        done.extend(before.changes(live).await?);
    }
    Ok(done)
}

/// Where a thing's history was before it is changed.
struct Before {
    kind: LibraryEntity,
    id: String,
    last: Option<EventUid>,
}

impl Before {
    async fn of(live: &Live, kind: LibraryEntity, id: String) -> Result<Self, Trouble> {
        let page = live.session.client.api().entity_history(kind, &id, 1).await.map_err(Trouble::of)?;
        Ok(Self { last: page.items.first().map(|e| e.id), kind, id })
    }

    /// What changed since, the newest first: the order to take it back in.
    async fn changes(self, live: &Live) -> Result<Vec<String>, Trouble> {
        let page = live.session.client.api().entity_history(self.kind, &self.id, CHANGES).await.map_err(Trouble::of)?;
        let new = page.items.into_iter().take_while(|e| Some(e.id) != self.last);
        Ok(new.filter(|e| e.undoable).map(|e| e.id.to_string()).collect())
    }
}

fn no_such() -> Trouble {
    Trouble::of("This can’t be corrected here.")
}

fn filled(value: &str) -> Result<String, Trouble> {
    if value.is_empty() { Err(Trouble::of("It can’t be without a name.")) } else { Ok(value.to_owned()) }
}

/// One of a fixed few; empty: none.
fn one<T>(value: &str, read: impl Fn(&str) -> Option<T>) -> Result<Option<T>, Trouble> {
    if value.is_empty() { Ok(None) } else { read(value).map(Some).ok_or_else(no_such) }
}

/// "One; another"; `None` when there is none.
fn several(value: &str) -> Option<Vec<String>> {
    let all: Vec<_> = parted(value).map(str::to_owned).collect();
    Some(all).filter(|a| !a.is_empty())
}

fn parted(value: &str) -> impl Iterator<Item = &str> {
    value.split(';').map(str::trim).filter(|v| !v.is_empty())
}

/// "A; B; C" as a credit, printed "A, B & C".
fn credits(value: &str) -> Vec<CreditPartIn> {
    let names: Vec<_> = parted(value).collect();
    let join = |left: usize| match left {
        0 => "",
        1 => " & ",
        _ => ", ",
    };
    let one = |(i, name): (usize, &&str)| CreditPartIn {
        name: (*name).to_owned(),
        join: join(names.len() - 1 - i).to_owned(),
    };
    names.iter().enumerate().map(one).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn artists_with_a_semicolon_between_read_as_a_credit() {
        let printed = |v: &str| credits(v).into_iter().flat_map(|p| [p.name, p.join]).collect::<String>();
        assert_eq!(printed("Burial"), "Burial");
        assert_eq!(printed("Burial; Four Tet"), "Burial & Four Tet");
        assert_eq!(printed("A; B;; C "), "A, B & C");
    }

    #[test]
    fn emptied_genres_and_kinds_are_the_sources_to_say() {
        assert_eq!(several(" ; "), None);
        assert_eq!(several("Dub; Jazz"), Some(vec!["Dub".to_owned(), "Jazz".to_owned()]));
        assert_eq!(one("", ArtistKind::parse).unwrap(), None);
        assert_eq!(one("group", ArtistKind::parse).unwrap(), Some(ArtistKind::Group));
        assert!(one("band", ArtistKind::parse).is_err());
        assert!(filled("").is_err(), "a song keeps a name");
    }

    #[test]
    fn only_what_is_disputed_and_what_is_matched_now_is_shown() {
        let claim = |source: &str, value: &str, old: Option<i64>| json!({"value": value, "source": source, "record": null, "confidence": 1.0, "observed_at": 0, "superseded_at": old});
        let link = |source: &str, blocked: bool| json!({"record": {"source": source, "kind": "release_group", "external_id": "x"}, "method": "search", "confidence": 1.0, "blocked": blocked});
        let said: EntitySources = serde_json::from_value(json!({
            "kind": "release_group", "id": "00000000-0000-7000-8000-000000000001",
            "fields": [
                {"field": "date", "policy": "canonical", "shown_from": "file_tag", "disagreement": true,
                 "claims": [claim("file_tag", "2007", None), claim("musicbrainz", "2006", None), claim("musicbrainz", "2005", Some(1))]},
                {"field": "duration", "policy": "measured", "shown_from": null, "disagreement": true, "claims": [claim("deezer", "221000", None)]},
                {"field": "title", "policy": "canonical", "shown_from": "file_tag", "disagreement": false,
                 "claims": [claim("file_tag", "Untrue", None)]},
            ],
            "links": [link("musicbrainz", false), link("discogs", true)],
        }))
        .unwrap();
        let (disputed, matched) = sources(&said);
        assert_eq!(disputed.len(), 2);
        let length = &disputed[1].claims[0];
        assert_eq!(
            (length.value.as_str(), length.says.as_str()),
            ("221000", "3:41"),
            "the server gets it as it said it"
        );
        let claims: Vec<_> = disputed[0].claims.iter().map(|c| (c.value.as_str(), c.shown)).collect();
        assert_eq!((disputed[0].label.as_str(), claims), ("Date", vec![("2007", true), ("2006", false)]));
        assert_eq!(matched.len(), 1, "one refused before isn't a match");
        assert_eq!(matched[0].link.as_deref(), Some("https://musicbrainz.org/release-group/x"));
    }
}
