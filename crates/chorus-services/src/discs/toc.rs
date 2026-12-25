//! What a disc says of itself: where its songs begin. MusicBrainz knows discs by exactly that.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chorus_domain::time::DurationMs;
use chorus_wire::discs::DiscContents;
use sha1::{Digest, Sha1};

const SECTORS_A_SECOND: u64 = 75;
/// MusicBrainz counts from the disc's edge, two seconds before the first song.
const LEAD_IN: u32 = 150;
/// Between the songs of a disc and the files that follow them.
const GAP: u32 = 11_400;
/// No disc holds more: a hundred minutes.
const MOST: u32 = 100 * 60 * 75;

/// The songs of a disc, without the files that may follow them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Toc {
    first: u32,
    starts: Vec<u32>,
    end: u32,
    /// The numbers of the tracks that are files.
    files: Vec<u32>,
}

impl Toc {
    /// `None`: no disc is like that, or it has no songs.
    pub(super) fn read(d: &DiscContents) -> Option<Self> {
        let last_song = d.tracks.iter().rposition(|t| t.audio)?;
        let end = d.tracks.get(last_song + 1).map_or(Some(d.end), |files| files.start.checked_sub(GAP))?;
        let tracks = &d.tracks[..=last_song];
        let starts: Vec<u32> = tracks.iter().map(|t| t.start).collect();
        let last = d.first.checked_add(u32::try_from(tracks.len()).ok()?)?.checked_sub(1)?;
        let in_order = starts.windows(2).all(|w| w[0] < w[1]) && starts.last().is_some_and(|s| *s < end);
        let numbered = (d.first..=last).zip(tracks);
        let files = numbered.filter(|(_, t)| !t.audio).map(|(n, _)| n).collect();
        let is_disc = d.first >= 1 && last <= 99 && in_order && end <= MOST;
        is_disc.then_some(Self { first: d.first, starts, end, files })
    }

    fn last(&self) -> u32 {
        self.first + u32::try_from(self.starts.len()).unwrap_or(1) - 1
    }

    /// Its songs and how long they are.
    pub(super) fn songs(&self) -> Vec<(u32, DurationMs)> {
        let ms = |sectors: u32| DurationMs(u64::from(sectors) * 1000 / SECTORS_A_SECOND);
        self.sectors().map(|(n, sectors)| (n, ms(sectors))).collect()
    }

    /// Its songs and how many sectors each has.
    pub(super) fn sectors(&self) -> impl Iterator<Item = (u32, u32)> {
        let ends = self.starts.iter().skip(1).chain([&self.end]);
        let all = (self.first..).zip(self.starts.iter().zip(ends));
        all.filter(|(n, _)| !self.files.contains(n)).map(|(n, (from, to))| (n, to - from))
    }

    /// MusicBrainz's disc id: <https://musicbrainz.org/doc/Disc_ID_Calculation>.
    pub(super) fn id(&self) -> String {
        let mut said = vec![format!("{:02X}{:02X}{:08X}", self.first, self.last(), self.end + LEAD_IN)];
        said.extend((1..=99_u32).map(|n| {
            let start = n.checked_sub(self.first).and_then(|i| self.starts.get(i as usize));
            format!("{:08X}", start.map_or(0, |s| s + LEAD_IN))
        }));
        STANDARD.encode(Sha1::digest(said.concat())).replace('+', ".").replace('/', "_").replace('=', "-")
    }

    /// Where a person can tell MusicBrainz which album it is.
    pub(super) fn link(&self) -> String {
        let edges = [self.end].into_iter().chain(self.starts.iter().copied()).map(|s| s + LEAD_IN);
        let toc: Vec<String> = [self.first, self.last()].into_iter().chain(edges).map(|n| n.to_string()).collect();
        let (toc, tracks, id) = (toc.join("+"), self.starts.len(), self.id());
        format!("https://musicbrainz.org/cdtoc/attach?toc={toc}&tracks={tracks}&id={id}")
    }
}

#[cfg(test)]
mod tests {
    use chorus_wire::discs::DiscContentsTrack;

    use super::*;

    fn disc(starts: &[(u32, bool)], end: u32) -> DiscContents {
        let tracks = starts.iter().map(|(start, audio)| DiscContentsTrack { start: *start, audio: *audio }).collect();
        DiscContents { first: 1, tracks, end }
    }

    /// The example of MusicBrainz's own page on disc ids.
    #[test]
    fn a_disc_has_the_id_musicbrainz_gives_it() {
        let starts = [150, 15363, 32314, 46592, 63414, 80489].map(|s| (s - 150, true));
        let toc = Toc::read(&disc(&starts, 95462 - 150)).unwrap();
        assert_eq!(toc.id(), "49HHV7Eb8UKF3aQiNmu1GR8vKTY-");
        assert!(toc.link().contains("toc=1+6+95462+150+15363+"), "{}", toc.link());
        assert_eq!(toc.songs()[0], (1, DurationMs(202_840)));
    }

    #[test]
    fn files_after_the_songs_are_no_part_of_it() {
        let with_files = Toc::read(&disc(&[(0, true), (20_000, true), (60_000, false)], 90_000)).unwrap();
        let without = Toc::read(&disc(&[(0, true), (20_000, true)], 60_000 - GAP)).unwrap();
        assert_eq!(with_files, without);
    }

    #[test]
    fn a_file_before_the_songs_is_no_song() {
        let toc = Toc::read(&disc(&[(0, false), (20_000, true)], 40_000)).unwrap();
        assert_eq!(toc.songs().iter().map(|s| s.0).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn what_no_disc_can_be_is_refused() {
        for d in [
            disc(&[], 100),
            disc(&[(0, false)], 100),
            disc(&[(50, true), (50, true)], 100),
            disc(&[(0, true)], MOST + 1),
            disc(&[(0, true), (900, false)], 2000),
            DiscContents { first: u32::MAX, ..disc(&[(0, true), (5, true)], 100) },
            DiscContents { first: 0, ..disc(&[(0, true)], 100) },
        ] {
            assert_eq!(Toc::read(&d), None, "{d:?}");
        }
    }
}
