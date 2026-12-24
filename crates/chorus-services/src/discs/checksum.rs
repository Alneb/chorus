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
    pub(super) fn of(sound: &[u8], place: Place) -> Self {
        let (samples, _) = sound.as_chunks::<4>();
        let from = if place.first { EDGE } else { 1 };
        let to = (samples.len() as u64).saturating_sub(if place.last { EDGE } else { 0 });
        let (mut low, mut high) = (0_u32, 0_u32);
        for (at, sample) in (1_u64..).zip(samples) {
            if (from..=to).contains(&at) {
                let [a, b, c, d, e, f, g, h] = (u64::from(u32::from_le_bytes(*sample)) * at).to_le_bytes();
                low = low.wrapping_add(u32::from_le_bytes([a, b, c, d]));
                high = high.wrapping_add(u32::from_le_bytes([e, f, g, h]));
            }
        }
        Self { v1: low, v2: low.wrapping_add(high) }
    }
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
