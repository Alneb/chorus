//! Songs found at YouTube and SoundCloud whose upload was read the wrong way round, put right: until
//! 2026-12-16 every "X - Y" was the song Y by X, so "Touch Off - UVERworld" was a song "UVERworld".
//! The text each was found for says which is the artist ([`chorus_domain::upload`]). Those cut inside
//! their brackets ("Remaster)" by "Push (2019") become whole, and what only tells of the upload
//! ("(Official Video)", "Topic - ") leaves the titles that arrived before 2026-12-22, and a text that holds one of
//! its artist's known songs is read as that song. Until 2026-12-23 a track's number ("04 - Fairy Flying") and
//! YouTube's own channels ("Somebody - Topic") were artists, and until 2026-12-25 a song quoted beside its artist
//! ("Rei「星」") was called by the whole text.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use chorus_domain::matching::fold;
use chorus_domain::stream::{RemoteRef, TrackKind};
use chorus_domain::upload::{
    cut_apart, is_titled, of_topic, one_spaced, quoted, tidied, unbalanced, unposted, without_noise,
};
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
        if let Some(artist) = of_topic(&s.artist) {
            return Some((unposted(&s.title), vec![artist.to_owned()]));
        }
        let text = format!("{} - {}", s.artist, s.title);
        // Whose channel it was isn't known any more, and what is called the artist here may be the song.
        names(TrackKind::Video, text, vec![], Some(wanted))
    };
    // Nobody is named where the text was cut inside its brackets: that is what comes next.
    let other = artists.first().is_some_and(|a| !a.trim().is_empty() && fold(a) != fold(&s.artist));
    if other && !title.trim().is_empty() {
        return Some((title, artists));
    }
    if unbalanced(&s.artist) && unbalanced(&s.title) {
        let whole = cut_apart(&format!("{} - {}", s.artist, s.title), &s.wanted_title, &s.wanted_artist)?;
        return Some((without_noise(&whole.title), vec![whole.artist]));
    }
    // "A Game Remastered" by "Slow Tide", where "Slow Tide" was looked for: the text names the song and where it is from.
    if is_titled(&s.artist, &s.wanted_title)
        && !is_titled(&s.title, &s.wanted_title)
        && !is_titled(&s.artist, &s.wanted_artist)
        && !s.wanted_artist.trim().is_empty()
    {
        return Some((format!("{} - {}", s.artist, s.title), vec![s.wanted_artist.clone()]));
    }
    // The same artist spelled otherwise is no repair, and would go back and forth between two texts.
    None
}

/// An upload's title as the song's: without what tells of the upload, out of its quotes beside the artist, and as
/// one of the artist's `known` songs where it holds one.
fn as_song(title: &str, artist: &str, known: &[String]) -> String {
    let clean = unposted(title);
    let clean = quoted(&clean, &[of_topic(artist).unwrap_or(artist)]).map_or(clean, |song| song.title);
    read_as_known(&clean, known).unwrap_or(clean)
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
            explicit: false,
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
        let (tidy, spaced) = (tidied(&noisy.title), one_spaced(&artist));
        let only_untidy = unposted(&noisy.title) == noisy.title.trim() && of_topic(&artist).is_none();
        if only_untidy && (tidy != noisy.title || spaced != artist) {
            // A track's number or spare spaces: the song stays where it is, whatever else is called so.
            noisy.title = tidy;
            noisy.artists = credit(&[spaced]);
            let written = crate::services::write(store, async |tx| tx.rename_upload(&noisy).await).await?;
            done += u32::from(written);
            continue;
        }
        let known = match songs.entry(artist.clone()) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let known = store.songs_known_of(e.key()).await?;
                e.insert(known)
            }
        };
        let clean = as_song(&noisy.title, &artist, known);
        let own = of_topic(&artist).map(str::to_owned);
        if clean == noisy.title.trim() && own.is_none() {
            continue;
        }
        if let Some(own) = own {
            noisy.artists = credit(&[own]);
        }
        noisy.title = tidied(&clean);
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
        // The wish needn't call the song exactly so.
        assert_eq!(
            found("Tubular Bells Pt. 1 (101 Edit)", "Mike Oldfield", ("Tubular Bells - Pt. I", "Mike Oldfield"), None),
            pair("Tubular Bells Pt. 1 (101 Edit)", "Mike Oldfield")
        );
    }

    #[tokio::test]
    async fn stored_names_lose_the_track_number_and_spare_spaces_and_no_song_is_joined() {
        use chorus_store::testutil::store;
        let (store, _dir) = store().await;
        let of = |id: &str, title: &str, artist: &str| NewStream {
            stream: format!("youtube:{id}").parse().unwrap(),
            title: title.into(),
            artists: credit(&[artist.to_owned()]),
            album: None,
            year: None,
            duration: Some(chorus_domain::time::DurationMs(201_000)),
            place: TrackPlace::default(),
            explicit: false,
        };
        let mut tx = store.write().await.unwrap();
        let mut kept = Vec::new();
        for s in [
            of("4IJI6soiQhI", "02 Slow Tide", "Moth Choir"),
            of("4IJI6soiQhJ", "Slow Tide", "Moth Choir"),
            of("4IJI6soiQhK", "Machine  Moon", "Paper  Lung"),
            of("4IJI6soiQhL", "4. Sinfonie", "Glass Harbour"),
        ] {
            kept.push(tx.materialise_stream(&s).await.unwrap());
        }
        tx.commit().await.unwrap();
        assert_ne!(kept[0].recording, kept[1].recording);
        assert_eq!(repair(&store).await.unwrap(), 2);
        let mut now = Vec::new();
        for k in &kept {
            let t = store.track(k.track).await.unwrap().unwrap();
            assert_eq!(t.recording, k.recording, "renamed, not joined");
            now.push(format!("{} by {}", t.title, t.artist));
        }
        let want = ["Slow Tide by Moth Choir", "Slow Tide by Moth Choir", "Machine Moon by Paper Lung"];
        assert_eq!(now, [&want[..], &["4. Sinfonie by Glass Harbour"]].concat());
        assert_eq!(repair(&store).await.unwrap(), 0, "a second run changes nothing");
    }

    #[test]
    fn a_song_in_quotes_loses_the_artist_beside_it() {
        for (title, artist, want) in [
            ("Moth Choir「目覚め」Official Video", "Moth Choir", "目覚め"),
            ("Moth Choir「目覚め」", "Moth Choir - Topic", "目覚め"),
            ("Moth Choir「目覚め」Live at Tide Hall", "Moth Choir", "目覚め (Live at Tide Hall)"),
            ("Moth Choir「目覚め」", "Uploader", "Moth Choir「目覚め」"),
            ("目覚め", "Moth Choir", "目覚め"),
        ] {
            assert_eq!(as_song(title, artist, &[]), want, "{title} by {artist}");
        }
    }

    #[test]
    fn a_song_that_became_the_artist_is_the_song_again() {
        let pair = |t: &str, a: &str| Some((t.to_owned(), a.to_owned()));
        let wish = ("Slow Tide", "Moth Choir");
        // "Remastered" ends a game's name here, and says nothing of the song.
        let game = "Slow Tide - A Game: The Harbour Remastered";
        assert_eq!(found("Slow Tide", "A Game: The Harbour Remastered", wish, None), pair(game, "Moth Choir"));
        assert_eq!(found("Moth Choir", game, wish, None), None, "once");
        assert_eq!(found("Slow Tide (8D Mix)", "A Show OST", wish, None), pair("Slow Tide (8D Mix)", "A Show OST"));
        // A band that sings of itself, and another band's song.
        assert_eq!(found("Slow Tide", "2011 Remaster", ("Slow Tide", "Slow Tide"), None), None);
        assert_eq!(found("Paper Lung", "Amber", wish, None), None);
    }

    #[test]
    fn a_number_or_a_topic_channel_gives_way_to_the_artist() {
        let pair = |t: &str, a: &str| Some((t.to_owned(), a.to_owned()));
        assert_eq!(
            found("04", "Fairy Flying", ("Fairy Flying", "Moth Choir"), None),
            pair("Fairy Flying", "Moth Choir")
        );
        assert_eq!(found("04", "Fairy Flying", ("Fairy Flying", "04"), None), None, "nobody is known");
        let row = r#"[{"s":"youtube:4IJI6soiQhI","k":"video","t":"04 - Fairy Flying","a":["Paper Moth"],"i":0}]"#;
        assert_eq!(found("04", "Fairy Flying", ("Fairy Flying", "04"), Some(row)), pair("Fairy Flying", "Paper Moth"));
        assert_eq!(found("Moth Choir - Topic", "Amber", ("Amber", "Somebody"), None), pair("Amber", "Moth Choir"));
        assert_eq!(found("311", "Amber", ("Amber", "311"), None), None);
    }
}
