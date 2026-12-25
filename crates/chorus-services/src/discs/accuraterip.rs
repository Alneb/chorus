//! What other people's copies of the same disc came to, by `AccurateRip`.

use chorus_wire::discs::DiscContents;

use super::checksum::Checksums;

/// It counts from the first song, the older CDDB number in it from the disc's edge.
const LEAD_IN: u32 = 150;
const SECTORS_A_SECOND: u32 = 75;

/// A disc as `AccurateRip` numbers it: by where its songs begin and the disc ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Disc {
    songs: u8,
    sum: u32,
    weighed: u32,
    cddb: u32,
}

/// One song in other people's copies: a checksum, and how many of them came to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Theirs {
    pub copies: u8,
    pub checksum: u32,
    /// The sum of its 450th sector alone.
    pub of_sector: u32,
}

impl Disc {
    /// `None`: a disc without songs, or with more tracks than there can be.
    pub(super) fn of(d: &DiscContents) -> Option<Self> {
        let songs: Vec<u32> = d.tracks.iter().filter(|t| t.audio).map(|t| t.start).collect();
        let (count, tracks) = (u8::try_from(songs.len()).ok()?, u32::try_from(d.tracks.len()).ok()?);
        if count == 0 || tracks > 99 {
            return None;
        }
        let edges = || songs.iter().copied().chain([d.end]);
        let sum = edges().fold(0, u32::wrapping_add);
        let weighed = (1..).zip(edges()).fold(0_u32, |all, (n, at)| all.wrapping_add(at.max(1).wrapping_mul(n)));
        Some(Self { songs: count, sum, weighed, cddb: cddb(d, tracks) })
    }

    /// Where the answer about it is, below `AccurateRip`'s address. No such page: nobody has sent in a copy.
    pub(super) fn address(&self) -> String {
        let Self { songs, sum, weighed, cddb } = self;
        let [a, b, c] = [0, 4, 8].map(|bits| (sum >> bits) & 0xF);
        format!("{a:x}/{b:x}/{c:x}/dBAR-{songs:03}-{sum:08x}-{weighed:08x}-{cddb:08x}.bin")
    }

    /// The answer, by song: one checksum for each pressing of the disc. What isn't about this disc is left out.
    pub(super) fn read(&self, answer: &[u8]) -> Vec<Vec<Theirs>> {
        let songs = usize::from(self.songs);
        let head = self.head();
        let mut all = vec![Vec::new(); songs];
        for pressing in answer.chunks_exact(head.len() + songs * 9) {
            let Some(rest) = pressing.strip_prefix(&head) else { continue };
            for (song, said) in all.iter_mut().zip(rest.as_chunks::<9>().0) {
                let [copies, numbers @ ..] = said;
                let &[checksum, of_sector] = numbers.as_chunks::<4>().0 else { continue };
                let checksum = u32::from_le_bytes(checksum);
                if *copies > 0 && checksum != 0 {
                    song.push(Theirs { copies: *copies, checksum, of_sector: u32::from_le_bytes(of_sector) });
                }
            }
        }
        all
    }

    /// An answer with one pressing, by the checksums of its songs and of their 450th sectors.
    #[cfg(test)]
    pub(super) fn answer(&self, songs: &[(u32, u32)]) -> Vec<u8> {
        let song = |(all, of_sector): &(u32, u32)| [&[7][..], &all.to_le_bytes(), &of_sector.to_le_bytes()].concat();
        let songs: Vec<u8> = songs.iter().flat_map(song).collect();
        [&self.head()[..], &songs].concat()
    }

    /// How every pressing in the answer begins.
    fn head(&self) -> [u8; 13] {
        let mut head = [self.songs; 13];
        for (to, number) in head[1..].as_chunks_mut::<4>().0.iter_mut().zip([self.sum, self.weighed, self.cddb]) {
            *to = number.to_le_bytes();
        }
        head
    }
}

/// How many other copies came to the same as ours.
pub(super) fn agreeing(ours: Checksums, theirs: &[Theirs]) -> u32 {
    let same = theirs.iter().filter(|t| t.checksum == ours.v1 || t.checksum == ours.v2);
    same.map(|t| u32::from(t.copies)).sum()
}

/// The number CDDB gave a disc, its files counted as well.
fn cddb(d: &DiscContents, tracks: u32) -> u32 {
    let second = |sector: u32| (sector.saturating_add(LEAD_IN)) / SECTORS_A_SECOND;
    let digits = |mut n: u32| {
        let mut sum = 0;
        while n > 0 {
            sum += n % 10;
            n /= 10;
        }
        sum
    };
    let sum: u32 = d.tracks.iter().map(|t| digits(second(t.start))).sum();
    let long = second(d.end).saturating_sub(d.tracks.first().map_or(0, |t| second(t.start)));
    ((sum % 255) << 24) | ((long & 0xFFFF) << 8) | tracks
}

#[cfg(test)]
mod tests {
    use chorus_wire::discs::DiscContentsTrack;

    use super::*;

    fn disc(starts: &[u32], end: u32) -> DiscContents {
        let tracks = starts.iter().map(|s| DiscContentsTrack { start: s - LEAD_IN, audio: true }).collect();
        DiscContents { first: 1, tracks, end: end - LEAD_IN }
    }

    fn four() -> Disc {
        Disc::of(&disc(&[0x96, 0x2D2B, 0x6256, 0xB327], 0xD84A)).unwrap()
    }

    #[test]
    fn a_disc_has_the_address_accuraterip_gives_it() {
        assert_eq!(four().address(), "a/9/8/dBAR-004-0002189a-00087f33-1f02e004.bin");
        let starts = [
            0x96, 0x3B5D, 0x78E3, 0xB441, 0xEC83, 0x134F4, 0x17225, 0x1A801, 0x1EA5C, 0x23B5B, 0x27CEF, 0x2B58B,
            0x2F974,
        ];
        let mut with_files = disc(&starts, 0x514C8);
        with_files.tracks.push(DiscContentsTrack { start: 0x35D56 - LEAD_IN, audio: false });
        let address = Disc::of(&with_files).unwrap().address();
        assert!(address.ends_with("/dBAR-013-001802ed-00f8ee31-b611560e.bin"), "{address}");
    }

    #[test]
    fn every_pressing_says_its_checksums() {
        let disc = four();
        let pressing = |copies: u8, checksum: u32| {
            let song = [&[copies][..], &checksum.to_le_bytes(), &[9; 4]].concat();
            [&disc.head()[..], &song.repeat(4)].concat()
        };
        let mut answer = [pressing(200, 7), pressing(100, 8), pressing(3, 5), pressing(0, 6)].concat();
        let said = disc.read(&answer);
        assert_eq!(said.len(), 4);
        assert_eq!(said[3].iter().map(|t| (t.copies, t.checksum)).collect::<Vec<_>>(), [(200, 7), (100, 8), (3, 5)]);
        // Both checksums of a good copy may be there, from older and newer programs.
        assert_eq!(agreeing(Checksums { v1: 7, v2: 8 }, &said[0]), 300);
        assert_eq!(agreeing(Checksums { v1: 1, v2: 2 }, &said[0]), 0);
        // Another disc's answer says nothing of this one.
        answer[1] ^= 1;
        assert_eq!(agreeing(Checksums { v1: 7, v2: 0 }, &disc.read(&answer)[0]), 0);
        assert_eq!(disc.read(b"<html>"), vec![Vec::new(); 4]);
    }

    #[test]
    fn a_disc_without_songs_has_no_number() {
        assert_eq!(Disc::of(&DiscContents { first: 1, tracks: Vec::new(), end: 100 }), None);
    }
}
