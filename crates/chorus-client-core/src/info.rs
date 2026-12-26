//! Artist and album information for clients [G-247] (docs/design/ARTIST-INFO.md): the texts and
//! links the server's sources gave, and the lines a text client shows. Online only: long texts
//! that are read now and then.

use chorus_domain::id::{ArtistUid, ReleaseGroupUid};
use chorus_wire::info::{InfoDto, InfoTextDto, PictureDto, SeriesDto};
use reqwest::Method;

use crate::api::{Api, Failure};

impl Api {
    /// An artist's biography, links and portrait.
    pub async fn artist_info(&self, artist: ArtistUid) -> Result<InfoDto, Failure> {
        self.get(&format!("api/library/artists/{artist}/info")).await
    }

    /// The story of a song; empty for most.
    pub async fn recording_info(&self, song: chorus_domain::id::RecordingUid) -> Result<InfoDto, Failure> {
        self.get(&format!("api/library/recordings/{song}/info")).await
    }

    /// An album's description and links.
    pub async fn release_group_info(&self, album: ReleaseGroupUid) -> Result<InfoDto, Failure> {
        self.get(&format!("api/library/release-groups/{album}/info")).await
    }

    /// Show this picture before any other (curate). `of`: `artists/{id}` or `release-groups/{id}`.
    pub async fn choose_picture(&self, of: &str, picture: Vec<u8>) -> Result<(), Failure> {
        self.send_picture(&format!("api/library/{of}/picture"), picture).await
    }

    /// Take the chosen one back (curate).
    pub async fn unchoose_picture(&self, of: &str) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, &format!("api/library/{of}/picture"), None).await
    }

    /// A series by its MusicBrainz id, with the library's albums of it.
    pub async fn series(&self, id: &str) -> Result<SeriesDto, Failure> {
        self.get(&format!("api/series/{id}")).await
    }
}

/// The information as lines of at most `width` columns: the text and where it comes from, the
/// links, the picture's author. Links are never cut, so a terminal can open them.
pub fn info_lines(i: &InfoDto, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(t) = &i.text {
        out.extend(t.text.lines().flat_map(|paragraph| wrapped(paragraph, width)));
        out.push(origin(t));
    }
    let mut section = |lines: Vec<String>| {
        if !lines.is_empty() {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.extend(lines);
        }
    };
    section(i.links.iter().map(|l| format!("{}: {}", l.kind, l.url)).collect());
    section(i.picture.iter().map(picture_line).collect());
    section(i.mbid.iter().map(|id| format!("MusicBrainz id: {id}")).collect());
    if out.is_empty() {
        out.push("Nothing known yet: texts and portraits come from Wikidata and fanart.tv,".to_owned());
        out.push("when the server has them on and MusicBrainz has matched this.".to_owned());
    }
    out
}

/// "— wikidata (es) · CC BY-SA 4.0 · https://es.wikipedia.org/…".
fn origin(t: &InfoTextDto) -> String {
    let language = t.language.as_ref().map(|l| format!(" ({l})")).unwrap_or_default();
    let parts = [Some(format!("{}{language}", t.source.as_str())), t.licence.clone(), t.page.clone()];
    format!("— {}", parts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
}

fn picture_line(p: &PictureDto) -> String {
    let parts = [Some(p.source.as_str().to_owned()), p.credit.clone(), p.licence.clone(), p.page.clone()];
    format!("picture: {}", parts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
}

/// `text` broken at spaces into lines of at most `width` characters (a longer word stays whole).
fn wrapped(text: &str, width: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut used = 0;
    for word in text.split_whitespace() {
        let len = word.chars().count();
        if used > 0 && used + 1 + len > width {
            out.push(String::new());
            used = 0;
        }
        if let Some(line) = out.last_mut() {
            if used > 0 {
                line.push(' ');
                used += 1;
            }
            line.push_str(word);
            used += len;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use chorus_domain::source::Source;
    use chorus_wire::info::WebLinkDto;

    use super::*;

    #[test]
    fn information_becomes_lines_with_its_sources() {
        let url = "https://es.wikipedia.org/wiki/Triana_(grupo)";
        let i = InfoDto {
            mbid: None,
            text: Some(InfoTextDto {
                text: "Triana fue un grupo\nespañol".into(),
                source: Source::Wikidata,
                page: Some(url.into()),
                language: Some("es".into()),
                licence: Some("CC BY-SA 4.0".into()),
            }),
            links: vec![WebLinkDto { kind: "wikipedia".into(), url: url.into() }],
            discogs: None,
            picture: None,
            labels: vec![],
            series: vec![],
            members: vec![],
            member_of: vec![],
        };
        assert_eq!(
            info_lines(&i, 12),
            [
                "Triana fue".to_owned(),
                "un grupo".into(),
                "español".into(),
                format!("— wikidata (es) · CC BY-SA 4.0 · {url}"),
                String::new(),
                format!("wikipedia: {url}"),
            ]
        );
        let none = InfoDto {
            mbid: None,
            text: None,
            links: vec![],
            discogs: None,
            picture: None,
            labels: vec![],
            series: vec![],
            members: vec![],
            member_of: vec![],
        };
        assert!(info_lines(&none, 80)[0].starts_with("Nothing known yet"));
    }
}
