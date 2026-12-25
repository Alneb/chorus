//! `AccurateRip`'s two checksums of a song's samples: the same disc read well gives the same numbers in every drive.

/// Samples of both channels in a sector.
const SECTOR: u64 = 588;
/// What drives can't be trusted to read, at the disc's very beginning and end.
const EDGE: u64 = 5 * SECTOR;

/// Where a song stands on its disc: the disc's edges aren't counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Place {
    pub first: bool,
    pub last: bool,
}

/// The older and the newer checksum; people's databases hold either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Checksums {
    pub v1: u32,
    pub v2: u32,
}

impl Checksums {
    /// Of a song's raw sound: 16 bits, two channels, the low byte first.
    #[cfg(test)]
    pub(super) fn of(sound: &[u8], place: Place) -> Self {
        let mut sums = Summing::new((sound.len() / 4) as u64, place);
        sums.hear(sound);
        sums.end()
    }
}

/// The checksums of a song that is read piece by piece.
#[derive(Debug, Clone)]
pub(super) struct Summing {
    from: u64,
    to: u64,
    at: u64,
    low: u32,
    high: u32,
}

impl Summing {
    pub(super) fn new(samples: u64, place: Place) -> Self {
        let from = if place.first { EDGE } else { 1 };
        Self { from, to: samples.saturating_sub(if place.last { EDGE } else { 0 }), at: 0, low: 0, high: 0 }
    }

    /// The next samples, whole ones.
    pub(super) fn hear(&mut self, sound: &[u8]) {
        for sample in sound.as_chunks::<4>().0 {
            self.at += 1;
            if (self.from..=self.to).contains(&self.at) {
                let weighed = (u64::from(u32::from_le_bytes(*sample)) * self.at).to_le_bytes();
                let &[low, high] = weighed.as_chunks::<4>().0 else { continue };
                self.low = self.low.wrapping_add(u32::from_le_bytes(low));
                self.high = self.high.wrapping_add(u32::from_le_bytes(high));
            }
        }
    }

    pub(super) fn end(&self) -> Checksums {
        Checksums { v1: self.low, v2: self.low.wrapping_add(self.high) }
    }
}

/// The sector whose sum `AccurateRip` keeps by itself, to find out how far off a drive reads.
pub(super) const TELLING: u32 = 450;

/// The sum of one sector's samples.
pub(super) fn of_sector(sound: &[u8]) -> u32 {
    let samples = sound.as_chunks::<4>().0.iter().take(588);
    (1_u32..).zip(samples).fold(0, |all, (at, s)| all.wrapping_add(u32::from_le_bytes(*s).wrapping_mul(at)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(samples: &[u32]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[test]
    fn every_sample_counts_by_its_place() {
        assert_eq!(Checksums::of(&sound(&[1, 2, 3]), Place::default()), Checksums { v1: 14, v2: 14 });
        // What overflows is lost in the old one and added in the new one.
        let loud = Checksums::of(&sound(&[0, u32::MAX]), Place::default());
        assert_eq!(loud, Checksums { v1: u32::MAX - 1, v2: u32::MAX });
    }

    #[test]
    fn the_edges_of_the_disc_do_not_count() {
        let ones = sound(&vec![1; 10_000]);
        let sum = |from: u32, to: u32| (from..=to).sum::<u32>();
        assert_eq!(Checksums::of(&ones, Place { first: true, last: false }).v1, sum(2940, 10_000));
        assert_eq!(Checksums::of(&ones, Place { first: false, last: true }).v1, sum(1, 7060));
        assert_eq!(Checksums::of(&sound(&[7; 9]), Place { first: true, last: true }).v1, 0);
    }
}
