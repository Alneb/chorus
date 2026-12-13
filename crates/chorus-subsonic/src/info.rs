//! `getArtistInfo(2)` and `getAlbumInfo(2)` [G-247]: the biography or notes, and the MusicBrainz
//! id. Image URLs are left out: they'd have to be fetchable without credentials [G-333]; apps ask
//! `getCoverArt` with the artist's `coverArt` instead. Similar artists need a source of them.

use axum::response::Response;
use chorus_services::Services;
use chorus_services::info::About;
use serde_json::{Map, Value, json};

use crate::ids::SubsonicId;
use crate::response::{Format, SubsonicError, ok};
use crate::{Params, internal};

/// `getArtistInfo` (`artistInfo`) and `getArtistInfo2` (`artistInfo2`): `id` may also be an album's
/// or song's, which names its main artist.
pub(crate) async fn artist(
    svc: Services<'_>,
    p: &Params,
    f: Format,
    element: &'static str,
) -> Result<Response, SubsonicError> {
    let found = SubsonicId::find(svc, p.require("id")?).await.map_err(|e| internal(&e))?;
    let artist = match found {
        Some(SubsonicId::Artist(a)) => Some(a),
        Some(SubsonicId::Album(a)) => svc.library().album(a).await.map_err(|e| internal(&e))?.and_then(|a| a.artist_id),
        Some(SubsonicId::Track(t)) => svc.library().track(t).await.map_err(|e| internal(&e))?.and_then(|t| t.artist_id),
        Some(SubsonicId::Playlist(_)) | None => None,
    };
    let artist = artist.ok_or_else(|| SubsonicError::not_found("artist"))?;
    let about = svc.info().artist(artist).await.map_err(|e| internal(&e))?;
    Ok(ok(f, Some(element), Some(body(&about, "biography", f))))
}

/// `getAlbumInfo` and `getAlbumInfo2`, both answered as `albumInfo`; a song's id names its album.
pub(crate) async fn album(svc: Services<'_>, p: &Params, f: Format) -> Result<Response, SubsonicError> {
    let edition = match SubsonicId::find(svc, p.require("id")?).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Album(a)) => Some(a),
        Some(SubsonicId::Track(t)) => svc.library().track(t).await.map_err(|e| internal(&e))?.map(|t| t.album_id),
        Some(SubsonicId::Artist(_) | SubsonicId::Playlist(_)) | None => None,
    };
    let edition = edition.ok_or_else(|| SubsonicError::not_found("album"))?;
    let about = svc.info().edition(edition).await.map_err(|e| internal(&e))?;
    Ok(ok(f, Some("albumInfo"), Some(body(&about, "notes", f))))
}

/// Subsonic has no field for a text's page and licence, so the text ends by naming them. Both parts
/// are text elements in XML (our writer makes those of a list's strings) and plain strings in JSON.
fn body(about: &About, text_key: &str, f: Format) -> Value {
    let element = |text: String| match f {
        Format::Json => Value::String(text),
        Format::Xml => json!([text]),
    };
    let mut out = Map::new();
    if let Some(t) = &about.text {
        let origin: Vec<&str> = t.page.as_deref().into_iter().chain(t.licence).collect();
        let text = if origin.is_empty() { t.text.clone() } else { format!("{}\n\n{}", t.text, origin.join(" · ")) };
        out.insert(text_key.to_owned(), element(text));
    }
    if let Some(mbid) = &about.mbid {
        out.insert("musicBrainzId".to_owned(), element(mbid.clone()));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use chorus_domain::source::Source;
    use chorus_services::info::AboutText;

    use super::*;

    #[test]
    fn a_text_names_its_page_and_is_an_element_in_xml() {
        let about = About {
            mbid: Some("m".into()),
            text: Some(AboutText {
                text: "A band.".into(),
                source: Source::Wikidata,
                page: Some("https://en.wikipedia.org/wiki/X".into()),
                language: None,
                licence: Some("CC BY-SA 4.0"),
            }),
            ..About::default()
        };
        let text = "A band.\n\nhttps://en.wikipedia.org/wiki/X · CC BY-SA 4.0";
        assert_eq!(body(&about, "notes", Format::Json), json!({ "notes": text, "musicBrainzId": "m" }));
        assert_eq!(body(&about, "notes", Format::Xml), json!({ "notes": [text], "musicBrainzId": ["m"] }));
    }
}
