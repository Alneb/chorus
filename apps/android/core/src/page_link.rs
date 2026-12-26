//! The address of a page on this server, to be opened in a browser by whoever has an account there.

use std::fmt::Write as _;
use std::sync::Arc;

use crate::app::{Chorus, recording_of};
use crate::beyond::To;
use crate::live::Live;
use crate::views::{Place, Trouble};

#[uniffi::export]
impl Chorus {
    /// The page of a song, an album, an artist or a playlist, here or not (the web's `router.svelte.ts` has the ways).
    pub async fn page_link(self: Arc<Self>, to: To) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let path = match to {
                To::Album { at } => format!("found/album/{}", escaped(&at)),
                To::Artist { at } => format!("found/artist/{}", escaped(&at)),
                To::Here { place } => path(&live, place).await?,
            };
            Ok(format!("{}/{path}", live.session.server.trim_end_matches('/')))
        })
        .await
    }
}

async fn path(live: &Live, place: Place) -> Result<String, Trouble> {
    Ok(match place {
        Place::Song { id } => format!("song/{}", recording_of(live, id.parse().map_err(Trouble::of)?).await?),
        Place::Album { id } => {
            let id = id.parse().map_err(Trouble::of)?;
            let edition = live.shelf().library.album(id).and_then(|a| a.edition);
            let gone = || Trouble::of("This album is no longer in the library.");
            format!("album/{}", edition.ok_or_else(gone)?)
        }
        Place::Artist { id } => format!("artist/{id}"),
        Place::Playlist { id } => format!("playlist/{id}"),
        _ => return Err(Trouble::of("This has no page of its own.")),
    })
}

/// As a part of an address: `encodeURIComponent` of the web.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::escaped;

    #[test]
    fn a_name_is_one_part_of_the_address() {
        assert_eq!(escaped("name:AC/DC & Søn"), "name%3AAC%2FDC%20%26%20S%C3%B8n");
        assert_eq!(escaped("musicbrainz:1-2_3"), "musicbrainz%3A1-2_3");
    }
}
