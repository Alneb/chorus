//! Who plays along on a song, beside its first artist. One source credits a guest, another writes them in the
//! title ("Song (feat. B)" by A, "Song" by A and B), a third leaves them out: leaving out says nothing,
//! naming somebody else does.

use crate::key::{KeyKind, sort_key};
use crate::split::every_name;

/// The guests of one song, however its source names them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Guests {
    /// One by one, without accents.
    names: Vec<String>,
    /// The same names as they stand, to find a longer or shorter spelling in.
    text: String,
}

fn key(s: &str) -> String {
    sort_key(s, KeyKind::Text)
}

impl Guests {
    /// `credited`: the names of the credit but the first; `in_title`: what [`crate::title::Title::guests`] says.
    pub fn of(credited: &[String], in_title: &str) -> Self {
        let mut names: Vec<String> = credited.iter().map(|n| key(n)).collect();
        names.extend(every_name(in_title).iter().map(|n| key(n)));
        names.retain(|n| !n.is_empty());
        let whole: Vec<String> = credited.iter().map(|n| key(n)).chain([key(in_title)]).collect();
        Self { names, text: format!(" {} ", whole.join(" | ")) }
    }

    /// Whether all of them are named by `other`, by a name as long or longer.
    fn all_in(&self, other: &Self) -> bool {
        self.names.iter().all(|n| other.text.contains(&format!(" {n} ")))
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
    fn two_other_guests_disagree() {
        assert!(!agree(&credited(&["Ana Ríos"]), &credited(&["Leo"])));
        assert!(!agree(&credited(&["Ana Ríos", "Leo"]), &Guests::of(&[], "Leo & Marta")));
        // Not a part of a word.
        assert!(!agree(&credited(&["Ana"]), &credited(&["Anabel"])));
    }
}
