//! A piece asked for by its composer alone: everybody's recording credits them, and none can be told from another.

use std::collections::BTreeSet;

use super::guess::latin;
use super::titles::{contained, credit_parts, sim};
use super::{
    ArtistBasis, MatchProfile, NameEvidence, Offer, OfferKind, StreamScore, VersionAgreement, Wanted, same_artist_with,
    text_key,
};

/// How well an album's name must agree to say which recording is meant.
const SAME_ALBUM: f64 = 0.95;

/// Names this alike are one person's, spelled in two ways ("Ishizuna" and "Ishizu").
const ONE_NAME: f64 = 0.8;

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

/// Each name of a credit once. A word that also stands inside a longer name says nothing by itself ("Orff" beside
/// "Carl Orff"; the "Orchestra" of "Chicago Symphony Chorus and Orchestra", which every orchestra has).
pub(super) fn people(credit: &str) -> Vec<String> {
    // The first part is the whole credit.
    let parts: Vec<String> = credit_parts(credit).into_iter().skip(1).collect();
    let inside = |p: &String| !p.contains(' ') && parts.iter().any(|q| q != p && contained(p, q));
    parts.iter().filter(|p| !inside(p)).cloned().collect()
}

/// Whether both sides name who plays, and name quite other people beside the one they share ("Carl Orff, James Levine"
/// and "Carl Orff, Fritz Mahler"). The length or the album can still say that it is one recording, but not an album
/// that only has the piece's own name. Names in another script are no evidence: they may be the same people.
pub fn played_by_others(w: &Wanted<'_>, o: &Offer<'_>, s: &StreamScore, names: &dyn NameEvidence) -> bool {
    let same_album = s.album.is_some_and(|a| a >= SAME_ALBUM);
    let known = s.length_ok(MatchProfile::Stream) == Some(true) || same_album && album_tells(w.title, w.album);
    !known && other_players(w.artist, o.artists, names)
}

/// Whether the album says more than the piece's own name.
pub(super) fn album_tells(title: &str, album: Option<&str>) -> bool {
    album.is_some_and(|a| !contained(&text_key(a), &text_key(title)))
}

/// Whether two credits share one name and have others beside it that are not the same people.
pub(super) fn other_players(ours: &str, theirs: &[String], names: &dyn NameEvidence) -> bool {
    let ours = people(ours);
    let is_ours = |a: &String| ours.iter().any(|p| same_artist_with(p, std::slice::from_ref(a), names));
    let (shared, others): (Vec<&String>, Vec<&String>) = theirs.iter().partition(|a| is_ours(a));
    let ours: Vec<&String> = ours.iter().filter(|p| latin(p) && !same_artist_with(p, theirs, names)).collect();
    let others: Vec<String> = others.into_iter().map(|a| text_key(a)).filter(|a| latin(a)).collect();
    let is_new = |a: &String| ours.iter().all(|p| sim(p, a) < ONE_NAME);
    shared.len() == 1 && !ours.is_empty() && others.iter().any(is_new)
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

    /// From a real history: Levine's Carmina Burana was taken for Fritz Mahler's, because both albums are called that.
    #[test]
    fn a_piece_by_other_players_is_another_recording() {
        let others = |artist: &str, album: Option<&str>, ms: Option<u64>, artists: &[&str]| {
            let w =
                Wanted { duration_ms: ms, ..wanted(artist, "Carmina Burana: I. Primo vere, 5. Ecce gratum", album) };
            let artists: Vec<String> = artists.iter().map(|a| (*a).to_owned()).collect();
            let title = "Carmina Burana - I. Primo vere 5. Ecce gratum";
            let o = Offer {
                title,
                artists: &artists,
                album: album.map(|_| "Carmina Burana"),
                duration_ms: Some(156_000),
                version: Title::parse(title).version(),
                kind: OfferKind::Song,
            };
            played_by_others(&w, &o, &score(&w, &o), &Aliases::default())
        };
        let levine = "Orff; Carl Orff; June Anderson, Bernd Weikl, Philip Creech, Chicago Symphony Chorus and \
                      Orchestra, Chicago Symphony Orchestra, James Levine";
        let mahler = ["Carl Orff", "Hartford Symphony Orchestra and Choir", "Fritz Mahler"];
        assert!(others(levine, Some("Carmina Burana"), None, &mahler), "the album only names the piece");
        assert!(others(levine, None, None, &mahler));
        assert!(!others(levine, None, Some(156_000), &mahler), "the length says it is this one");
        assert!(!others(levine, None, None, &["Carl Orff", "James Levine", "Chicago Symphony Orchestra"]));
        assert!(!others("Carl Orff", None, None, &mahler), "no player was named");
        assert!(!others(levine, None, None, &["Carl Orff"]), "the row names none");
        assert!(!others("Carl Orff, 小澤征爾", None, None, &["Carl Orff", "Seiji Ozawa"]), "maybe the same man");
    }
}
