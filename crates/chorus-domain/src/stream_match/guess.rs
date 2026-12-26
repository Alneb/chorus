//! Which rows may stand for a song nobody is sure of. A search always answers with something: for a song no
//! service has, with others of the same words or the same people. Such a row is no guess.

use std::collections::HashSet;

use super::titles::{contained, work_key};
use super::{ArtistBasis, MatchProfile, Offer, OfferKind, StreamScore, WHOLE_CONCERT_MS, Wanted, text_key};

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
    let upload = upload_of_one_song(o);
    let work = || upload && names_work(w, &theirs);
    if s.title >= ALIKE || contained(&ours, &theirs) {
        return artist || album || s.length_ok(MatchProfile::Stream) == Some(true) || work();
    }
    if upload && says_its_words(&ours, &theirs) && (artist || work()) {
        return true;
    }
    artist && s.length_ok(MatchProfile::Own) == Some(true) && (album || latin(&ours) != latin(&theirs))
}

/// Whether the title has every word of the one wanted, in another order: "Pursuit - Ace Attorney 6: Spirit of Justice"
/// for "Spirit of Justice - Pursuit". Every one: two movements of a symphony differ by a single word.
fn says_its_words(ours: &str, theirs: &str) -> bool {
    let said: HashSet<&str> = theirs.split(' ').collect();
    ours.split(' ').count() >= 3 && ours.split(' ').all(|w| said.contains(w))
}

/// Not an hour of somebody playing the game, and not a service's own song: that one credits its players, and would
/// play as a guess.
fn upload_of_one_song(o: &Offer<'_>) -> bool {
    o.kind != OfferKind::Song && o.duration_ms.is_none_or(|ms| ms <= WHOLE_CONCERT_MS)
}

/// Words of a record's sleeve that don't say which game or film it is the music of, as [`text_key`] writes them.
const SLEEVE: [&str; 9] =
    ["original", "game", "soundtrack", "ost", "music", "オリシナル", "サウントトラック", "サントラ", "tvアニメ"];

/// Whether an upload's title says which game or film the song is from: most words of the album's name, which the
/// uploaders shorten ("5 PM (Rainy) - Animal Crossing New Leaf" for "Animal Crossing: New Leaf (3DS)"). They name the
/// composer nowhere. One word is too little, but where words aren't parted ("逆転裁判5").
fn names_work(w: &Wanted<'_>, theirs: &str) -> bool {
    let work = w.album.map(work_key).unwrap_or_default();
    let ours = text_key(w.title);
    let within = |text: &str, word: &str| {
        if latin(word) { text.split(' ').any(|t| t == word) } else { text.contains(word) }
    };
    // What the song's own title says already tells nothing of the album.
    let words: Vec<&str> = work.split(' ').filter(|word| !SLEEVE.contains(word) && !within(&ours, word)).collect();
    let said: Vec<&&str> = words.iter().filter(|word| within(theirs, word)).collect();
    let enough = said.len() >= 2 || said.iter().any(|word| !latin(word) && word.chars().count() >= 4);
    enough && said.len() * 5 >= words.len() * 3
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

#[cfg(test)]
mod tests {
    use super::super::{Offer, OfferKind, SongOrigin, Wanted, score};
    use super::could_be;

    /// Uploads of game music name the game and not the composer: 201 right answers of a real history weren't offered.
    #[test]
    fn an_upload_that_names_the_game_may_be_the_song() {
        let asked = |title: &str, album: &str, row: &str, secs: u64| {
            let w = Wanted {
                title,
                artist: "Kai Moreno",
                album: Some(album),
                duration_ms: None,
                origin: SongOrigin::Release,
            };
            let artists = ["someone".to_owned()];
            let version = crate::title::Title::parse(row).version();
            let o = Offer {
                title: row,
                artists: &artists,
                album: None,
                duration_ms: Some(secs * 1000),
                version,
                kind: OfferKind::Upload,
            };
            let s = score(&w, &o);
            assert!(!s.sure(super::MatchProfile::Stream), "{row}: a person decides");
            could_be(&w, &o, &s)
        };
        assert!(asked(
            "5 PM - Rainy",
            "Harbour Crossing: New Tide (3DS)",
            "5 PM (Rainy) - Harbour Crossing New Tide",
            180
        ));
        assert!(asked(
            "The Tower",
            "Captain Reed vs. Night Attorney Magical Music",
            "The Tower - Captain Reed Vs. Night Attorney",
            90
        ));
        assert!(asked("尋問", "逆転裁判5 オリジナル・サウンドトラック", "逆転裁判5　尋問", 90));
        assert!(
            !asked("The Tower", "Captain Reed vs. Night Attorney", "The Tower - Some Other Game", 90),
            "another game"
        );
        assert!(
            !asked("尋問", "逆転裁判5 オリジナル・サウンドトラック", "尋問 オリジナル・サウンドトラック", 90),
            "only the sleeve's words"
        );
        assert!(
            !asked(
                "The Tower",
                "Captain Reed vs. Night Attorney Magical Music",
                "The Tower - Captain Reed Vs. Night Attorney",
                9000
            ),
            "hours of the game"
        );
    }
}
