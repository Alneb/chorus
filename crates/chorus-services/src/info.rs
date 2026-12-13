//! Information about an artist or an album [G-247]: a text, links to pages about it, and an
//! artist's portrait (docs/design/ARTIST-INFO.md). Reads what the metadata sources already said
//! (claims); nothing is asked here.

use chorus_domain::entity::{Artist, Release, ReleaseGroup};
use chorus_domain::id::Id;
use chorus_metadata::consensus::consensus;
use chorus_metadata::model::{ArtistField, Claim, EntityKind, FieldId, ReleaseGroupField, Source};
use chorus_metadata::weblink::WebLink;
use chorus_store::{KeptPicture, PictureOf};

use crate::error::Result;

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
    /// An artist's portrait (an album has its cover).
    pub picture: Option<KeptPicture>,
}

/// The claim fields that make up [`About`] for one kind of entity.
#[derive(Debug, Clone, Copy)]
struct Fields {
    mbid: FieldId,
    text: FieldId,
    link: FieldId,
}

impl Info<'_> {
    pub async fn artist(&self, artist: Id<Artist>) -> Result<About> {
        let fields = Fields {
            mbid: FieldId::Artist(ArtistField::Mbid),
            text: FieldId::Artist(ArtistField::Biography),
            link: FieldId::Artist(ArtistField::Link),
        };
        let claims = self.store.claims(EntityKind::Artist, artist.raw()).await?;
        let picture = self.store.pictures(PictureOf::Artist(artist)).await?.into_iter().next();
        Ok(About { picture, ..about(fields, &claims) })
    }

    pub async fn album(&self, album: Id<ReleaseGroup>) -> Result<About> {
        let fields = Fields {
            mbid: FieldId::ReleaseGroup(ReleaseGroupField::Mbid),
            text: FieldId::ReleaseGroup(ReleaseGroupField::Description),
            link: FieldId::ReleaseGroup(ReleaseGroupField::Link),
        };
        Ok(about(fields, &self.store.claims(EntityKind::ReleaseGroup, album.raw()).await?))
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
    let mut links: Vec<WebLink> = Vec::new();
    for link in consensus(fields.link, claims).shown.iter().filter_map(|c| WebLink::parse(&c.value)) {
        if links.iter().all(|l| l.url != link.url) {
            links.push(link);
        }
    }
    let rank = |l: &WebLink| match l.kind.as_str() {
        "official homepage" => 0,
        WebLink::WIKIPEDIA => 1,
        _ => 2,
    };
    links.sort_by(|a, b| (rank(a), &a.kind, &a.url).cmp(&(rank(b), &b.kind, &b.url)));
    let text = consensus(fields.text, claims).shown.first().map(|c| text_of(c, fields.link, claims));
    About { mbid: consensus(fields.mbid, claims).shown.first().map(|c| c.value.clone()), text, links, picture: None }
}

/// A text with the page its source read it on.
fn text_of(text: &Claim, link: FieldId, claims: &[Claim]) -> AboutText {
    let page = claims
        .iter()
        .filter(|c| c.is_current() && c.field == link && c.source == text.source)
        .filter_map(|c| WebLink::parse(&c.value))
        .find(|l| l.kind == WebLink::WIKIPEDIA);
    AboutText {
        text: text.value.clone(),
        source: text.source,
        language: page.as_ref().and_then(WebLink::language).map(str::to_owned),
        // Wikidata's texts are Wikipedia's.
        licence: (text.source == Source::Wikidata).then_some("CC BY-SA 4.0"),
        page: page.map(|l| l.url),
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
