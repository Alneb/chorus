//! Songs found at YouTube and SoundCloud whose upload was read the wrong way round, put right: until
//! 2026-12-16 every "X - Y" was the song Y by X, so "Touch Off - UVERworld" was a song "UVERworld".
//! The text each was found for says which is the artist ([`chorus_domain::upload`]). Those cut inside
//! their brackets ("Remaster)" by "Push (2019") become whole, and what only tells of the upload
//! ("(Official Video)") leaves the titles that arrived before 2026-12-22, and a text that holds one of
//! its artist's known songs is read as that song.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use chorus_domain::matching::fold;
use chorus_domain::stream::{RemoteRef, TrackKind};
use chorus_domain::upload::{cut_apart, unbalanced, without_noise};
use chorus_store::{FoundStream, NewStream, Store, TrackPlace, read_as_known};

use crate::discover::hits::{Wished, credit, kept_hits, names};
use crate::error::Result;

/// What the song is called by the text it was found for; `None`: as it is now, or it can't be told.
fn renamed(s: &FoundStream) -> Option<(String, Vec<String>)> {
    let wanted = Wished { title: &s.wanted_title, artist: &s.wanted_artist };
    let row = s.others.as_deref().and_then(|o| {
        kept_hits(o).into_iter().find(|h| matches!(&h.target, RemoteRef::Track { stream, .. } if *stream == s.stream))
    });
    let (title, artists) = if let Some(h) = row {
        let RemoteRef::Track { kind, .. } = h.target else { return None };
        names(kind, h.title, h.artists, Some(wanted))
    } else {
        // The upload's text, as it was cut.
        let text = format!("{} - {}", s.artist, s.title);
        names(TrackKind::Video, text, vec![s.artist.clone()], Some(wanted))
    };
    let artist = artists.first()?;
    if !artist.trim().is_empty() && !title.trim().is_empty() && fold(artist) != fold(&s.artist) {
        return Some((title, artists));
    }
    if unbalanced(&s.artist) && unbalanced(&s.title) {
        let whole = cut_apart(&format!("{} - {}", s.artist, s.title), &s.wanted_title, &s.wanted_artist)?;
        return Some((without_noise(&whole.title), vec![whole.artist]));
    }
    // The same artist spelled otherwise is no repair, and would go back and forth between two texts.
    None
}

/// Put right what is the wrong way round, and take out of owned albums the uploads that stand there
/// only because they are called alike; returns how many songs it was.
pub async fn repair(store: &Store) -> Result<u32> {
    let (mut seen, mut done) = (HashSet::new(), 0);
    for s in store.found_streams().await? {
        // The text most listened to decides.
        if !seen.insert(s.stream.clone()) {
            continue;
        }
        let Some((title, artists)) = renamed(&s) else { continue };
        let new = NewStream {
            stream: s.stream,
            title,
            artists: credit(&artists),
            album: None,
            year: None,
            duration: s.duration,
            place: TrackPlace::default(),
        };
        let moved = crate::services::write(store, async |tx| tx.replace_stream(&new).await).await?;
        done += u32::from(moved.is_some());
    }
    for stray in store.strays().await? {
        let moved = crate::services::write(store, async |tx| tx.replace_stream(&stray).await).await?;
        done += u32::from(moved.is_some());
    }
    // Whatever they were found for.
    let mut songs: HashMap<String, Vec<String>> = HashMap::new();
    for mut noisy in store.lone_uploads().await? {
        let Some(artist) = noisy.artists.first().map(|a| a.name.clone()) else { continue };
        let known = match songs.entry(artist) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let known = store.songs_known_of(e.key()).await?;
                e.insert(known)
            }
        };
        let clean = without_noise(&noisy.title);
        let clean = read_as_known(&clean, known).unwrap_or(clean);
        if clean == noisy.title.trim() {
            continue;
        }
        noisy.title = clean;
        let moved = crate::services::write(store, async |tx| tx.replace_stream(&noisy).await).await?;
        done += u32::from(moved.is_some());
    }
    if done > 0 {
        crate::services::write(store, async |tx| tx.settle_library().await).await?;
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(artist: &str, title: &str, wanted: (&str, &str), others: Option<&str>) -> Option<(String, String)> {
        let s = FoundStream {
            stream: "youtube:4IJI6soiQhI".parse().unwrap(),
            title: title.into(),
            artist: artist.into(),
            duration: None,
            wanted_title: wanted.0.into(),
            wanted_artist: wanted.1.into(),
            others: others.map(str::to_owned),
        };
        renamed(&s).map(|(t, a)| (t, a.join(", ")))
    }

    #[test]
    fn only_what_is_the_wrong_way_round_changes() {
        let pair = |t: &str, a: &str| Some((t.to_owned(), a.to_owned()));
        assert_eq!(found("The Model", "Kraftwerk", ("The Model", "Kraftwerk"), None), pair("The Model", "Kraftwerk"));
        assert_eq!(found("Kraftwerk", "The Model", ("The Model", "Kraftwerk"), None), None);
        assert_eq!(found("kraftwerk", "The Model", ("The Model", "Kraftwerk"), None), None);
        // Cut inside its brackets: the row it was chosen from still has the whole text.
        let row = r#"[{"s":"youtube:4IJI6soiQhI","k":"video","t":"Push (2019 - Remaster)","a":["Dio"],"i":0}]"#;
        assert_eq!(found("Push (2019", "Remaster)", ("Push", "Dio"), Some(row)), pair("Push (2019 - Remaster)", "Dio"));
        // Without the row, the two halves give it back.
        assert_eq!(found("Push (2019", "Remaster)", ("Push", "Dio"), None), pair("Push (2019 - Remaster)", "Dio"));
        assert_eq!(found("Push (2019", "Remaster)", ("Holy Diver", "Dio"), None), None);
    }
}
