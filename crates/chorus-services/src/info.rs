//! Information about an artist or an album [G-247]: a text, links to pages about it, and an
//! artist's portrait (docs/design/ARTIST-INFO.md). Reads what the metadata sources already said
//! (claims); nothing is asked here. Of an artist or album the library doesn't have, the sources' records say
//! the same ([`About::of_records`], `whole/about.rs`).

use chorus_domain::entity::{Artist, Release, ReleaseGroup};
use chorus_domain::id::Id;
use chorus_metadata::consensus::consensus;
use chorus_metadata::lookup::{Record, Related};
use chorus_metadata::model::{
    ArtistField, Claim, EntityKind, FieldId, RecordKind, RecordRef, ReleaseGroupField, Source,
};
use chorus_metadata::series::SeriesPlace;
use chorus_metadata::weblink::WebLink;
use chorus_store::{KeptPicture, PictureOf};

use crate::error::Result;
use crate::whole::ArtistAt;

crate::services::area!(
    /// Artist and album information.
    Info,
    info
);

/// A text about something, and where it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AboutText {
    pub text: String,
    pub source: Source,
    /// The page it was read on.
    pub page: Option<String>,
    /// The page's language ("en"), when its address says.
    pub language: Option<String>,
    /// The licence the source publishes it under.
    pub licence: Option<&'static str>,
}

/// What is known about an artist or album.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub mbid: Option<String>,
    pub text: Option<AboutText>,
    /// The home page first, then Wikipedia, then the rest by kind.
    pub links: Vec<WebLink>,
    /// An artist's portrait; of an album only one that a person chose (its cover is that then).
    pub picture: Option<KeptPicture>,
    /// The labels an album of the library came out on.
    pub labels: Vec<String>,
    /// The series an album of the library belongs to, with its number in each.
    pub series: Vec<SeriesPlace>,
    /// The members of a band, and the bands of an artist.
    pub members: Vec<(String, ArtistAt)>,
    pub member_of: Vec<(String, ArtistAt)>,
}

/// The claim fields that make up [`About`] for one kind of entity.
#[derive(Debug, Clone, Copy)]
struct Fields {
    mbid: FieldId,
    text: FieldId,
    link: FieldId,
}

const OF_ARTISTS: Fields = Fields {
    mbid: FieldId::Artist(ArtistField::Mbid),
    text: FieldId::Artist(ArtistField::Biography),
    link: FieldId::Artist(ArtistField::Link),
};
const OF_ALBUMS: Fields = Fields {
    mbid: FieldId::ReleaseGroup(ReleaseGroupField::Mbid),
    text: FieldId::ReleaseGroup(ReleaseGroupField::Description),
    link: FieldId::ReleaseGroup(ReleaseGroupField::Link),
};

impl About {
    /// What `record`, a MusicBrainz artist or album, and the item it names say.
    pub(crate) fn of_records(record: &Record, item: Option<&Record>) -> Self {
        let fields = if record.reference.kind == RecordKind::Artist { OF_ARTISTS } else { OF_ALBUMS };
        let links_of = |r: &Record| r.values(fields.link).filter_map(WebLink::parse).collect::<Vec<_>>();
        let text = item.and_then(|item| {
            let page = links_of(item).into_iter().find(|l| l.kind == WebLink::WIKIPEDIA);
            Some(AboutText::new(item.values(fields.text).next()?, item.reference.source, page))
        });
        let links = std::iter::once(record).chain(item).flat_map(links_of);
        Self {
            mbid: Some(record.reference.external_id().to_owned()),
            text,
            links: in_order(links),
            picture: None,
            labels: Vec::new(),
            // A series' page lists what is here.
            series: Vec::new(),
            members: related(record, Related::Member),
            member_of: related(record, Related::MemberOf),
        }
    }
}

impl About {
    /// What a song's item says: its text, and the page it was read on.
    pub(crate) fn of_song(item: &Record) -> Self {
        let links: Vec<WebLink> = item.values(OF_ALBUMS.link).filter_map(WebLink::parse).collect();
        let page = links.iter().find(|l| l.kind == WebLink::WIKIPEDIA).cloned();
        let text = item.values(OF_ALBUMS.text).next().map(|t| AboutText::new(t, item.reference.source, page));
        Self { text, links, ..Self::default() }
    }
}

impl Info<'_> {
    pub async fn artist(&self, artist: Id<Artist>) -> Result<About> {
        let claims = self.store.claims(EntityKind::Artist, artist.raw()).await?;
        let picture = self.store.pictures(PictureOf::Artist(artist)).await?.into_iter().next();
        let (members, member_of) = self.band_of(artist).await?;
        Ok(About { picture, members, member_of, ..about(OF_ARTISTS, &claims) })
    }

    /// The members of a band of the library, and the bands of an artist, as MusicBrainz names them.
    async fn band_of(&self, artist: Id<Artist>) -> Result<(Vec<(String, ArtistAt)>, Vec<(String, ArtistAt)>)> {
        let (mut members, mut bands) = (Vec::new(), Vec::new());
        let Some(mbid) = self.store.artist_mbid(artist).await? else { return Ok((members, bands)) };
        let mut edges = self.store.artist_edges(&[mbid]).await?;
        edges.retain(|e| matches!(e.relation, Related::Member | Related::MemberOf));
        let ours = self.store.known_artists(&edges.iter().map(|e| e.to).collect::<Vec<_>>()).await?;
        for e in edges {
            let to = if e.relation == Related::Member { &mut members } else { &mut bands };
            let at = match ours.get(&e.to) {
                Some(known) => ArtistAt::Ours(known.uid),
                None => match RecordRef::new(Source::MusicBrainz, RecordKind::Artist, e.to.to_string()) {
                    Ok(record) => ArtistAt::Record(record),
                    Err(_) => continue,
                },
            };
            if to.iter().all(|(_, known)| *known != at) {
                to.push((e.name, at));
            }
        }
        Ok((members, bands))
    }

    pub async fn album(&self, album: Id<ReleaseGroup>) -> Result<About> {
        let claims = self.store.claims(EntityKind::ReleaseGroup, album.raw()).await?;
        let kept = self.store.pictures(PictureOf::ReleaseGroup(album)).await?;
        let picture = kept.into_iter().next().filter(|p| p.source == Source::User);
        let labels = self.store.album_labels(album).await?;
        let series = self.store.album_series(album).await?;
        Ok(About { picture, labels, series, ..about(OF_ALBUMS, &claims) })
    }

    /// [`Self::album`] of the album an edition belongs to (Subsonic's albums are editions).
    pub async fn edition(&self, edition: Id<Release>) -> Result<About> {
        match self.store.album_of(edition).await? {
            Some(album) => self.album(album).await,
            None => Ok(About::default()),
        }
    }
}

fn about(fields: Fields, claims: &[Claim]) -> About {
    let shown = consensus(fields.link, claims).shown;
    let links = in_order(shown.iter().filter_map(|c| WebLink::parse(&c.value)));
    let text = consensus(fields.text, claims).shown.first().map(|c| text_of(c, fields.link, claims));
    About {
        mbid: consensus(fields.mbid, claims).shown.first().map(|c| c.value.clone()),
        text,
        links,
        ..About::default()
    }
}

/// Each artist once, however often they came and went.
fn related(record: &Record, relation: Related) -> Vec<(String, ArtistAt)> {
    let mut found: Vec<(String, ArtistAt)> = Vec::new();
    for r in record.related(relation) {
        let at = ArtistAt::Record(r.reference.clone());
        if found.iter().all(|(_, known)| *known != at) {
            found.push((r.name.clone(), at));
        }
    }
    found
}

/// The page of each site once, called by the site; what says nothing to a person is left out. The home page first,
/// then Wikipedia, then the rest by name.
fn in_order(all: impl IntoIterator<Item = WebLink>) -> Vec<WebLink> {
    let mut links: Vec<WebLink> = Vec::new();
    for link in all.into_iter().map(WebLink::named_by_site).filter(|l| !l.is_vague()) {
        if links.iter().all(|l| l.kind != link.kind) {
            links.push(link);
        }
    }
    let rank = |l: &WebLink| match l.kind.as_str() {
        "official homepage" => 0,
        WebLink::WIKIPEDIA => 1,
        _ => 2,
    };
    links.sort_by(|a, b| (rank(a), &a.kind, &a.url).cmp(&(rank(b), &b.kind, &b.url)));
    links
}

/// A text with the page its source read it on.
fn text_of(text: &Claim, link: FieldId, claims: &[Claim]) -> AboutText {
    let page = claims
        .iter()
        .filter(|c| c.is_current() && c.field == link && c.source == text.source)
        .filter_map(|c| WebLink::parse(&c.value))
        .find(|l| l.kind == WebLink::WIKIPEDIA);
    AboutText::new(&text.value, text.source, page)
}

impl AboutText {
    fn new(text: &str, source: Source, page: Option<WebLink>) -> Self {
        Self {
            text: text.to_owned(),
            source,
            language: page.as_ref().and_then(WebLink::language).map(str::to_owned),
            // Wikidata's texts are Wikipedia's.
            licence: (source == Source::Wikidata).then_some("CC BY-SA 4.0"),
            page: page.map(|l| l.url),
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;
    use chorus_domain::why::Confidence;

    use super::*;

    fn claim(field: ArtistField, source: Source, value: &str) -> Claim {
        Claim {
            entity: EntityKind::Artist,
            entity_id: 1,
            field: FieldId::Artist(field),
            value: value.into(),
            source,
            record: None,
            confidence: Confidence::new(1.0).unwrap(),
            observed_at: UnixMs(1),
            superseded_at: None,
        }
    }

    #[test]
    fn a_text_names_its_page_and_the_home_page_comes_first() {
        let fields = Fields {
            mbid: FieldId::Artist(ArtistField::Mbid),
            text: FieldId::Artist(ArtistField::Biography),
            link: FieldId::Artist(ArtistField::Link),
        };
        let a = about(
            fields,
            &[
                claim(ArtistField::Link, Source::MusicBrainz, "discogs https://www.discogs.com/artist/1"),
                claim(ArtistField::Link, Source::MusicBrainz, "official homepage https://example.org/"),
                claim(ArtistField::Link, Source::Wikidata, "wikipedia https://es.wikipedia.org/wiki/Triana"),
                claim(ArtistField::Biography, Source::Wikidata, "Triana fue un grupo."),
            ],
        );
        let kinds: Vec<&str> = a.links.iter().map(|l| l.kind.as_str()).collect();
        assert_eq!(kinds, ["official homepage", "wikipedia", "discogs"]);
        let text = a.text.unwrap();
        assert_eq!(text.page.as_deref(), Some("https://es.wikipedia.org/wiki/Triana"));
        assert_eq!((text.language.as_deref(), text.licence), (Some("es"), Some("CC BY-SA 4.0")));
        assert_eq!(a.mbid, None);
    }
}
