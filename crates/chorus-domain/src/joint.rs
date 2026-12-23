//! Several artists in one name: "Queen & David Bowie", or "A feat. B" as an upload names its artist. The
//! splitter ([`crate::split`]) reads a credit when it is filed and may not know the people yet; this looks at
//! a stored name again, with the whole library known.
//!
//! "Daryl Hall & John Oates" is a duo, and its two names are in many libraries as well, because another source
//! credits them one by one. So being named beside each other says nothing. What tells is that each of them
//! makes music **alone**:
//!
//! 1. "feat." is in no band's name: the one before it must be an artist with a song alone, the guest may be
//!    anybody;
//! 2. at "&", ",", "x", "vs" and the like, every one of them must have [`ALONE`] songs alone at least, and no
//!    fewer than there are under the joint name; one of them must be known to MusicBrainz ("Professor Layton
//!    vs. Phoenix Wright" is a game).
//!
//! Anything else stays one name, for a person to split.

use crate::key::NameKey;
use crate::split::{NamePart, SplitCredit, split_credit};

/// So many songs credited to nobody else make somebody an artist of their own.
const ALONE: usize = 2;

/// What an artist does without the others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Alone {
    /// Songs credited to nobody else.
    pub songs: usize,
    pub in_musicbrainz: bool,
}

const GUEST: [&str; 3] = [" feat", " ft", " featuring"];

fn names_a_guest(join: &str) -> bool {
    GUEST.contains(&join.trim_end().trim_end_matches('.').to_ascii_lowercase().as_str())
}

/// The artists in the name `text`, which `songs` songs are filed under; `None` where it is one, or may be.
/// `alone` tells of an artist by its name's key. Never ask it for a name MusicBrainz knows as one artist.
pub fn several_in(text: &str, songs: usize, alone: impl Fn(&NameKey) -> Option<Alone>) -> Option<Vec<NamePart>> {
    let whole = NameKey::artist(text);
    let by_name = |k: &NameKey| (*k != whole).then(|| alone(k)).flatten();
    let stands = |k: &NameKey| by_name(k).is_some_and(|a| a.songs >= ALONE);
    let SplitCredit { parts, doubtful } = split_credit(text, stands);
    let spelled = parts.len() > 1 && parts.last().is_some_and(|p| p.join.is_empty());
    let mut keys: Vec<NameKey> = parts.iter().map(|p| NameKey::artist(&p.name)).collect();
    if doubtful || !spelled || keys.iter().any(NameKey::is_empty) {
        return None;
    }
    // Whoever a guest is a guest of; behind them, names nobody needs to know.
    let hosts = parts.iter().position(|p| names_a_guest(&p.join)).map_or(parts.len(), |at| at + 1);
    let has_guest = hosts < parts.len();
    // " / " and ";" join titles and languages as often as people.
    if parts.iter().any(|p| matches!(p.join.trim(), "/" | ";")) {
        return None;
    }
    let known: Vec<Alone> = keys[..hosts].iter().filter_map(by_name).collect();
    let few = known.iter().map(|a| a.songs).min().unwrap_or_default();
    let enough = if has_guest && hosts == 1 {
        few > 0
    } else {
        few >= ALONE && few >= songs && known.iter().any(|a| a.in_musicbrainz)
    };
    keys.sort_unstable();
    keys.dedup();
    (known.len() == hosts && enough && keys.len() == parts.len()).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two bands MusicBrainz knows, one it doesn't, and two people named only beside others.
    fn alone(k: &NameKey) -> Option<Alone> {
        let of = |songs, in_musicbrainz| Some(Alone { songs, in_musicbrainz });
        match k.as_str() {
            "lanterns" => of(50, true),
            "ana ríos" => of(12, true),
            "marta" => of(3, false),
            "leo" => of(4, false),
            "once" => of(1, true),
            "hall" | "oates" => of(0, false),
            _ => None,
        }
    }

    fn names(text: &str, songs: usize) -> Vec<String> {
        several_in(text, songs, alone).unwrap_or_default().into_iter().map(|p| p.name).collect()
    }

    #[test]
    fn artists_who_play_alone_are_several() {
        assert_eq!(names("The Lanterns & Ana Ríos", 1), ["The Lanterns", "Ana Ríos"]);
        assert_eq!(names("ANA RÍOS x The Lanterns", 1), ["ANA RÍOS", "The Lanterns"]);
        assert_eq!(names("The Lanterns, Ana Ríos, Leo", 2), ["The Lanterns", "Ana Ríos", "Leo"]);
        let parts = several_in("The Lanterns & Ana Ríos", 1, alone).unwrap();
        assert!(crate::split::rule_spells("The Lanterns & Ana Ríos", &parts), "what is printed stays");
    }

    #[test]
    fn a_duo_stays_one() {
        for duo in ["Hall & Oates", "Once & Ana Ríos", "Leo vs. Marta", "Ana Ríos & Nobody", "Ana Ríos & Ana Ríos"]
        {
            assert!(names(duo, 1).is_empty(), "{duo}");
        }
        assert!(names("Ana Ríos & Leo", 9).is_empty(), "more songs together than one of them has alone");
        assert_eq!(names("The Lanterns", 1), [""; 0]);
    }

    #[test]
    fn a_guest_is_never_part_of_a_bands_name() {
        assert_eq!(names("Once ft. Nobody Yet", 1), ["Once", "Nobody Yet"]);
        assert_eq!(names("The Lanterns Feat. Hall", 1), ["The Lanterns", "Hall"]);
        assert!(names("Paper Moon (feat. Ana Ríos)", 1).is_empty(), "a title");
        assert_eq!(names("Nobody ft. Ana Ríos", 1), [""; 0]);
        assert_eq!(names("The Lanterns / Ana Ríos", 1), [""; 0]);
    }
}
