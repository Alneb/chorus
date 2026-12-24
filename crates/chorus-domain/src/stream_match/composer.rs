//! A piece asked for by its composer alone: everybody's recording credits them, and none can be told from another.

use std::collections::BTreeSet;

use super::titles::credit_parts;
use super::{ArtistBasis, NameEvidence, Offer, OfferKind, StreamScore, VersionAgreement, Wanted, same_artist_with};

/// How well an album's name must agree to say which recording is meant.
const SAME_ALBUM: f64 = 0.95;

/// Who plays with the wanted artist on a row, or for them.
fn others(w: &Wanted<'_>, o: &Offer<'_>, names: &dyn NameEvidence) -> BTreeSet<String> {
    let parts = o.artists.iter().flat_map(|a| credit_parts(a));
    parts.filter(|p| !same_artist_with(w.artist, std::slice::from_ref(p), names)).collect()
}

/// Whether the song is there with the wanted artist beside one player, and again beside quite another ("Für Elise":
/// Beethoven with an orchestra, Beethoven with a pianist). A remix has other names beside it too, but isn't the song.
pub fn played_by_many(w: &Wanted<'_>, rows: &[(&Offer<'_>, &StreamScore)], names: &dyn NameEvidence) -> bool {
    let players: Vec<BTreeSet<String>> = rows
        .iter()
        .filter(|(o, s)| {
            s.exact
                && s.basis == ArtistBasis::Credited
                && s.version != VersionAgreement::Conflicting
                && o.kind == OfferKind::Song
        })
        .map(|(o, _)| others(w, o, names))
        .filter(|p| !p.is_empty())
        .collect();
    players.iter().enumerate().any(|(i, a)| players.iter().skip(i + 1).any(|b| a.is_disjoint(b)))
}

/// Whether a row of such a piece is the one meant all the same: its album was named, or its player was.
pub fn player_is_known(w: &Wanted<'_>, o: &Offer<'_>, s: &StreamScore, names: &dyn NameEvidence) -> bool {
    s.album.is_some_and(|a| a >= SAME_ALBUM) || credit_parts(w.artist).len() > 1 && others(w, o, names).is_empty()
}

#[cfg(test)]
mod tests {
    use super::super::{Aliases, SongOrigin, score};
    use super::*;
    use crate::title::Title;

    const WHO: &str = "Ludwig van Beethoven";

    fn wanted<'a>(artist: &'a str, title: &'a str, album: Option<&'a str>) -> Wanted<'a> {
        Wanted { title, artist, album, duration_ms: Some(175_000), origin: SongOrigin::Release }
    }

    fn many(w: &Wanted<'_>, rows: &[(&str, &[&str])]) -> bool {
        let artists: Vec<Vec<String>> = rows.iter().map(|(_, a)| a.iter().map(|a| (*a).to_owned()).collect()).collect();
        let offers: Vec<Offer<'_>> = rows
            .iter()
            .zip(&artists)
            .map(|((title, _), artists)| Offer {
                title,
                artists,
                album: None,
                duration_ms: Some(175_000),
                version: Title::parse(title).version(),
                kind: OfferKind::Song,
            })
            .collect();
        let scores: Vec<StreamScore> = offers.iter().map(|o| score(w, o)).collect();
        played_by_many(w, &offers.iter().zip(&scores).collect::<Vec<_>>(), &Aliases::default())
    }

    #[test]
    fn a_composer_stands_beside_other_players_and_a_singer_does_not() {
        let elise = wanted(WHO, "Für Elise", None);
        let orchestra: (&str, &[&str]) = ("Für Elise", &["An Orchestra", WHO]);
        let pianist: (&str, &[&str]) = ("Fur Elise", &[WHO, "A Pianist"]);
        assert!(many(&elise, &[orchestra, pianist]));
        assert!(!many(&elise, &[orchestra, orchestra, ("Für Elise", &[WHO])]), "one recording, twice");
        let song = wanted("The Singer", "The Song", None);
        let guest: (&str, &[&str]) = ("The Song (feat. A Guest)", &["The Singer", "A Guest"]);
        assert!(!many(&song, &[guest, ("The Song (Somebody Remix)", &["The Singer", "Somebody"])]), "a remix");
        assert!(!many(&song, &[guest, ("The Song", &["The Singer"]), ("The Song", &["Another Band"])]), "a cover");
    }

    #[test]
    fn the_album_or_the_player_says_which_recording_is_meant() {
        let known = |w: &Wanted<'_>, artists: &[&str]| {
            let artists: Vec<String> = artists.iter().map(|a| (*a).to_owned()).collect();
            let o = Offer {
                title: "Für Elise",
                artists: &artists,
                album: Some("Piano Pieces"),
                duration_ms: Some(175_000),
                version: Title::parse("Für Elise").version(),
                kind: OfferKind::Song,
            };
            player_is_known(w, &o, &score(w, &o), &Aliases::default())
        };
        assert!(!known(&wanted(WHO, "Für Elise", None), &[WHO, "A Pianist"]));
        assert!(!known(&wanted(WHO, "Für Elise", None), &[WHO]));
        assert!(!known(&wanted(WHO, "Für Elise", Some("Lullabies")), &[WHO, "A Pianist"]));
        assert!(known(&wanted(WHO, "Für Elise", Some("Piano Pieces")), &[WHO, "A Pianist"]));
        let both = "Ludwig van Beethoven, A Pianist";
        assert!(known(&wanted(both, "Für Elise", None), &[WHO, "A Pianist"]));
        assert!(!known(&wanted(both, "Für Elise", None), &[WHO, "Another One"]));
    }
}
