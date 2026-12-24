//! An album's place in a series, as one claim value a person can read too: the series' name, the album's number in
//! it and the series' page ("The Bootleg Series #5 https://musicbrainz.org/series/…"). The page's last part is the
//! series' MusicBrainz id. The "#" is always there, so a name that ends in a number of its own stays whole.

use std::fmt;

const PAGE: &str = "https://musicbrainz.org/series/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesPlace {
    /// The series' MusicBrainz id.
    pub mbid: String,
    pub name: String,
    /// "5", "12.5", "Vol. 3": as the source writes it.
    pub number: Option<String>,
}

impl SeriesPlace {
    /// `None` without a name, or when the id is no MusicBrainz id.
    pub fn new(mbid: &str, name: &str, number: Option<&str>) -> Option<Self> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let mbid = chorus_domain::id::Mbid::<()>::parse(mbid).ok()?.to_string();
        // A number with the sign of its own ("#5") is written without it.
        let number = number.map(|n| n.replace('#', " ").split_whitespace().collect::<Vec<_>>().join(" "));
        (!name.is_empty()).then(|| Self { mbid, name, number: number.filter(|n| !n.is_empty()) })
    }

    /// A claim's value read back.
    pub fn parse(value: &str) -> Option<Self> {
        let (rest, page) = value.rsplit_once(' ')?;
        let (name, number) = rest.rsplit_once(" #")?;
        Self::new(page.strip_prefix(PAGE)?, name, Some(number))
    }
}

impl fmt::Display for SeriesPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} #{} {PAGE}{}", self.name, self.number.as_deref().unwrap_or_default(), self.mbid)
    }
}

/// What a number is sorted by: its first whole number, then what follows it. Those without one come last.
pub fn number_key(number: Option<&str>) -> (bool, u64, String) {
    let number = number.unwrap_or_default();
    let digits = number.trim_start_matches(|c: char| !c.is_ascii_digit());
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let (first, rest) = digits.split_at(end);
    match first.parse() {
        Ok(n) => (false, n, rest.to_owned()),
        Err(_) => (true, 0, String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "b1a9c0e9-d987-4042-ae91-78d6a3267d69";

    #[test]
    fn a_place_reads_back_as_it_was_written() {
        for (name, number) in [("The Bootleg Series", Some("5")), ("Songs #3", None), ("Mix", Some("Vol. 12.5"))] {
            let place = SeriesPlace::new(ID, name, number).unwrap();
            assert_eq!((place.name.as_str(), place.number.as_deref()), (name, number));
            assert_eq!(SeriesPlace::parse(&place.to_string()), Some(place));
        }
        assert_eq!(SeriesPlace::new(ID, "Mix", Some(" #7 ")).unwrap().number.as_deref(), Some("7"));
        assert_eq!(SeriesPlace::new(ID, "  ", None), None);
        assert_eq!(SeriesPlace::new("7", "Mix", None), None);
        assert_eq!(SeriesPlace::parse("Mix"), None);
    }

    #[test]
    fn numbers_go_by_what_they_count() {
        let mut all = [None, Some("10"), Some("Vol. 2"), Some("bonus"), Some("2.5"), Some("1")];
        all.sort_by_key(|n| number_key(*n));
        assert_eq!(
            all,
            [Some("1"), Some("Vol. 2"), Some("2.5"), Some("10"), None, Some("bonus")],
            "those without a number stay as they were"
        );
    }
}
