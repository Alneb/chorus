//! The songs of a person's own files on their device (docs/design/DEVICE-FILES.md). They get tracks as the songs of a CD
//! in a computer's drive do ([`chorus_store::DiscSong`]), so that they queue, count as plays and have words like any
//! song; only the device with the file plays them, and no list of the library shows them.

use chorus_domain::entity::Track;
use chorus_domain::id::Id;
use chorus_domain::path::LibPath;
use chorus_domain::time::DurationMs;
use chorus_store::{DiscSong, StoreError};
use chorus_wire::own_songs::OwnSong;
use lofty::tag::{ItemKey, Tag, TagType};

use crate::error::Result;

/// Songs placed in one write: what other people save waits for it.
const AT_ONCE: usize = 10;

crate::services::area!(
    /// Songs that only one person's device plays.
    OwnSongTracks,
    own_songs
);

impl OwnSongTracks<'_> {
    /// Their tracks, in the order asked; `None` for one without a title or an artist. The same names have the same
    /// track, whoever asks and from whichever device.
    pub async fn tracks(&self, songs: &[OwnSong]) -> Result<Vec<Option<Id<Track>>>> {
        let nowhere = LibPath::existing("Own/song.flac").map_err(|e| StoreError::Refused(e.to_string()))?;
        let mut out = Vec::with_capacity(songs.len());
        for some in songs.chunks(AT_ONCE) {
            let named: Vec<Option<(String, DiscSong)>> = some
                .iter()
                .map(|s| {
                    is_named(s).then(|| {
                        let tags = crate::scanner::facts_from_tag(Some(&tag(s)), &nowhere);
                        (place(s), DiscSong { track: 1, length: DurationMs(s.duration_ms), tags })
                    })
                })
                .collect();
            crate::services::write(self.store, async |tx| {
                for (place, song) in named.iter().flatten() {
                    tx.place_disc(place, std::slice::from_ref(song)).await?;
                }
                Ok(())
            })
            .await?;
            for song in &named {
                out.push(match song {
                    Some((place, _)) => self.store.disc_songs(place).await?.songs.first().map(|(_, track)| *track),
                    None => None,
                });
            }
        }
        Ok(out)
    }
}

fn is_named(s: &OwnSong) -> bool {
    !s.title.trim().is_empty() && !s.artist.trim().is_empty()
}

/// Where the song lies, in place of a disc's id: by its names and its length in whole seconds, never by its path, which
/// is nobody's business here.
fn place(s: &OwnSong) -> String {
    let mut h = blake3::Hasher::new();
    for part in [&s.title, &s.artist, &s.album, &s.album_artist] {
        h.update(part.trim().to_lowercase().as_bytes());
        h.update(&[0]);
    }
    for n in [s.disc.map_or(0, u64::from), s.number.map_or(0, u64::from), s.duration_ms / 1000] {
        h.update(&n.to_le_bytes());
    }
    format!("own-{}", h.finalize().to_hex())
}

fn tag(s: &OwnSong) -> Tag {
    let mut tag = Tag::new(TagType::VorbisComments);
    let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
    let facts = [
        (ItemKey::TrackTitle, s.title.clone()),
        (ItemKey::TrackArtist, s.artist.clone()),
        (ItemKey::AlbumTitle, if s.album.trim().is_empty() { s.title.clone() } else { s.album.clone() }),
        (ItemKey::AlbumArtist, s.album_artist.clone()),
        (ItemKey::TrackNumber, number(s.number)),
        (ItemKey::DiscNumber, number(s.disc)),
        (ItemKey::RecordingDate, s.year.map(|y| y.to_string()).unwrap_or_default()),
    ];
    for (key, value) in facts {
        if !value.trim().is_empty() {
            tag.insert_text(key, value);
        }
    }
    tag
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_store::RowSource;
    use chorus_store::testutil::{add_file, file, store};

    use super::*;
    use crate::Services;

    fn song(title: &str, artist: &str) -> OwnSong {
        OwnSong {
            title: title.into(),
            artist: artist.into(),
            album: "First Light".into(),
            duration_ms: 200_400,
            ..OwnSong::default()
        }
    }

    #[tokio::test]
    async fn ones_own_songs_keep_their_tracks_and_stay_out_of_the_lists() {
        let (store, _dir) = store().await;
        add_file(&store, &file("Sync/a.flac", "Archangel", 1, Codec::Flac)).await;
        let own = Services::new(&store).own_songs();
        let asked = [song("Harbour", "Ana"), song("", "Ana"), song("Noon", "Ana"), song("Noon", "")];
        let first = own.tracks(&asked).await.unwrap();
        assert_eq!(first.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false, true, false]);
        assert_ne!(first[0], first[2]);
        assert_eq!(own.tracks(&asked).await.unwrap(), first, "asked again, from another device");

        let row = store.track(first[0].unwrap()).await.unwrap().unwrap();
        assert_eq!((row.title.as_str(), row.artist.as_str(), row.source), ("Harbour", "Ana", RowSource::Disc));
        assert!(store.album_tracks(row.album_id).await.unwrap().is_empty(), "nobody else sees them");
    }
}
