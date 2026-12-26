//! A Spotify playlist as Exportify (<https://exportify.net>) writes it: one CSV a playlist, a row a song [G-174].
//! The columns are found by their names, which differ between its versions. A CSV without them is not a playlist.

use chorus_domain::playlist::EntryHints;
use chorus_domain::time::UnixMs;

use super::{Doc, DocEntry};

/// Read a playlist; `None` when it isn't one of Spotify's.
pub fn read(bytes: &[u8]) -> Option<Doc> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut rows = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
    let names: Vec<String> = rows.byte_headers().ok()?.iter().map(|h| text(h).to_lowercase()).collect();
    let column = |any: &[&str]| names.iter().position(|n| any.contains(&n.as_str()));
    let (title, artist) = (column(&["track name"])?, column(&["artist name(s)", "artist name"])?);
    let song = column(&["track uri", "spotify uri", "spotify id", "track id"])?;
    let (album, isrc) = (column(&["album name"]), column(&["isrc"]));
    let (length, added) = (column(&["track duration (ms)", "duration (ms)"]), column(&["added at"]));
    let mut entries = Vec::new();
    for row in rows.byte_records() {
        // A row that is cut off ends the file: what came before it is still the playlist.
        let Ok(row) = row else { break };
        let said = |at: Option<usize>| at.and_then(|i| row.get(i)).map(text).filter(|t| !t.is_empty());
        let hints = EntryHints {
            title: said(Some(title)),
            artist: said(Some(artist)).map(|a| artists(&a)),
            album: said(album),
            duration_ms: said(length).and_then(|d| d.parse().ok()).filter(|d| *d > 0),
            isrc: said(isrc),
            location: said(Some(song)).and_then(|s| page_of(&s)),
            recording_mbid: None,
        };
        if hints.title.is_some() || hints.location.is_some() {
            entries.push(DocEntry { hints, added_at: said(added).and_then(|t| moment(&t)), ..DocEntry::default() });
        }
    }
    Some(Doc { entries, ..Doc::default() })
}

pub(super) fn text(field: &[u8]) -> String {
    String::from_utf8_lossy(field).trim().to_owned()
}

/// Several artists as one credit. They are joined with `;`, or by older versions with a bare `,`; a comma with a
/// space after it is part of a name ("Tyler, The Creator").
fn artists(said: &str) -> String {
    let mut credit = String::with_capacity(said.len() + 8);
    let mut rest = said.chars().peekable();
    while let Some(c) = rest.next() {
        let joins = c == ';' || (c == ',' && rest.peek().is_some_and(|n| !n.is_whitespace()));
        if joins {
            credit.push_str(", ");
        } else {
            credit.push(c);
        }
        while joins && rest.next_if(|n| n.is_whitespace()).is_some() {}
    }
    credit
}

/// The song's page, from its id or `spotify:track:<id>`; a file of the person's own (`spotify:local:…`) has none.
pub(super) fn page_of(song: &str) -> Option<String> {
    let id = song.strip_prefix("spotify:track:").unwrap_or(song);
    (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| format!("https://open.spotify.com/track/{id}"))
}

pub(super) fn moment(said: &str) -> Option<UnixMs> {
    let at = chrono::DateTime::parse_from_rfc3339(said).ok()?.timestamp_millis();
    // Spotify's oldest playlists have no dates, and say 1970.
    (at > 0).then_some(UnixMs(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "\u{FEFF}Spotify ID,Artist IDs,Track Name,Album Name,Artist Name(s),Release Date,Duration (ms),Popularity,Added By,Added At\n\
        4uLU6hMCjMI75M1A2tKUQC,x,\"See You Again (feat. Kali Uchis)\",Flower Boy,\"Tyler, The Creator,Kali Uchis\",2017,180386,80,me,2021-03-04T05:06:07Z\n";
    const NEW: &str = "\"Track URI\",\"Track Name\",\"Artist Name(s)\",\"Album Name\",\"Track Duration (ms)\",\"ISRC\",\"Added At\"\n\
        \"spotify:track:4uLU6hMCjMI75M1A2tKUQC\",\"A \"\"quoted\"\" name\",\"One;Two\",\"X\",\"1000\",\"GBAYE0601498\",\"1970-01-01T00:00:00Z\"\n\
        \"spotify:local:Me:Tape:Demo:61\",\"Demo\",\"Me\",\"\",\"\",\"\",\"\"\n";

    #[test]
    fn both_versions_of_an_export_read() {
        let old = read(OLD.as_bytes()).unwrap();
        let song = &old.entries[0];
        assert_eq!(song.hints.artist.as_deref(), Some("Tyler, The Creator, Kali Uchis"));
        assert_eq!(song.hints.location.as_deref(), Some("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"));
        assert_eq!((song.hints.duration_ms, song.added_at), (Some(180_386), Some(UnixMs(1_614_834_367_000))));

        let new = read(NEW.as_bytes()).unwrap();
        let [song, own] = new.entries.as_slice() else { panic!("{new:?}") };
        assert_eq!(song.hints.title.as_deref(), Some("A \"quoted\" name"));
        assert_eq!(song.hints.artist.as_deref(), Some("One, Two"));
        assert_eq!((song.hints.isrc.as_deref(), song.added_at), (Some("GBAYE0601498"), None));
        assert_eq!((own.hints.title.as_deref(), &own.hints.location, &own.hints.album), (Some("Demo"), &None, &None));
    }

    #[test]
    fn another_table_is_no_playlist() {
        assert!(read(b"date,amount\n2024-01-01,3\n").is_none());
        assert!(read(b"").is_none());
        assert_eq!(read(OLD.lines().next().unwrap().as_bytes()).unwrap().entries, [], "an empty playlist");
    }
}
