//! About the song that plays: how loud it is along its length, what its stream is doing while it doesn't sound
//! yet, and names and words in Latin letters.

use std::sync::Arc;

use chorus_client_core::offline::size_label;
use chorus_wire::streams::{StreamActivityDto, StreamPhaseDto};

use crate::app::Chorus;
use crate::views::Trouble;

/// The server reads at most so many texts at once.
const TEXTS: usize = 1_000;

#[uniffi::export]
impl Chorus {
    /// Levels of 0 to 100 along a song; none for a stream, or before the server measured it.
    pub async fn waveform(self: Arc<Self>, song: String) -> Result<Vec<u8>, Trouble> {
        let live = self.signed_in()?;
        let track = song.parse().map_err(Trouble::of)?;
        self.on_core(async move { live.session.client.api().track_waveform(track).await.map_err(Trouble::of) }).await
    }

    /// What a stream that doesn't sound yet is doing, in a few words; `None`: nothing worth one.
    pub async fn loading(self: Arc<Self>, song: String) -> Result<Option<String>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let streams = live.session.client.api().streams().await.map_err(Trouble::of)?;
            Ok(streams.items.iter().find(|s| s.track.to_string() == song).map(doing))
        })
        .await
    }

    /// Each of `texts` in Latin letters; `None` where it is written in them already.
    pub async fn latin(self: Arc<Self>, texts: Vec<String>) -> Result<Vec<Option<String>>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let mut all = Vec::with_capacity(texts.len());
            for some in texts.chunks(TEXTS) {
                // Most music needs none of it: the server isn't asked for nothing.
                if some.iter().all(|t| in_latin(t)) {
                    all.extend(some.iter().map(|_| None));
                    continue;
                }
                let out = live.session.client.api().romanise(some.to_vec()).await.map_err(Trouble::of)?;
                all.extend(out.romanised);
            }
            Ok(all)
        })
        .await
    }
}

/// Every letter is of the Latin script, accents included.
fn in_latin(text: &str) -> bool {
    text.chars().all(|c| !c.is_alphabetic() || c < '\u{250}' || ('\u{1e00}'..'\u{1f00}').contains(&c))
}

fn doing(s: &StreamActivityDto) -> String {
    match s.phase {
        StreamPhaseDto::Resolving => "Asking where the audio is…".to_owned(),
        StreamPhaseDto::Fetching if s.bytes == 0 => "Fetching it…".to_owned(),
        StreamPhaseDto::Fetching => match s.total.filter(|t| *t > 0) {
            Some(total) => format!("Fetching it: {} %", (s.bytes.min(total) * 100) / total),
            None => format!("Fetching it: {}", size_label(s.bytes)),
        },
        StreamPhaseDto::Failed => match &s.reason {
            Some(why) => format!("Couldn’t play: {why}"),
            None => "Couldn’t play.".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    #[test]
    fn a_stream_says_what_it_is_doing() {
        let at =
            |phase, bytes, total| StreamActivityDto { track: Uid::from_u128(1), phase, bytes, total, reason: None };
        assert_eq!(doing(&at(StreamPhaseDto::Fetching, 50, Some(200))), "Fetching it: 25 %");
        assert_eq!(doing(&at(StreamPhaseDto::Fetching, 300, Some(200))), "Fetching it: 100 %");
        assert_eq!(doing(&at(StreamPhaseDto::Fetching, 0, None)), "Fetching it…");
        assert_eq!(doing(&at(StreamPhaseDto::Failed, 0, None)), "Couldn’t play.");
    }

    #[test]
    fn only_other_scripts_are_asked_about() {
        assert!(in_latin("Sigur Rós – Ágætis byrjun (1999)") && in_latin("Tiến Thành"));
        assert!(!in_latin("東京") && !in_latin("Кино") && !in_latin("Σ"));
    }
}
