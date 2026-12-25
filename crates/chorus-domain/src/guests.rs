//! Who plays along on a song, beside its first artist. One source credits a guest, another writes them in the
//! title ("Song (feat. B)" by A, "Song" by A and B), a third leaves them out: leaving out says nothing,
//! naming somebody else does.

use crate::key::{KeyKind, sort_key};
use crate::split::every_name;

/// The guests of one song, however its source names them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Guests {
    /// One by one, each by every name known for them, without accents.
    names: Vec<Vec<String>>,
    /// The same names as they stand, to find a longer or shorter spelling in.
    text: String,
}

fn key(s: &str) -> String {
    sort_key(s, KeyKind::Text)
}

impl Guests {
    /// `credited`: the names of the credit but the first; `in_title`: what [`crate::title::Title::guests`] says.
    pub fn of(credited: &[String], in_title: &str) -> Self {
        let credited: Vec<Vec<String>> = credited.iter().map(|n| vec![n.clone()]).collect();
        Self::known_as(&credited, in_title)
    }

    /// As [`Self::of`], where each of the credited goes by several names ("初音ミク", "Hatsune Miku"): any of
    /// them names the guest.
    pub fn known_as(credited: &[Vec<String>], in_title: &str) -> Self {
        let mut names: Vec<Vec<String>> =
            credited.iter().map(|of| of.iter().map(|n| key(n)).filter(|n| !n.is_empty()).collect()).collect();
        let mut whole: Vec<String> = names.iter().flatten().cloned().collect();
        whole.push(key(in_title));
        names.extend(every_name(in_title).iter().map(|n| key(n)).filter(|n| !n.is_empty()).map(|n| vec![n]));
        names.retain(|of| !of.is_empty());
        Self { names, text: format!(" {} ", whole.join(" | ")) }
    }

    /// Whether `other` has this name, as long or longer, or with other word breaks ("KV/DC", "KVDC").
    fn is_in(name: &str, other: &Self) -> bool {
        let whole = |n: &str| n.split(' ').collect::<String>();
        other.text.contains(&format!(" {name} ")) || other.names.iter().flatten().any(|n| whole(n) == whole(name))
    }

    /// Whether all of them are named by `other`.
    fn all_in(&self, other: &Self) -> bool {
        self.names.iter().all(|of| of.iter().any(|n| Self::is_in(n, other)))
    }

    /// Whether everybody this text names is one of them, by a name of theirs.
    pub fn include(&self, text: &str) -> bool {
        let one_of_them = |name: &str| {
            let name = key(name);
            !name.is_empty() && self.names.iter().flatten().any(|n| *n == name)
        };
        let each = every_name(text);
        one_of_them(text) || (!each.is_empty() && each.iter().all(|n| one_of_them(n)))
    }

    /// Whether one names nobody the other leaves unnamed: "Uri Ginè" and "Uri Giné de Bongo Botrako" are one
    /// guest, and a source may name fewer. Two that each name somebody the other doesn't know disagree.
    pub fn agree(&self, other: &Self) -> bool {
        self.all_in(other) || other.all_in(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credited(names: &[&str]) -> Guests {
        Guests::of(&names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>(), "")
    }

    fn agree(a: &Guests, b: &Guests) -> bool {
        assert_eq!(a.agree(b), b.agree(a), "symmetric");
        a.agree(b)
    }

    #[test]
    fn a_guest_left_out_says_nothing() {
        assert!(agree(&credited(&[]), &credited(&["Ana Ríos"])));
        assert!(agree(&credited(&["Leo"]), &credited(&["Ana Ríos", "Leo"])));
        assert!(agree(&Guests::of(&[], "Leo & Ana Rios"), &credited(&["Ana Ríos", "Leo"])));
    }

    #[test]
    fn a_name_may_be_longer_or_whole() {
        assert!(agree(&credited(&["Ana Ríos de Los Faroles"]), &Guests::of(&[], "Ana Rìos")));
        assert!(agree(&credited(&["Leo & Ana from TIDE"]), &Guests::of(&[], "Leo & Ana From Tide")));
    }

    #[test]
    fn a_guest_goes_by_every_name_known_for_them() {
        let miku = |names: &[&str]| Guests::known_as(&[names.iter().map(|n| (*n).to_owned()).collect()], "");
        let both = miku(&["初音ミク", "Hatsune Miku"]);
        assert!(agree(&both, &Guests::of(&[], "Hatsune Miku")));
        assert!(agree(&both, &credited(&["初音ミク"])));
        assert!(!agree(&both, &credited(&["Ana Ríos"])));
        assert!(!agree(&credited(&["初音ミク"]), &credited(&["Hatsune Miku"])), "nobody says they are one");
        assert!(agree(&credited(&["KV/DC"]), &Guests::of(&[], "KVDC")), "other word breaks");
    }

    #[test]
    fn a_text_may_name_the_guests() {
        let two = credited(&["Ana Ríos", "Leo"]);
        assert!(two.include("Ana Rios") && two.include("Leo & Ana Ríos"));
        assert!(credited(&["Hall & Oates"]).include("Hall & Oates"));
        assert!(!two.include("Ana") && !two.include("Leo & Marta") && !two.include("You") && !two.include(""));
    }

    #[test]
    fn two_other_guests_disagree() {
        assert!(!agree(&credited(&["Ana Ríos"]), &credited(&["Leo"])));
        assert!(!agree(&credited(&["Ana Ríos", "Leo"]), &Guests::of(&[], "Leo & Marta")));
        // Not a part of a word.
        assert!(!agree(&credited(&["Ana"]), &credited(&["Anabel"])));
    }
}
