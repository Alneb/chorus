//! `getArtistInfo(2)` and `getAlbumInfo(2)` [G-247]: the biography or notes, and the MusicBrainz
//! id, and where its picture is [G-333]: an app fetches that address without credentials, so it is one the
//! native API signs. An artist's answer also has the artists of the library near them.

use axum::http::{HeaderMap, header};
use axum::response::Response;
use chorus_auth::{ServerKey, Signer, picture_expiry, signed_path};
use chorus_domain::id::{Uid, UserId};
use chorus_domain::scope::Scope;
use chorus_services::Services;
use chorus_services::info::About;
use chorus_services::model::DeviceRow;
use chorus_services::recommend::RelatedArtist;
use serde_json::{Map, Value, json};

use crate::ids::{self, SubsonicId};
use crate::response::{Format, SubsonicError, ok};
use crate::{Params, internal};

/// Makes the addresses of pictures for the app that asks.
pub(crate) struct Pictures<'a> {
    pub(crate) key: &'a ServerKey,
    pub(crate) device: Option<&'a DeviceRow>,
    pub(crate) headers: &'a HeaderMap,
}

impl Pictures<'_> {
    /// `/{kind}/{id}` signed, under the address the app reached this server by. `None` when the app may
    /// not have pictures, or doesn't say where it asked.
    fn of<T>(&self, kind: &str, id: Uid<T>) -> Option<String> {
        let device = self.device.filter(|d| d.carries(Scope::Stream) && !d.user.standing.is_guest())?;
        let host = self.headers.get(header::HOST)?.to_str().ok()?;
        // Told to nobody but the app that sent it, so a proxy's word needs no proof.
        let https = self.headers.get("x-forwarded-proto").is_some_and(|p| p == "https");
        let exp = picture_expiry(chorus_services::scrobble::now());
        let path = signed_path(self.key, &format!("{kind}/{id}"), &Signer::device(device), exp);
        Some(format!("{}://{host}{path}", if https { "https" } else { "http" }))
    }
}

/// The three sizes Subsonic names, and the longest side each gets.
const SIZES: [(&str, u32); 3] = [("smallImageUrl", 128), ("mediumImageUrl", 256), ("largeImageUrl", 1024)];

/// `getArtistInfo` (`artistInfo`) and `getArtistInfo2` (`artistInfo2`): `id` may also be an album's
/// or song's, which names its main artist.
pub(crate) async fn artist(
    svc: Services<'_>,
    user: UserId,
    p: &Params,
    f: Format,
    element: &'static str,
    pictures: &Pictures<'_>,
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
    let row = svc.library().artist(artist).await.map_err(|e| internal(&e))?;
    let picture = row.filter(|a| a.has_image).and_then(|a| pictures.of("artist-image", a.uid));
    let near = svc.recommend().related_artists(user, artist, NEAR).await.map_err(|e| internal(&e))?;
    let most = usize::try_from(p.number("count", 20, 100)).unwrap_or(20);
    let mut said = body(&about, "biography", picture.as_deref(), f);
    let similar = similar(&near, most);
    if !similar.is_empty() {
        said["similarArtist"] = Value::Array(similar);
    }
    Ok(ok(f, Some(element), Some(said)))
}

/// How many neighbours are looked through for those the library has.
const NEAR: usize = 500;

/// The first `most` of these the library has. One it lacks has no id an app could open, so
/// `includeNotPresent` changes nothing.
fn similar(near: &[RelatedArtist], most: usize) -> Vec<Value> {
    near.iter()
        .filter_map(|r| r.artist.known.as_ref())
        .take(most)
        .map(|k| json!({ "id": ids::artist(k.uid), "name": k.name }))
        .collect()
}

/// `getAlbumInfo` and `getAlbumInfo2`, both answered as `albumInfo`; a song's id names its album.
pub(crate) async fn album(
    svc: Services<'_>,
    p: &Params,
    f: Format,
    pictures: &Pictures<'_>,
) -> Result<Response, SubsonicError> {
    let edition = match SubsonicId::find(svc, p.require("id")?).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Album(a)) => Some(a),
        Some(SubsonicId::Track(t)) => svc.library().track(t).await.map_err(|e| internal(&e))?.map(|t| t.album_id),
        Some(SubsonicId::Artist(_) | SubsonicId::Playlist(_)) | None => None,
    };
    let edition = edition.ok_or_else(|| SubsonicError::not_found("album"))?;
    let about = svc.info().edition(edition).await.map_err(|e| internal(&e))?;
    let row = svc.library().album(edition).await.map_err(|e| internal(&e))?;
    let picture = row.and_then(|a| pictures.of("cover", a.uid));
    Ok(ok(f, Some("albumInfo"), Some(body(&about, "notes", picture.as_deref(), f))))
}

/// Subsonic has no field for a text's page and licence, so the text ends by naming them. Both parts
/// are text elements in XML (our writer makes those of a list's strings) and plain strings in JSON.
fn body(about: &About, text_key: &str, picture: Option<&str>, f: Format) -> Value {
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
    if let Some(url) = picture {
        out.extend(SIZES.map(|(name, size)| (name.to_owned(), element(format!("{url}&size={size}")))));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Mbid;
    use chorus_domain::source::Source;
    use chorus_services::info::AboutText;
    use chorus_services::model::KnownArtist;
    use chorus_services::recommend::NamedArtist;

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
        assert_eq!(body(&about, "notes", None, Format::Json), json!({ "notes": text, "musicBrainzId": "m" }));
        assert_eq!(body(&about, "notes", None, Format::Xml), json!({ "notes": [text], "musicBrainzId": ["m"] }));
    }

    /// G-247: the library's own, by the id an app opens; one it lacks takes no place.
    #[test]
    fn similar_artists_are_the_librarys() {
        let uid = "018f0000-0000-7000-8000-000000000001".parse().unwrap();
        let near = |name: &str, known| RelatedArtist {
            artist: NamedArtist {
                mbid: Mbid::parse("11111111-1111-4111-8111-111111111111").unwrap(),
                name: name.into(),
                known,
            },
            said: vec![],
            through: vec![],
            near: 1.0,
        };
        let ours = || Some(KnownArtist { uid, name: "Kode9".into() });
        let all = [near("Actress", None), near("Kode 9", ours()), near("Kode 9", ours())];
        assert_eq!(similar(&all, 1), [json!({ "id": ids::artist(uid), "name": "Kode9" })]);
        assert_eq!(similar(&all[..1], 20), Vec::<Value>::new());
    }
}
