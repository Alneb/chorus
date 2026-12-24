//! Pictures of one's own [G-335]: the one a person chose for an artist or an album, and `artist.jpg` in an
//! artist's folder. They are kept like a fetched one, and shown before it (a person's first).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use chorus_domain::entity::Artist;
use chorus_domain::id::Id;
use chorus_domain::source::Source;
pub use chorus_store::PictureOf;
use chorus_store::{KeptPicture, NewPicture, Store};
use tracing::{info, warn};

use super::{ArtCache, Kept, marks, sidecar};
use crate::error::Result;
use crate::services::write;

/// The largest picture taken: a big photograph, not a film.
pub const LARGEST: usize = 20 * 1024 * 1024;

/// A person's picture of `of`. `false`: the bytes are no picture a browser shows.
pub async fn choose(store: &Store, art: &ArtCache, of: PictureOf, bytes: &[u8]) -> Result<bool> {
    let Some(kept) = art.keep(bytes).await else { return Ok(false) };
    write(store, async |tx| tx.put_picture(of, Source::User, &plain(&kept)).await).await?;
    mark(store, art, of).await?;
    Ok(true)
}

/// A person's picture goes, and what was shown before it comes back. `false`: there was none.
pub async fn unchoose(store: &Store, art: &ArtCache, of: PictureOf) -> Result<bool> {
    let gone = write(store, async |tx| tx.drop_picture(of, Source::User).await).await?;
    if gone {
        mark(store, art, of).await?;
    }
    Ok(gone)
}

/// An album's covers get their new address at once: who chose one is looking at the page.
async fn mark(store: &Store, art: &ArtCache, of: PictureOf) -> Result<()> {
    if let PictureOf::ReleaseGroup(album) = of {
        marks::look(store, art, store.cover_marks_of(album).await?).await?;
    }
    Ok(())
}

/// Read the pictures in the artists' folders: a new or changed one is kept, one that is gone from a
/// folder that is there is forgotten. How many changed.
pub async fn beside(store: &Store, art: &ArtCache) -> Result<u32> {
    let mut folders: HashMap<PathBuf, HashSet<Id<Artist>>> = HashMap::new();
    for (artist, at) in store.artist_folder_files().await? {
        if let Some(folder) = sidecar::artist_folder(at.dir().as_path(), at.path().as_path()) {
            folders.entry(folder).or_default().insert(artist);
        }
    }
    let had = store.artists_pictured_beside().await?;
    // Listing folders blocks: off the runtime.
    let looked = tokio::task::spawn_blocking(move || look(folders)).await;
    let (found, unseen) = match looked {
        Ok(looked) => looked,
        Err(e) => {
            warn!(error = %e, "looking for the artists' own pictures failed");
            return Ok(0);
        }
    };
    let mut changed = 0;
    for (&artist, picture) in &found {
        let Ok(bytes) = tokio::fs::read(picture).await else { continue };
        if bytes.len() > LARGEST {
            continue;
        }
        // Kept already, from here or as a person's choice. One a service gave is the folder's from now on.
        let hash = blake3::hash(&bytes).to_hex();
        let own = |p: &KeptPicture| p.hash == hash.as_str() && matches!(p.source, Source::Sidecar | Source::User);
        if store.pictures(PictureOf::Artist(artist)).await?.iter().any(own) {
            continue;
        }
        let Some(kept) = art.keep(&bytes).await else { continue };
        write(store, async |tx| tx.put_picture(PictureOf::Artist(artist), Source::Sidecar, &plain(&kept)).await)
            .await?;
        changed += 1;
    }
    for artist in had.into_iter().filter(|a| !found.contains_key(a) && !unseen.contains(a)) {
        write(store, async |tx| tx.drop_picture(PictureOf::Artist(artist), Source::Sidecar).await).await?;
        changed += 1;
    }
    if changed > 0 {
        info!(changed, "artists' pictures read from their folders");
    }
    Ok(changed)
}

/// The picture in each artist's own folder, and the artists whose folder can't be read now.
fn look(folders: HashMap<PathBuf, HashSet<Id<Artist>>>) -> (HashMap<Id<Artist>, PathBuf>, HashSet<Id<Artist>>) {
    let mut found: HashMap<Id<Artist>, PathBuf> = HashMap::new();
    let mut unseen: HashSet<Id<Artist>> = HashSet::new();
    for (folder, artists) in folders {
        // A folder of several artists' albums ("Compilations", "Music") is no artist's.
        let mut artists = artists.into_iter();
        let (Some(artist), None) = (artists.next(), artists.next()) else { continue };
        match sidecar::portrait_in(&folder) {
            Ok(Some(picture)) => {
                // Two folders with one each: always the same of them.
                let at = found.entry(artist).or_insert_with(|| picture.clone());
                if picture < *at {
                    *at = picture;
                }
            }
            Ok(None) => {}
            // A disk that is away says nothing about its pictures.
            Err(_) => {
                unseen.insert(artist);
            }
        }
    }
    (found, unseen)
}

/// Without a page or an author to name.
fn plain(kept: &Kept) -> NewPicture {
    NewPicture { hash: kept.hash, mime: kept.mime, size: kept.size, page: None, credit: None, licence: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::wav;

    fn png(shade: u8) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([shade; 3])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[tokio::test]
    async fn the_folders_picture_and_a_persons() {
        let (store, dir) = chorus_store::testutil::store_with_lib().await;
        let lib = dir.path().join("lib");
        wav(&lib.join("Burial/Untrue/01 Archangel.wav"));
        let root = chorus_domain::path::LibRoot::new(&lib).unwrap();
        crate::scanner::Scanner::new(store.clone(), root).scan().await.unwrap();
        let art = ArtCache::new(dir.path().join("art"), 10_000_000).unwrap();
        let (artist, _) = store.artist_folder_files().await.unwrap()[0];
        let of = PictureOf::Artist(artist);
        let shown = async || store.pictures(of).await.unwrap().into_iter().next().map(|p| p.source);
        let mark = async || store.artist(artist).await.unwrap().unwrap().image_mark;

        assert_eq!((beside(&store, &art).await.unwrap(), mark().await), (0, None));
        std::fs::write(lib.join("Burial/Artist.PNG"), png(10)).unwrap();
        assert_eq!(beside(&store, &art).await.unwrap(), 1);
        assert_eq!(beside(&store, &art).await.unwrap(), 0, "the same one");
        let first = mark().await;
        assert!(first.is_some() && shown().await == Some(Source::Sidecar));
        std::fs::write(lib.join("Burial/Artist.PNG"), png(20)).unwrap();
        assert_eq!(beside(&store, &art).await.unwrap(), 1, "another picture");
        assert_ne!(mark().await, first, "its address is another");

        assert!(!choose(&store, &art, of, b"no picture").await.unwrap());
        assert!(choose(&store, &art, of, &png(30)).await.unwrap());
        assert_eq!(shown().await, Some(Source::User), "a person's goes first");
        assert!(unchoose(&store, &art, of).await.unwrap() && !unchoose(&store, &art, of).await.unwrap());
        assert_eq!(shown().await, Some(Source::Sidecar));

        // The next one is a picture a service has too.
        let Some(kept) = art.keep(&png(40)).await else { panic!("a picture") };
        write(&store, async |tx| tx.put_picture(of, Source::Fanart, &plain(&kept)).await).await.unwrap();
        std::fs::write(lib.join("Burial/Artist.PNG"), png(40)).unwrap();
        assert_eq!(beside(&store, &art).await.unwrap(), 1);
        let first = store.pictures(of).await.unwrap().swap_remove(0);
        assert_eq!(first.hash, blake3::hash(&png(40)).to_hex().as_str(), "the one in the folder now");
        assert_eq!(beside(&store, &art).await.unwrap(), 0);

        std::fs::remove_file(lib.join("Burial/Artist.PNG")).unwrap();
        assert_eq!((beside(&store, &art).await.unwrap(), shown().await), (1, None), "gone from the folder");
    }
}
