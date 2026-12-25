//! What a release is beyond its title: when it came out, what kind of album it is, and its media.
//!
//! The vocabularies follow MusicBrainz, so a MusicBrainz match (M4)
//! fills the same columns the tags do. Parsing is lenient on purpose: tags spell these every
//! which way ("Album; Compilation", "12\" Vinyl", "Digital Media"), and an unknown spelling is
//! `None` (or `Other`), never an error that drops the file.

/// A date as precise as the source knows it: "2007", "2007-10" or "2007-10-29".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartialDate {
    year: u16,
    month: Option<u8>,
    /// Only with a month.
    day: Option<u8>,
}

impl PartialDate {
    /// A year-only date; `None` outside 1000–9999 (the schema's range).
    pub fn year_only(year: i32) -> Option<Self> {
        Self::new(year, None, None)
    }

    /// `None` when a part is out of range or a day comes without a month.
    pub fn new(year: i32, month: Option<u8>, day: Option<u8>) -> Option<Self> {
        let year = u16::try_from(year).ok().filter(|y| (1000..=9999).contains(y))?;
        if month.is_some_and(|m| !(1..=12).contains(&m)) || day.is_some_and(|d| !(1..=31).contains(&d)) {
            return None;
        }
        if day.is_some() && month.is_none() {
            return None;
        }
        Some(Self { year, month, day })
    }

    /// From "2007", "2007-10", "2007-10-29", "2007-10-29T00:00:00" or "2007/10/29". A malformed
    /// month or day is dropped, keeping the year ("2007-13" is 2007).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let year: i32 = s.get(..4).filter(|y| y.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
        let rest = &s[4..];
        let part = |r: &str| -> Option<u8> {
            let r = r.strip_prefix(['-', '/', '.'])?;
            let d = r.get(..2).filter(|d| d.bytes().all(|b| b.is_ascii_digit()))?;
            d.parse().ok()
        };
        let month = part(rest);
        let day = month.and_then(|_| part(&rest[3..]));
        Self::new(year, month, day).or_else(|| Self::new(year, month, None)).or_else(|| Self::year_only(year))
    }

    pub const fn year(self) -> i32 {
        self.year as i32
    }

    pub const fn month(self) -> Option<u8> {
        self.month
    }

    pub const fn day(self) -> Option<u8> {
        self.day
    }
}

impl std::fmt::Display for PartialDate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}", self.year)?;
        if let Some(m) = self.month {
            write!(f, "-{m:02}")?;
        }
        if let Some(d) = self.day {
            write!(f, "-{d:02}")?;
        }
        Ok(())
    }
}

crate::wire_enum! {
    /// A release group's main kind (MusicBrainz primary type).
    pub enum PrimaryType {
        Album = "album",
        Single = "single",
        Ep = "ep",
        Broadcast = "broadcast",
        Other = "other",
    }
}

crate::wire_enum! {
    /// What else a release group is (MusicBrainz secondary types; several at once).
    pub enum SecondaryType {
        Compilation = "compilation",
        Soundtrack = "soundtrack",
        Spokenword = "spokenword",
        Interview = "interview",
        Audiobook = "audiobook",
        AudioDrama = "audio_drama",
        Live = "live",
        Remix = "remix",
        DjMix = "dj_mix",
        Mixtape = "mixtape",
        Demo = "demo",
        FieldRecording = "field_recording",
    }
}

crate::wire_enum! {
    /// Whether a release is a regular one (MusicBrainz release status).
    pub enum ReleaseStatus {
        Official = "official",
        Promotion = "promotion",
        Bootleg = "bootleg",
        Pseudo = "pseudo",
        Withdrawn = "withdrawn",
        Expunged = "expunged",
        Cancelled = "cancelled",
    }
}

crate::wire_enum! {
    /// The physical (or not) format of one medium of a release.
    pub enum MediumFormat {
        Cd = "cd",
        Vinyl = "vinyl",
        Digital = "digital",
        Bluray = "bluray",
        Dvd = "dvd",
        Cassette = "cassette",
        Other = "other",
    }
}

/// Lower-case, with spaces, dashes and underscores removed: "DJ-mix", "dj mix" and "DJ_Mix" agree.
fn squash(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, ' ' | '-' | '_')).flat_map(char::to_lowercase).collect()
}

/// A release group's types from the values of a `RELEASETYPE` / `MUSICBRAINZ_ALBUMTYPE` tag:
/// one value per type, or one value separated by ";", "/" or ",". The first primary type wins;
/// unknown words are ignored.
pub fn parse_release_types<S: AsRef<str>>(values: &[S]) -> (Option<PrimaryType>, Vec<SecondaryType>) {
    let mut primary = None;
    let mut secondary = Vec::new();
    for word in values.iter().flat_map(|v| v.as_ref().split([';', '/', ','])) {
        let w = squash(word);
        let p = match w.as_str() {
            "album" | "lp" => Some(PrimaryType::Album),
            "single" => Some(PrimaryType::Single),
            "ep" => Some(PrimaryType::Ep),
            "broadcast" => Some(PrimaryType::Broadcast),
            "other" => Some(PrimaryType::Other),
            _ => None,
        };
        if let Some(p) = p {
            primary.get_or_insert(p);
            continue;
        }
        let s = SecondaryType::ALL.iter().copied().find(|t| squash(t.as_str()) == w);
        if let Some(s) = s.filter(|s| !secondary.contains(s)) {
            secondary.push(s);
        }
    }
    (primary, secondary)
}

/// A medium's format from a `MEDIA` tag ("CD", "12\" Vinyl", "Digital Media", "Blu-ray").
/// `None` for an empty value; `Other` for anything unrecognised.
pub fn parse_medium_format(s: &str) -> Option<MediumFormat> {
    let w = squash(s);
    if w.is_empty() {
        return None;
    }
    let has = |n: &str| w.contains(n);
    Some(if has("bluray") || has("bd") && w.len() <= 3 {
        MediumFormat::Bluray
    } else if has("dvd") {
        MediumFormat::Dvd
    } else if has("vinyl") || has("lp") && w.len() <= 4 {
        MediumFormat::Vinyl
    } else if has("cassette") || w == "tape" {
        MediumFormat::Cassette
    } else if has("digital") || w == "file" || w == "web" {
        MediumFormat::Digital
    } else if has("cd") {
        MediumFormat::Cd
    } else {
        MediumFormat::Other
    })
}

/// Which disc of an album a folder holds: "CD1", "disk-03", "Disc 2 of 3", "Disc 1 - The Beginning". None for
/// an album's or anybody's own ("Disco 2000", "Disc 2 bonus").
pub fn disc_folder(name: &str) -> Option<u32> {
    let name = name.trim().to_lowercase();
    ["cd", "disc", "disk", "disco"].iter().filter_map(|word| name.strip_prefix(word)).find_map(|rest| {
        let number = rest.trim_start_matches([' ', '-', '_', '.']);
        let digits = number.bytes().take_while(u8::is_ascii_digit).count();
        let behind = number[digits..].trim_start();
        let ends =
            behind.is_empty() || behind.starts_with(['-', '–', '—', '_', ':', '(', '[']) || behind.starts_with("of ");
        number[..digits].parse().ok().filter(|n| ends && (1..100).contains(n))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_discs_folder_is_told_from_an_albums() {
        for (folder, disc) in [
            ("CD1", 1),
            ("cd 2", 2),
            ("Disc 03", 3),
            ("disk-1", 1),
            ("Disco 2", 2),
            ("Disc 1 - The Beginning", 1),
            ("CD 2 of 3", 2),
            ("CD2 (Live)", 2),
        ] {
            assert_eq!(disc_folder(folder), Some(disc), "{folder}");
        }
        for other in
            ["Discovery", "CD", "CDs", "Disc", "Disco 2000", "cd1990", "Discs of Tron", "Disc 2 bonus", "Disc 0"]
        {
            assert_eq!(disc_folder(other), None, "{other}");
        }
    }

    #[test]
    fn dates_keep_what_the_source_knows() {
        let d = |s| PartialDate::parse(s).map(|d| d.to_string());
        assert_eq!(d("2007"), Some("2007".into()));
        assert_eq!(d("2007-10"), Some("2007-10".into()));
        assert_eq!(d("2007-10-29T00:00:00"), Some("2007-10-29".into()));
        assert_eq!(d("2007/10/29"), Some("2007-10-29".into()));
        assert_eq!(d("2007-13-01"), Some("2007".into()), "a bad month drops month and day");
        assert_eq!(d("2007-02-45"), Some("2007-02".into()), "a bad day drops only the day");
        assert_eq!(d("0000"), None);
        assert_eq!(d("unknown"), None);
        assert_eq!(d(" 1999 "), Some("1999".into()));
        assert_eq!(PartialDate::new(2000, None, Some(3)), None, "a day needs a month");
    }

    #[test]
    fn release_types_from_every_tag_shape() {
        assert_eq!(parse_release_types(&["album"]), (Some(PrimaryType::Album), vec![]));
        assert_eq!(
            parse_release_types(&["Album; Compilation"]),
            (Some(PrimaryType::Album), vec![SecondaryType::Compilation])
        );
        assert_eq!(
            parse_release_types(&["album", "soundtrack", "live"]),
            (Some(PrimaryType::Album), vec![SecondaryType::Soundtrack, SecondaryType::Live])
        );
        assert_eq!(parse_release_types(&["DJ-mix"]), (None, vec![SecondaryType::DjMix]));
        assert_eq!(parse_release_types(&["EP/Single"]), (Some(PrimaryType::Ep), vec![]));
        assert_eq!(parse_release_types(&["whatever"]), (None, vec![]));
    }

    #[test]
    fn medium_formats_from_media_tags() {
        assert_eq!(parse_medium_format("CD"), Some(MediumFormat::Cd));
        assert_eq!(parse_medium_format("Enhanced CD"), Some(MediumFormat::Cd));
        assert_eq!(parse_medium_format("12\" Vinyl"), Some(MediumFormat::Vinyl));
        assert_eq!(parse_medium_format("Digital Media"), Some(MediumFormat::Digital));
        assert_eq!(parse_medium_format("Blu-ray"), Some(MediumFormat::Bluray));
        assert_eq!(parse_medium_format("DVD-Video"), Some(MediumFormat::Dvd));
        assert_eq!(parse_medium_format("Cassette"), Some(MediumFormat::Cassette));
        assert_eq!(parse_medium_format("Wax cylinder"), Some(MediumFormat::Other));
        assert_eq!(parse_medium_format("  "), None);
    }
}
