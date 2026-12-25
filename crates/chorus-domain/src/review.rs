//! Albums that music magazines praise [G-184] (docs/design/DISCOVERY.md §11): which magazines there are, whom a
//! person chose, and which album one of their articles is about.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

crate::wire_enum! {
    /// A magazine whose reviews chorus reads. They are a fixed list: each names its albums in a way of its own, and
    /// only those whose terms and `robots.txt` leave their list to programs are on it (SERVICES.md).
    pub enum Reviewer {
        BandcampDaily = "bandcamp_daily",
        Stereogum = "stereogum",
        Quietus = "quietus",
        AngryMetalGuy = "angry_metal_guy",
        HeavyBlog = "heavy_blog",
        EverythingIsNoise = "everything_is_noise",
        ProgressiveAspect = "progressive_aspect",
    }
}

impl Reviewer {
    /// Its own name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::BandcampDaily => "Bandcamp Daily",
            Self::Stereogum => "Stereogum",
            Self::Quietus => "The Quietus",
            Self::AngryMetalGuy => "Angry Metal Guy",
            Self::HeavyBlog => "Heavy Blog Is Heavy",
            Self::EverythingIsNoise => "Everything Is Noise",
            Self::ProgressiveAspect => "The Progressive Aspect",
        }
    }

    /// What it writes about, in a few words.
    pub const fn about(self) -> &'static str {
        match self {
            Self::BandcampDaily => "independent music of every kind",
            Self::Stereogum => "indie rock, an album a week",
            Self::Quietus => "experimental and underground",
            Self::AngryMetalGuy => "metal",
            Self::HeavyBlog => "metal and heavy music",
            Self::EverythingIsNoise => "progressive, heavy and unusual",
            Self::ProgressiveAspect => "progressive rock",
        }
    }

    const fn bit(self) -> u16 {
        1 << self as u16
    }

    /// The artist and the album an article is about, from its title and its summary (as text, `<em>` kept). `None`: it isn't a review of one album. What looks like one and isn't has no album of that name.
    pub fn album_in(self, title: &str, summary: &str) -> Option<(String, String)> {
        let title = title.replace('\u{a0}', " ");
        let title = title.trim();
        let (artist, album) = match self {
            // Justice, “Grand Theft Auto VI: Original Score”
            Self::BandcampDaily => title.strip_suffix('”')?.rsplit_once(", “")?,
            // Album Of The Week: Roc Marciano <em>Mount Marci II</em>
            Self::Stereogum => {
                let (_, about) = summary.split_once("Album Of The Week: ")?;
                let (artist, rest) = about.split_once("<em>")?;
                (artist, rest.split_once("</em>")?.0)
            }
            Self::Quietus
            | Self::AngryMetalGuy
            | Self::HeavyBlog
            | Self::EverythingIsNoise
            | Self::ProgressiveAspect => title.split_once(" – ").or_else(|| title.split_once(" - "))?,
        };
        named(artist, bare(album))
    }
}

/// An album's title without what a magazine puts after it ("Review", "[Things You Might Have Missed 2026]", "(4CD
/// Boxset)") and around it.
fn bare(title: &str) -> &str {
    let mut t = title.trim();
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some((before, _)) = t.strip_suffix(close).and_then(|t| t.rsplit_once(open))
            && !before.trim().is_empty()
        {
            t = before.trim();
        }
    }
    t = t.strip_suffix(" Review").unwrap_or(t).trim();
    t.trim_matches(['“', '”', '‘', '’', '"'])
}

fn named(artist: &str, album: &str) -> Option<(String, String)> {
    let (artist, album) = (artist.trim(), album.trim());
    let says = |s: &str| s.chars().any(char::is_alphanumeric);
    (says(artist) && says(album)).then(|| (artist.to_owned(), album.to_owned()))
}

/// The magazines a person chose; none until they do. A list of names in JSON, in which a name that this
/// version doesn't know is left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reviewers(u16);

impl Reviewers {
    pub const fn has(self, one: Reviewer) -> bool {
        self.0 & one.bit() != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn with(self, one: Reviewer, on: bool) -> Self {
        Self(if on { self.0 | one.bit() } else { self.0 & !one.bit() })
    }

    /// Those of either.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn iter(self) -> impl Iterator<Item = Reviewer> {
        Reviewer::ALL.iter().copied().filter(move |r| self.has(*r))
    }
}

impl FromIterator<Reviewer> for Reviewers {
    fn from_iter<I: IntoIterator<Item = Reviewer>>(all: I) -> Self {
        all.into_iter().fold(Self::default(), |of, one| of.with(one, true))
    }
}

impl Serialize for Reviewers {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for Reviewers {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Vec::<String>::deserialize(d)?.iter().filter_map(|name| Reviewer::parse(name)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(by: Reviewer, title: &str) -> Option<(String, String)> {
        by.album_in(title, "")
    }

    fn pair(artist: &str, album: &str) -> Option<(String, String)> {
        Some((artist.into(), album.into()))
    }

    /// Titles as the magazines wrote them (read 2026-12-25).
    #[test]
    fn a_review_names_its_album() {
        let daily = Reviewer::BandcampDaily;
        assert_eq!(of(daily, "Damon Locks & D-Composed, “Dawning”"), pair("Damon Locks & D-Composed", "Dawning"));
        assert_eq!(of(daily, "On “All Ages,” Lorenzo Senni Relives His Punk-Rock Past"), None);
        assert_eq!(of(daily, "The Best Jazz of 2026"), None);

        let metal = Reviewer::AngryMetalGuy;
        assert_eq!(
            of(metal, "Kaatayra – Caminhos de Água [Things You Might Have Missed 2026]"),
            pair("Kaatayra", "Caminhos de Água")
        );
        assert_eq!(of(metal, "Kalandra – The Other Side Review"), pair("Kalandra", "The Other Side"));
        assert_eq!(of(Reviewer::HeavyBlog, "Aodon - Khasmin"), pair("Aodon", "Khasmin"));
        assert_eq!(of(Reviewer::EverythingIsNoise, "Radiant Knife – “Sankalpa”"), pair("Radiant Knife", "Sankalpa"));
        assert_eq!(
            of(Reviewer::ProgressiveAspect, "Uriah Heep – Beautiful Dream 1975-1977 (4CD Boxset)"),
            pair("Uriah Heep", "Beautiful Dream 1975-1977")
        );
        assert_eq!(of(Reviewer::Quietus, "Pharaoh Overlord\u{a0}– 7"), pair("Pharaoh Overlord", "7"));
        assert_eq!(of(Reviewer::Quietus, "The Quietus Tracks of the Year 2026"), None);
    }

    #[test]
    fn where_the_title_runs_both_together_the_summary_tells_them_apart() {
        let summary =
            "The post Album Of The Week: Star’s Revenge <em>Star’s Revenge II</em> appeared first on Stereogum.";
        assert_eq!(
            Reviewer::Stereogum.album_in("Album Of The Week: Star’s Revenge Star’s Revenge II", summary),
            pair("Star’s Revenge", "Star’s Revenge II")
        );
    }

    #[test]
    fn a_choice_is_a_list_of_names_and_an_unknown_one_is_left_out() {
        let two: Reviewers = [Reviewer::Quietus, Reviewer::BandcampDaily].into_iter().collect();
        assert_eq!(serde_json::to_string(&two).unwrap(), r#"["bandcamp_daily","quietus"]"#);
        assert_eq!(serde_json::from_str::<Reviewers>(r#"["quietus","tomorrows","bandcamp_daily"]"#).unwrap(), two);
        assert_eq!(two.with(Reviewer::Quietus, false).iter().collect::<Vec<_>>(), [Reviewer::BandcampDaily]);
        assert!(Reviewers::default().is_empty() && Reviewer::ALL.len() <= 16);
    }
}
