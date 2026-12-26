//! Which rows may stand for a song nobody is sure of. A search always answers with something: for a song no
//! service has, with others of the same words or the same people. Such a row is no guess.

use super::titles::contained;
use super::{ArtistBasis, MatchProfile, Offer, StreamScore, Wanted, text_key};

/// Titles or albums this alike may be one name spelled in two ways.
const ALIKE: f64 = 0.7;

/// Whether `o` may be the song `w`, given its score `s`: the title says so, and one more thing (who plays it,
/// the album or the length). A title that says it in other words ("I. Primo vere: Omnia Sol temperat" and
/// "IV. Omnia Sol temperat") or in another script passes when everything else says so: who plays it and the
/// length, and in one script the album too.
pub fn could_be(w: &Wanted<'_>, o: &Offer<'_>, s: &StreamScore) -> bool {
    let artist = s.basis != ArtistBasis::Unmatched;
    let album = s.album.is_some_and(|a| a >= ALIKE);
    let (ours, theirs) = (text_key(w.title), text_key(o.title));
    if s.title >= ALIKE || contained(&ours, &theirs) {
        return artist || album || s.length_ok(MatchProfile::Stream) == Some(true);
    }
    artist && s.length_ok(MatchProfile::Own) == Some(true) && (album || latin(&ours) != latin(&theirs))
}

/// Whether `o` is the song `w` though the names of who plays it can't be compared, being in two scripts
/// ("照井順政" and "Yoshimasa Terui"): the title and the album are the same, and so is the length where both are known.
pub fn same_but_for_script(w: &Wanted<'_>, o: &Offer<'_>, s: &StreamScore) -> bool {
    let same = |ours: &str, theirs: &str| {
        let key = text_key(ours);
        !key.is_empty() && key == text_key(theirs)
    };
    let artists = || o.artists.iter().map(|name| latin(&text_key(name)));
    same(w.title, o.title)
        && w.album.zip(o.album).is_some_and(|(ours, theirs)| same(ours, theirs))
        && s.length_ok(MatchProfile::Own) != Some(false)
        && artists().next().is_some()
        && artists().all(|theirs| theirs != latin(&text_key(w.artist)))
}

/// Written in Latin letters only, whatever else is in it.
pub(super) fn latin(key: &str) -> bool {
    !key.chars().any(|c| c.is_alphabetic() && u32::from(c) > 0x24f)
}
