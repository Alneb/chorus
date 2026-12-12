//! The alias book: every spelling and relation of artist names from every allowed source
//! (METADATA.md §8.1; G-307 builds it from the store, the catalogue and listens).
//!
//! Two rules are in the type, not in callers:
//! * **No channel names** (owner, session 016): a stream source (YouTube, YouTube Music, …) can't
//!   add an alias; [`AliasBook::add`] refuses it.
//! * **Band members** (owner, session 016, §17 Q13): a library credit that is a subset of a
//!   source's agrees only when every extra artist is a member of the library's band per
//!   MusicBrainz membership ([`AliasBook::agreement`] → `BandMembers`); any other subset is
//!   `Subset`, which policies send to review, never to an automatic decision.

use std::collections::{BTreeSet, HashMap};

use crate::model::{Source, SourceKind};
use crate::normal::{NameKey, fold};
use crate::rules::ArtistAgreement;

chorus_domain::wire_enum! {
    /// How two names relate.
    pub enum Relation {
        /// Another spelling of the same artist.
        Same = "same",
        /// The first is a member of the second (a band).
        BandMember = "band_member",
    }
}

/// A source the book refuses: stream channel names never become aliases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0} names are never aliases (stream channel names; owner, session 016)")]
pub struct RefusedSource(pub Source);

/// The comparison key of an artist name: the artist key, accents dropped.
fn key(name: &str) -> String {
    fold(NameKey::artist(name).as_str())
}

/// Name ↔ name relations with the sources that state each.
#[derive(Debug, Clone, Default)]
pub struct AliasBook {
    /// `(a, b) → relation`: `Same` is stored both ways; `BandMember` as (member, band).
    edges: HashMap<(String, String), (Relation, BTreeSet<Source>)>,
}

impl AliasBook {
    /// Record that `a` relates to `b`, as `source` says.
    pub fn add(&mut self, a: &str, b: &str, relation: Relation, source: Source) -> Result<(), RefusedSource> {
        if source.kind() == SourceKind::Stream {
            return Err(RefusedSource(source));
        }
        let (ka, kb) = (key(a), key(b));
        if ka == kb || ka.is_empty() || kb.is_empty() {
            return Ok(()); // already the same key, or nothing to relate
        }
        let mut put = |x: &String, y: &String| {
            let e = self.edges.entry((x.clone(), y.clone())).or_insert((relation, BTreeSet::new()));
            e.1.insert(source);
        };
        put(&ka, &kb);
        if relation == Relation::Same {
            put(&kb, &ka);
        }
        Ok(())
    }

    /// Whether two names are the same artist: equal keys, or a `Same` alias.
    pub fn same(&self, a: &str, b: &str) -> bool {
        let (ka, kb) = (key(a), key(b));
        ka == kb || matches!(self.edges.get(&(ka, kb)), Some((Relation::Same, _)))
    }

    /// Whether `member` is a member of `band` per the book (MusicBrainz membership).
    pub fn is_member(&self, member: &str, band: &str) -> bool {
        matches!(self.edges.get(&(key(member), key(band))), Some((Relation::BandMember, _)))
    }

    /// How a library credit's artists agree with a source's (the owner's band-member rule).
    pub fn agreement(&self, library: &[String], source: &[String]) -> ArtistAgreement {
        let exact = |a: &String, b: &String| key(a) == key(b);
        let aliased = |a: &String, b: &String| self.same(a, b);
        let covers = |eq: &dyn Fn(&String, &String) -> bool, xs: &[String], ys: &[String]| {
            xs.iter().all(|x| ys.iter().any(|y| eq(x, y)))
        };
        if library.is_empty() || source.is_empty() {
            return ArtistAgreement::None;
        }
        if covers(&exact, library, source) && covers(&exact, source, library) {
            return ArtistAgreement::Same;
        }
        if covers(&aliased, library, source) && covers(&aliased, source, library) {
            return ArtistAgreement::Alias;
        }
        if !covers(&aliased, library, source) {
            return ArtistAgreement::None;
        }
        let extras = source.iter().filter(|s| !library.iter().any(|l| self.same(l, s)));
        let members = extras.clone().all(|x| library.iter().any(|band| self.is_member(x, band)));
        if members { ArtistAgreement::BandMembers } else { ArtistAgreement::Subset }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn channel_names_never_enter_the_book() {
        let mut book = AliasBook::default();
        assert_eq!(
            book.add("Kate Bush", "KateBushMusic", Relation::Same, Source::YouTube),
            Err(RefusedSource(Source::YouTube))
        );
        assert!(!book.same("Kate Bush", "KateBushMusic"));
        book.add("Thee Silver Mt. Zion", "A Silver Mt. Zion", Relation::Same, Source::MusicBrainz).unwrap();
        assert!(book.same("a silver mt. zion", "Thee Silver Mt. Zion"));
    }

    /// Camel's *Breathless* in the catalogue credits every member (CATALOGUE.md §8).
    #[test]
    fn band_members_agree_only_through_membership() {
        let mut book = AliasBook::default();
        for m in ["Andrew Latimer", "Peter Bardens"] {
            book.add(m, "Camel", Relation::BandMember, Source::MusicBrainz).unwrap();
        }
        let lib = names(&["Camel"]);
        assert_eq!(book.agreement(&lib, &names(&["Camel"])), ArtistAgreement::Same);
        assert_eq!(
            book.agreement(&lib, &names(&["Camel", "Andrew Latimer", "Peter Bardens"])),
            ArtistAgreement::BandMembers
        );
        assert_eq!(book.agreement(&lib, &names(&["Camel", "Mike Oldfield"])), ArtistAgreement::Subset);
        assert_eq!(book.agreement(&lib, &names(&["Andrew Latimer"])), ArtistAgreement::None);
        assert_eq!(book.agreement(&names(&["The Beatles"]), &names(&["Beatles"])), ArtistAgreement::Same);
    }
}
