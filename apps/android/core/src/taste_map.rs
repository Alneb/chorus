//! One's music as a map (docs/design/TASTE-MAP.md), for the phone's page.

use std::sync::Arc;

use chorus_wire::discover::DiscoverArtist;
use chorus_wire::taste_map::{MapArea, TasteMapDto};

use crate::app::Chorus;
use crate::views::{Place, Trouble};

/// The artists one plays, as places. The numbers are in the map's own unit.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TasteMap {
    /// The most played first, then those suggested. Empty: there is none yet.
    pub spots: Vec<MapSpot>,
    /// What each area is called.
    pub areas: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MapSpot {
    pub id: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    /// Its size for all years together.
    pub radius: f32,
    /// Its place in the areas; `None`: suggested, and not played yet.
    pub area: Option<u32>,
    pub years: Vec<MapYear>,
    /// The library's own artist.
    pub place: Option<Place>,
    /// Else where [`Chorus::far_artist`] finds them.
    pub at: String,
    /// "near Björk and Portishead", of one that is suggested.
    pub why: String,
    pub cover: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MapYear {
    pub year: i32,
    pub plays: u32,
}

fn area_name(a: MapArea) -> String {
    let Some(genre) = a.genre else { return a.artists.join(" and ") };
    let mut letters = genre.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// The page's own numbers are drawn, never counted with.
#[expect(clippy::cast_possible_truncation, reason = "a place on a screen")]
const fn drawn(n: f64) -> f32 {
    n as f32
}

fn spot(a: &DiscoverArtist, (x, y, radius): (f64, f64, f64)) -> MapSpot {
    MapSpot {
        id: a.mbid.to_string(),
        name: a.name.clone(),
        x: drawn(x),
        y: drawn(y),
        radius: drawn(radius),
        area: None,
        years: Vec::new(),
        place: a.id.map(|id| Place::Artist { id: id.to_string() }),
        at: format!("musicbrainz:{}", a.mbid),
        why: String::new(),
        cover: a.picture_url.clone(),
    }
}

fn told(map: TasteMapDto) -> TasteMap {
    let played = map.places.iter().map(|p| MapSpot {
        area: Some(p.area),
        years: p.years.iter().map(|y| MapYear { year: y.year, plays: y.plays }).collect(),
        ..spot(&p.artist, (p.x, p.y, p.radius))
    });
    let fresh = map.fresh.iter().map(|f| {
        let name = |id| map.places.iter().find(|p| p.artist.mbid == id).map(|p| p.artist.name.as_str());
        let near: Vec<&str> = f.because.iter().filter_map(|id| name(*id)).collect();
        MapSpot { why: format!("near {}", near.join(" and ")), ..spot(&f.artist, (f.x, f.y, f.radius)) }
    });
    TasteMap { spots: played.chain(fresh).collect(), areas: map.areas.into_iter().map(area_name).collect() }
}

#[uniffi::export]
impl Chorus {
    /// The artists one plays as a map, with the day's suggestions among them.
    pub async fn taste_map(self: Arc<Self>) -> Result<TasteMap, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { live.session.client.api().taste_map().await.map(told).map_err(Trouble::of) }).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn who_is_suggested_says_near_whom() {
        const A: &str = "11111111-1111-4111-8111-111111111111";
        const B: &str = "22222222-2222-4222-8222-222222222222";
        let map = json!({
            "made_at": 5,
            "places": [{"artist": {"mbid": A, "name": "Burial", "id": null, "picture_url": "/api/a/1"}, "x": 1.0, "y": 2.0, "radius": 1.3,
                "area": 0, "years": [{"year": 2020, "plays": 12}]}],
            "areas": [{"genre": "dubstep", "artists": ["Burial"]}, {"genre": null, "artists": ["A", "B"]}],
            "fresh": [{"artist": {"mbid": B, "name": "Kode9", "id": null}, "x": 3.0, "y": 2.0, "radius": 0.4,
                "because": [A]}]
        });
        let map = told(serde_json::from_value(map).unwrap());
        assert_eq!(map.areas, ["Dubstep", "A and B"]);
        assert_eq!((map.spots[0].area, map.spots[0].years[0].plays), (Some(0), 12));
        assert_eq!(map.spots[0].cover.as_deref(), Some("/api/a/1"));
        assert_eq!((map.spots[1].area, map.spots[1].why.as_str()), (None, "near Burial"));
        assert_eq!(map.spots[1].at, format!("musicbrainz:{B}"));
    }
}
