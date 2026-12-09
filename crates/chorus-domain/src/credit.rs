//! Artist credits and names.
//!
//! **Credits** follow MusicBrainz: a credit is an ordered list of parts, each naming an artist,
//! how they were credited on this item, and the join phrase that follows ("Daft Punk feat.
//! Pharrell Williams" = [Daft Punk, " feat. "], [Pharrell Williams, ""]). The display string is
//! *derived* by [`ArtistCredit::display`] and never stored, so it cannot drift from the artists
//! it names. Charts count every credited artist (Maloja's rule), via [`ArtistCredit::artists`].
//!
//! **Names** are [`Alias`]es, never a plain column: an artist, release or recording may be known
//! under several spellings (imported scrobbles, tags, provider data), each with its source, and
//! exactly one is primary. This is Koito's schema pattern (docs/research/04); [`Aliases`] keeps
//! the "exactly one primary" invariant inside its constructor and mutators, and the store mirrors
//! it with a partial unique index.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::entity::Artist;
use crate::id::Id;

/// One part of an artist credit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditPart {
    pub artist: Id<Artist>,
    /// The name as printed on this item (may differ from the artist's primary alias).
    pub credited_as: String,
    /// Text placed after this part: `" & "`, `" feat. "`, or `""` for the last part.
    pub join: String,
}

/// An ordered, non-empty artist credit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<CreditPart>", into = "Vec<CreditPart>")]
pub struct ArtistCredit(Vec<CreditPart>);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CreditError {
    #[error("an artist credit needs at least one artist")]
    Empty,
}

impl ArtistCredit {
    pub fn new(parts: Vec<CreditPart>) -> Result<Self, CreditError> {
        if parts.is_empty() { Err(CreditError::Empty) } else { Ok(Self(parts)) }
    }

    /// A single artist, credited under `name`.
    pub fn single(artist: Id<Artist>, name: impl Into<String>) -> Self {
        Self(vec![CreditPart { artist, credited_as: name.into(), join: String::new() }])
    }

    pub fn parts(&self) -> &[CreditPart] {
        &self.0
    }

    /// The credit as it reads: every part's credited name followed by its join phrase.
    pub fn display(&self) -> String {
        self.0.iter().fold(String::new(), |mut out, p| {
            out.push_str(&p.credited_as);
            out.push_str(&p.join);
            out
        })
    }

    /// Every credited artist, in order, without duplicates (charts count each one).
    pub fn artists(&self) -> Vec<Id<Artist>> {
        let mut out: Vec<Id<Artist>> = Vec::with_capacity(self.0.len());
        for p in &self.0 {
            if !out.contains(&p.artist) {
                out.push(p.artist);
            }
        }
        out
    }
}

impl TryFrom<Vec<CreditPart>> for ArtistCredit {
    type Error = CreditError;
    fn try_from(v: Vec<CreditPart>) -> Result<Self, Self::Error> {
        Self::new(v)
    }
}
impl From<ArtistCredit> for Vec<CreditPart> {
    fn from(c: ArtistCredit) -> Self {
        c.0
    }
}

crate::wire_enum! {
    /// Where a spelling of a name came from. Decides precedence when choosing a primary alias:
    /// curated sources (the owner, MusicBrainz) beat incidental ones (an imported scrobble).
    /// Declaration order *is* the precedence (`Ord` is derived from it).
    #[derive(PartialOrd, Ord)]
    pub enum AliasSource {
        /// Typed or chosen by a user: always wins.
        User = "user",
        MusicBrainz = "musicbrainz",
        /// Read from the file's tags.
        FileTag = "file_tag",
        /// Learned from another provider (Deezer, Discogs, YouTube Music…).
        Provider = "provider",
        /// Seen in a scrobble (ours or imported).
        Scrobble = "scrobble",
        /// Guessed by chorus from the path (an album named after its folder): the weakest source.
        Inferred = "inferred",
    }
}

crate::wire_enum! {
    /// What kind of name an alias is (MusicBrainz's alias types, plus how a release printed it).
    pub enum AliasKind {
        /// A name the artist goes by.
        Name = "name",
        /// A legal name ("Robert Allen Zimmerman").
        Legal = "legal",
        /// A misspelling or abbreviation that should still find the artist; never shown.
        SearchHint = "search_hint",
        /// How one release credited the artist ("Thee Silver Mt. Zion Memorial Orchestra").
        CreditedAs = "credited_as",
        /// The Latin-script form of a name in another script: sorting and search use it.
        Romanised = "romanised",
    }
}

/// One spelling of a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alias {
    pub text: String,
    pub source: AliasSource,
}

/// All spellings of one entity's name, with exactly one primary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aliases {
    primary: Alias,
    others: Vec<Alias>,
}

impl Aliases {
    pub fn new(primary: Alias) -> Self {
        Self { primary, others: Vec::new() }
    }

    pub fn primary(&self) -> &Alias {
        &self.primary
    }

    pub fn others(&self) -> &[Alias] {
        &self.others
    }

    /// Record a spelling. Exact duplicates (same text) are ignored; a spelling from a source
    /// that outranks the current primary's becomes primary (the old primary is kept as an
    /// alias, never lost). Returns whether the primary changed, so callers can emit a change.
    pub fn add(&mut self, alias: Alias) -> bool {
        if alias.text == self.primary.text || self.others.iter().any(|a| a.text == alias.text) {
            return false;
        }
        if alias.source < self.primary.source {
            let old = std::mem::replace(&mut self.primary, alias);
            self.others.push(old);
            true
        } else {
            self.others.push(alias);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(id: i64) -> Id<Artist> {
        Id::from_raw(id)
    }

    #[test]
    fn display_is_derived_from_parts() {
        let c = ArtistCredit::new(vec![
            CreditPart { artist: a(1), credited_as: "Daft Punk".into(), join: " feat. ".into() },
            CreditPart { artist: a(2), credited_as: "Pharrell Williams".into(), join: String::new() },
        ])
        .unwrap();
        assert_eq!(c.display(), "Daft Punk feat. Pharrell Williams");
        assert_eq!(c.artists(), vec![a(1), a(2)]);
        assert_eq!(ArtistCredit::new(vec![]), Err(CreditError::Empty));
    }

    #[test]
    fn better_source_takes_primary_and_keeps_the_old_one() {
        let mut names = Aliases::new(Alias { text: "beyonce".into(), source: AliasSource::Scrobble });
        assert!(!names.add(Alias { text: "beyonce".into(), source: AliasSource::FileTag })); // duplicate text
        assert!(names.add(Alias { text: "Beyoncé".into(), source: AliasSource::MusicBrainz }));
        assert_eq!(names.primary().text, "Beyoncé");
        assert_eq!(names.others()[0].text, "beyonce");
        assert!(!names.add(Alias { text: "BEYONCE".into(), source: AliasSource::Provider }));
    }
}
