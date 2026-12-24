//! Where a play came from, and how the plays of each origin went (docs/design/SCROBBLES.md, "Where a play came
//! from"). It measures; nothing here chooses music.

use crate::radio::{Known, Went};

/// What put a song on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayOrigin {
    /// One song, picked by somebody: played by itself, or queued.
    Hand,
    /// An album, a playlist or another list, in its order.
    List,
    /// A list, the library or a mix, in a shuffled order.
    Shuffle,
    Radio(RadioSpot),
    /// A song of the day's songs to try.
    Suggestion,
}

/// A radio's song, as the radio placed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadioSpot {
    pub known: Known,
    /// Which one of the run it is, from 1.
    pub place: u32,
    /// How far the radio went then, 0 to 100.
    pub wander: u8,
}

impl PlayOrigin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hand => "hand",
            Self::List => "list",
            Self::Shuffle => "shuffle",
            Self::Radio(_) => "radio",
            Self::Suggestion => "suggestion",
        }
    }

    /// Back from what was stored; `spot` is there only for a radio's song.
    pub fn parse(s: &str, spot: Option<RadioSpot>) -> Option<Self> {
        Some(match s {
            "hand" => Self::Hand,
            "list" => Self::List,
            "shuffle" => Self::Shuffle,
            "radio" => Self::Radio(spot?),
            "suggestion" => Self::Suggestion,
            _ => return None,
        })
    }
}

impl RadioSpot {
    /// Its place in a table: a run begins slowly, so its first songs stand apart.
    pub const fn stretch(self) -> &'static str {
        match self.place {
            0..=1 => "1",
            2..=5 => "2-5",
            6..=10 => "6-10",
            11..=20 => "11-20",
            _ => "21 and on",
        }
    }

    /// The control in a table, by quarters.
    pub const fn freedom(self) -> &'static str {
        match self.wander {
            0..=24 => "0-24",
            25..=49 => "25-49",
            50..=74 => "50-74",
            _ => "75-100",
        }
    }
}

/// How many plays, and how they went by the radio's own thresholds ([`Went::of`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlayTally {
    pub plays: u32,
    /// Those that say something: not stopped with the app, not still playing.
    pub judged: u32,
    /// Heard to the end, or nearly.
    pub heard: u32,
    /// Left early.
    pub early: u32,
}

impl PlayTally {
    pub fn add(&mut self, went: Went) {
        self.plays += 1;
        self.judged += u32::from(went != Went::Open);
        self.heard += u32::from(matches!(went, Went::Heard | Went::Loved));
        self.early += u32::from(went == Went::Skipped);
    }

    /// `part` of the judged plays, and how far off it may be (19 of 20 times), both in percent. A handful of plays has
    /// a wide margin even when all of them went one way (Agresti and Coull).
    pub fn share(&self, part: u32) -> Option<(f64, f64)> {
        let n = f64::from(self.judged);
        if self.judged == 0 {
            return None;
        }
        let p = (f64::from(part) + 2.0) / (n + 4.0);
        Some((100.0 * f64::from(part) / n, 196.0 * (p * (1.0 - p) / (n + 4.0)).sqrt()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tally_leaves_out_what_says_nothing_and_knows_how_sure_it_is() {
        let mut t = PlayTally::default();
        assert_eq!(t.share(0), None);
        for went in [Went::Heard, Went::Heard, Went::Left, Went::Skipped, Went::Open] {
            t.add(went);
        }
        assert_eq!(t, PlayTally { plays: 5, judged: 4, heard: 2, early: 1 });
        let (share, margin) = t.share(t.heard).unwrap();
        assert!((share - 50.0).abs() < 0.01 && margin > 30.0, "{share} {margin}");
        let many = PlayTally { plays: 400, judged: 400, heard: 200, early: 0 };
        assert!((many.share(200).unwrap().1 - 4.9).abs() < 0.1);
        assert!(many.share(0).unwrap().1 > 0.0);
    }

    #[test]
    fn an_origin_reads_back_and_a_radio_song_needs_its_place() {
        let spot = RadioSpot { known: Known::New, place: 6, wander: 25 };
        for o in
            [PlayOrigin::Hand, PlayOrigin::List, PlayOrigin::Shuffle, PlayOrigin::Radio(spot), PlayOrigin::Suggestion]
        {
            assert_eq!(PlayOrigin::parse(o.as_str(), Some(spot)), Some(o));
        }
        assert_eq!(PlayOrigin::parse("radio", None), None);
        assert_eq!((spot.stretch(), spot.freedom()), ("6-10", "25-49"));
    }
}
