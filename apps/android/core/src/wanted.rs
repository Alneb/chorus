//! The music to get [G-035]: albums the person wants, where to buy them, and the artists whose new albums come to the
//! list by themselves (docs/design/DISCOVERY.md, "Wanted").

use std::sync::Arc;

use chorus_wire::wanted::{WantedAlbumDto, WantedArtistDto};

use crate::app::Chorus;
use crate::beyond::{To, far_or_here, here};
use crate::shelf::Shelf;
use crate::views::{Place, Trouble};

/// Albums to get, and who is followed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WantedList {
    pub albums: Vec<WantedAlbum>,
    pub artists: Vec<WantedArtist>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WantedAlbum {
    pub id: i64,
    pub to: To,
    pub title: String,
    /// Whose it is, and its year.
    pub by: String,
    /// What is left to get; empty when none of it is here.
    pub says: String,
    pub cover: Option<String>,
    /// It is here now as it was wanted.
    pub got: bool,
    pub shops: Vec<Shop>,
}

/// Where an album may be bought.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Shop {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WantedArtist {
    pub id: i64,
    pub name: String,
    pub to: To,
}

#[uniffi::export]
impl Chorus {
    /// `today`: `2026-12-24`, for what isn't out yet.
    pub async fn wanted(self: Arc<Self>, today: String) -> Result<WantedList, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let all = live.session.client.api().wanted().await.map_err(Trouble::of)?;
            let shelf = live.shelf();
            Ok(WantedList {
                albums: all.albums.into_iter().map(|a| album(&shelf, a, &today)).collect(),
                artists: all.artists.into_iter().map(|a| artist(&shelf, a)).collect(),
            })
        })
        .await
    }

    /// Want an album, or an artist's new ones. `name`: the artist's. What to tell the person.
    pub async fn want(self: Arc<Self>, what: To, name: String) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let at = match &what {
                To::Album { at } | To::Artist { at } => at.clone(),
                To::Here { place: Place::Artist { id } } => format!("chorus:{id}"),
                To::Here { place: Place::Album { id } } => {
                    let id = id.parse().map_err(Trouble::of)?;
                    let edition = live.shelf().library.album(id).and_then(|a| a.edition);
                    let gone = || Trouble::of("This album is no longer in the library.");
                    format!("chorus:{}", edition.ok_or_else(gone)?)
                }
                To::Here { .. } => return Err(Trouble::of("Only an album or an artist can be wanted.")),
            };
            if matches!(what, To::Artist { .. } | To::Here { place: Place::Artist { .. } }) {
                let one = api.follow_artist(&at, &name).await.map_err(Trouble::of)?;
                return Ok(format!("New albums by {} will be on your Wanted list.", one.name));
            }
            let one = api.want_album(&at).await.map_err(Trouble::of)?;
            Ok(format!("{}: {}", if one.better { "Wanted in better quality" } else { "Wanted" }, one.title))
        })
        .await
    }

    /// Take albums off the list.
    pub async fn forget_wanted(self: Arc<Self>, ids: Vec<i64>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            for id in ids {
                live.session.client.api().forget_wanted(id).await.map_err(Trouble::of)?;
            }
            Ok(())
        })
        .await
    }

    pub async fn unfollow_artist(self: Arc<Self>, id: i64) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { live.session.client.api().unfollow_artist(id).await.map_err(Trouble::of) }).await
    }
}

fn album(shelf: &Shelf, a: WantedAlbumDto, today: &str) -> WantedAlbum {
    let year = a.date.as_deref().and_then(|d| d.get(..4));
    let by: Vec<&str> = [Some(a.artist.as_str()), year].into_iter().flatten().filter(|s| !s.is_empty()).collect();
    WantedAlbum {
        id: a.id,
        says: says(&a, today),
        by: by.join(" · "),
        to: match a.ours.and_then(|edition| here(shelf, edition)) {
            Some(place) => To::Here { place },
            None => To::Album { at: a.at },
        },
        cover: a.ours.map(|edition| edition.to_string()).or(a.cover_url),
        title: a.title,
        got: a.got,
        shops: a.shops.into_iter().map(|s| Shop { name: s.name, address: s.url }).collect(),
    }
}

/// The web's `wantedSaid.ts` says the same.
fn says(a: &WantedAlbumDto, today: &str) -> String {
    match (&a.date, a.songs) {
        _ if a.got => String::new(),
        _ if a.better => "In better quality".to_owned(),
        (_, Some(all)) if a.have > 0 => format!("{} of {all} songs here", a.have),
        (_, None) if a.have > 0 => format!("{} here", a.have),
        (Some(day), _) if day.len() == today.len() && day.as_str() > today => format!("Out on {day}"),
        _ => String::new(),
    }
}

fn artist(shelf: &Shelf, a: WantedArtistDto) -> WantedArtist {
    WantedArtist { id: a.id, name: a.name, to: far_or_here(shelf, a.at) }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_wanted_album_says_what_is_left_to_get() {
        let said = |change: serde_json::Value| {
            let mut a = json!({
                "id": 1, "at": "musicbrainz:1", "title": "Untrue", "artist": "Burial", "date": "2007-11-05",
                "cover_url": null, "ours": null, "better": false, "followed": false, "have": 0, "songs": null,
                "got": false, "shops": [{"name": "Bandcamp", "url": "https://bandcamp.com"}], "added_at": 1,
            });
            for (k, v) in change.as_object().unwrap() {
                a[k] = v.clone();
            }
            album(&Shelf::default(), serde_json::from_value(a).unwrap(), "2026-12-24")
        };
        let new = said(json!({}));
        assert_eq!((new.by.as_str(), new.says.as_str()), ("Burial · 2007", ""));
        assert_eq!(new.to, To::Album { at: "musicbrainz:1".into() });
        assert_eq!(new.shops[0].address, "https://bandcamp.com");
        assert_eq!(said(json!({"date": "2027-01-08"})).says, "Out on 2027-01-08");
        assert_eq!(said(json!({"have": 9, "songs": 12})).says, "9 of 12 songs here");
        assert_eq!(said(json!({"have": 12, "songs": 12, "better": true})).says, "In better quality");
        assert_eq!(said(json!({"have": 12, "songs": 12, "got": true})).says, "", "it stands under Here now");
    }
}
