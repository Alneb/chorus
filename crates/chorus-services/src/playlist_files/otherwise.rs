//! The last step for a playlist's entry nothing else matched: a song of the library with this title and
//! length whose artist is written otherwise ([`chorus_domain::other_script`]).

use chorus_domain::id::RecordingId;
use chorus_domain::listen::normalise;
use chorus_domain::matching::title_key;
use chorus_domain::other_script::{SameArtist, same_artist, same_length, telling_title};
use chorus_domain::playlist::EntryHints;
use chorus_domain::time::DurationMs;
use chorus_store::Store;

/// Songs of one title looked at; one so common says nothing.
const MOST: u32 = 50;

/// The one song it is, if exactly one fits.
pub(super) async fn written_otherwise(store: &Store, h: &EntryHints) -> chorus_store::Result<Option<RecordingId>> {
    let (Some(artist), Some(title), Some(length)) = (&h.artist, &h.title, h.duration_ms) else { return Ok(None) };
    let key = title_key(title);
    if key.is_empty() {
        return Ok(None);
    }
    let titled = store.recordings_titled(title, MOST).await?;
    let album = h.album.as_deref().map(normalise).filter(|a| !a.is_empty());
    let fits: Vec<RecordingId> = titled
        .iter()
        .filter(|c| c.titles.iter().any(|t| title_key(t) == key))
        .filter(|c| match same_artist(artist, &c.artist) {
            SameArtist::SameLetters => true,
            SameArtist::OtherScript => {
                telling_title(title) || album.as_ref().is_some_and(|a| c.releases.iter().any(|r| normalise(r) == *a))
            }
            SameArtist::No => false,
        })
        .map(|c| c.id)
        .collect();
    if fits.is_empty() || titled.len() >= MOST as usize {
        return Ok(None);
    }
    let facts = store.entry_facts(&fits).await?;
    let length_of = |r: &RecordingId| facts.get(r).and_then(|f| f.duration_ms).map(DurationMs);
    let mut same = fits.iter().filter(|r| same_length(length_of(r), Some(DurationMs(length))));
    // Two that fit are two versions, or two songs: a person decides.
    let found = same.next().copied().filter(|_| same.next().is_none());
    if let Some(r) = found {
        tracing::debug!(title, artist, recording = r.raw(), "a playlist's song found by its title and length");
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_store::testutil::{add_file, file, store};

    use super::*;

    #[tokio::test]
    async fn a_song_is_found_by_title_and_length_when_only_the_script_differs() {
        let (store, _dir) = store().await;
        let mut ids = Vec::new();
        for (n, (artist, title, secs)) in [
            ("Yoshimasa Terui", "Hollow Purple Suite", 154),
            ("Laura Branigan", "Gloria", 296),
            ("Ado", "Another Long Title", 200),
            ("Eve", "Another Long Title", 201),
        ]
        .into_iter()
        .enumerate()
        {
            let mut f = file(&format!("Sync/{n}.opus"), title, 1, Codec::Opus);
            f.duration = Some(DurationMs(secs * 1000 + 400));
            for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
                a.name = artist.to_owned();
            }
            ids.push(add_file(&store, &f).await.0);
        }
        let find = async |artist: &str, title: &str, secs: u64| {
            let h = EntryHints {
                artist: Some(artist.into()),
                title: Some(title.into()),
                duration_ms: Some(secs * 1000),
                ..EntryHints::default()
            };
            written_otherwise(&store, &h).await.unwrap()
        };
        assert_eq!(find("照井順政", "Hollow Purple Suite", 154).await, Some(ids[0]));
        assert_eq!(find("照井順政", "Hollow Purple Suite", 160).await, None, "another length");
        assert_eq!(find("Terry Riley", "Hollow Purple Suite", 154).await, None, "another artist");
        assert_eq!(find("西岡恭蔵", "Gloria", 296).await, None, "a title many songs have");
        assert_eq!(find("照井順政", "Another Long Title", 200).await, None, "two fit");
    }
}
