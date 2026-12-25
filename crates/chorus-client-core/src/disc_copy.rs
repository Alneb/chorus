//! Copying the audio CD in this computer's drive into the library [G-485]. Here it is only read and sent, song by
//! song; the server judges what it gets and asks for another reading where it isn't sure.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use chorus_wire::discs::{DiscContents, DiscCopyIn, DiscSongHeard, DiscSongState, MARGIN, SECTOR};

use crate::api::{Api, Failure};
use crate::audio::disc::{DiscSong, LOST, PIECE, Sectors};

/// Sectors sent at once: under the 2 MB a request may have.
const SENT: u32 = 30 * PIECE - 10;
/// How often a drive that plays is asked whether it is free.
const BUSY: Duration = Duration::from_millis(500);

/// How far the copy is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct Progress {
    /// Songs that are copied, of how many.
    pub done: usize,
    pub songs: usize,
    /// Of the whole disc.
    pub percent: u8,
    /// A song plays from the disc: the copy goes on after it.
    pub waits: bool,
}

/// How the copy went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct Copied {
    pub songs: usize,
    /// Those that are exactly as in other people's copies.
    pub verified: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    #[error(transparent)]
    Server(#[from] Failure),
    #[error("the CD can't be read: {0}")]
    Drive(#[from] io::Error),
}

/// Copy the disc: `songs` are its songs by number, `drive` is its drive's model. Dropped, it stops.
pub async fn copy(
    api: &Api,
    contents: &DiscContents,
    songs: &[(u32, DiscSong)],
    drive: &str,
    mut tell: impl FnMut(Progress),
) -> Result<Copied, CopyError> {
    let copy = api.copy_disc(&DiscCopyIn { disc: contents.clone(), drive: drive.to_owned() }).await?.id;
    let all: u64 = songs.iter().map(|(_, s)| u64::from(s.sectors)).sum();
    let (mut before, mut verified) = (0_u64, 0);
    for (done, (number, song)) in songs.iter().enumerate() {
        let mut show = |at: u32, waits| {
            let percent = (before + u64::from(at.min(song.sectors))) * 100 / all.max(1);
            let percent = u8::try_from(percent).unwrap_or(100);
            tell(Progress { done, songs: songs.len(), percent, waits });
        };
        while !send(api, copy, *number, song, contents.end, &mut show, &mut verified).await? {}
        before += u64::from(song.sectors);
    }
    Ok(Copied { songs: songs.len(), verified })
}

/// Read a song once and send it. Whether the server is content with it.
async fn send(
    api: &Api,
    copy: i64,
    number: u32,
    song: &DiscSong,
    end: u32,
    show: &mut impl FnMut(u32, bool),
    verified: &mut usize,
) -> Result<bool, CopyError> {
    let whole = song.sectors + 2 * MARGIN;
    let (mut from, mut lost) = (0, 0);
    while from < whole {
        while !song.disc.is_idle() {
            show(from, true);
            tokio::time::sleep(BUSY).await;
        }
        show(from, false);
        let (count, of) = (SENT.min(whole - from), song.clone());
        let read = tokio::task::spawn_blocking(move || piece(&of, end, from, count, lost)).await;
        let piece = read.map_err(io::Error::other)??;
        lost = piece.lost;
        let heard = api.copy_disc_song(copy, number, from, piece.errors, piece.sound).await?;
        match heard {
            DiscSongHeard { state: DiscSongState::More, .. } => from += count,
            DiscSongHeard { state: DiscSongState::Again, .. } => return Ok(false),
            DiscSongHeard { state: DiscSongState::Done, verified: is, .. } => {
                *verified += usize::from(is);
                return Ok(true);
            }
        }
    }
    // It has the whole song and wants more of it: nothing this version knows.
    Err(Failure::Unknown("a song that doesn't end".into()).into())
}

#[derive(Debug)]
struct Piece {
    sound: Vec<u8>,
    /// Sectors that are silent because they can't be read, and how many of them stand at its end in a row.
    errors: u32,
    lost: u32,
}

/// The sectors from `from` on, counted from the margin before the song. What lies outside the disc is silent.
fn piece(song: &DiscSong, end: u32, from: u32, count: u32, lost: u32) -> io::Result<Piece> {
    let mut piece = Piece { sound: Vec::with_capacity(count as usize * SECTOR), errors: 0, lost };
    let mut at = from;
    while at < from + count {
        // Whole pieces lie on the disc: the edges go one by one.
        let on_disc = (song.from + at).checked_sub(MARGIN).filter(|s| *s < end);
        let many = PIECE.min(from + count - at);
        match on_disc {
            None => {
                piece.sound.extend([0; SECTOR]);
                at += 1;
            }
            Some(sector) if sector + many <= end => {
                read_well(song.disc.as_ref(), sector, many, &mut piece)?;
                at += many;
            }
            Some(sector) => {
                read_well(song.disc.as_ref(), sector, 1, &mut piece)?;
                at += 1;
            }
        }
    }
    Ok(piece)
}

fn read_well(disc: &dyn Sectors, from: u32, count: u32, piece: &mut Piece) -> io::Result<()> {
    if let Ok(sound) = disc.read_well(from, count) {
        piece.lost = 0;
        piece.sound.extend(sound);
        return Ok(());
    }
    for sector in from..from + count {
        match disc.read_well(sector, 1) {
            Ok(sound) => {
                piece.lost = 0;
                piece.sound.extend(sound);
            }
            Err(e) => {
                (piece.lost, piece.errors) = (piece.lost + 1, piece.errors + 1);
                // That is no scratch: the disc is out, or ruined.
                if piece.lost >= LOST {
                    return Err(e);
                }
                piece.sound.extend([0; SECTOR]);
            }
        }
    }
    Ok(())
}

/// The songs of a disc that `sectors` reads, by number.
pub fn songs_of(contents: &DiscContents, sectors: &Arc<dyn Sectors>) -> Vec<(u32, DiscSong)> {
    /// Between the songs of a disc and the files that follow them, in sectors.
    const GAP: u32 = 11_400;
    let song = |(at, number): (usize, u32)| {
        let track = contents.tracks.get(at).filter(|t| t.audio)?;
        let end = match contents.tracks.get(at + 1) {
            Some(files) if !files.audio => files.start.checked_sub(GAP)?,
            Some(next) => next.start,
            None => contents.end,
        };
        let sectors_of = end.checked_sub(track.start).filter(|n| *n > 0)?;
        Some((number, DiscSong { disc: sectors.clone(), from: track.start, sectors: sectors_of }))
    };
    (0..contents.tracks.len()).zip(contents.first..).filter_map(song).collect()
}

#[cfg(test)]
mod tests {
    use chorus_wire::discs::DiscContentsTrack;

    use super::*;

    /// A disc whose sectors are made of their numbers, with one that can't be read.
    #[derive(Debug)]
    struct Numbers(Option<u32>);

    impl Sectors for Numbers {
        fn read(&self, from: u32, count: u32) -> io::Result<Vec<u8>> {
            if self.0.is_some_and(|bad| (from..from + count).contains(&bad)) {
                return Err(io::Error::other("a scratch"));
            }
            Ok((from..from + count).flat_map(|n| [u8::try_from(n % 251 + 1).unwrap(); SECTOR]).collect())
        }
    }

    fn sectors(sound: &[u8]) -> Vec<u8> {
        sound.chunks(SECTOR).map(|s| s[0]).collect()
    }

    fn song(bad: Option<u32>, from: u32, count: u32) -> DiscSong {
        DiscSong { disc: Arc::new(Numbers(bad)), from, sectors: count }
    }

    #[test]
    fn a_song_is_read_with_its_margins_and_silence_outside_the_disc() {
        let first = piece(&song(None, 0, 3), 20, 0, 13, 0).unwrap();
        assert_eq!(sectors(&first.sound), [0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        let last = piece(&song(None, 17, 3), 20, 0, 13, 0).unwrap();
        assert_eq!(sectors(&last.sound), [13, 14, 15, 16, 17, 18, 19, 20, 0, 0, 0, 0, 0]);
        let rest = piece(&song(None, 17, 3), 20, 6, 4, 0).unwrap();
        assert_eq!((sectors(&rest.sound), rest.errors), (vec![19, 20, 0, 0], 0));
    }

    #[test]
    fn a_sector_that_cannot_be_read_is_silent_and_counted() {
        let read = piece(&song(Some(12), 10, 5), 100, 5, 5, 0).unwrap();
        assert_eq!((sectors(&read.sound), read.errors, read.lost), (vec![11, 12, 0, 14, 15], 1, 0));
        assert!(piece(&song(Some(12), 10, 5), 100, 7, 1, LOST - 1).is_err(), "the disc is out");
    }

    #[test]
    fn a_song_ends_where_the_next_begins_and_files_are_no_songs() {
        let track = |start, audio| DiscContentsTrack { start, audio };
        let tracks = vec![track(0, true), track(20_000, true), track(60_000, false)];
        let disc: Arc<dyn Sectors> = Arc::new(Numbers(None));
        let songs = songs_of(&DiscContents { first: 1, tracks, end: 90_000 }, &disc);
        let places: Vec<_> = songs.iter().map(|(n, s)| (*n, s.from, s.sectors)).collect();
        assert_eq!(places, [(1, 0, 20_000), (2, 20_000, 60_000 - 11_400 - 20_000)]);
    }
}
