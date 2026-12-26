//! About the song that plays: how loud it is along its length, what its stream is doing while it doesn't sound
//! yet, and names and words in Latin letters.

use std::sync::Arc;
use std::time::Duration;

use chorus_client_core::flat;
use chorus_client_core::offline::size_label;
use chorus_domain::audio::{AudioClass, Codec};
use chorus_wire::streams::{StreamActivityDto, StreamPhaseDto};

use crate::app::Chorus;
use crate::views::Trouble;

/// The server reads at most so many texts at once.
const TEXTS: usize = 1_000;

/// Before the server is asked again for the waveform of a stream it is still fetching.
const ASKS_AGAIN: [Duration; 4] =
    [Duration::from_secs(4), Duration::from_secs(8), Duration::from_secs(16), Duration::from_secs(32)];

#[uniffi::export]
impl Chorus {
    /// Levels of 0 to 100 along a song, from the server; none where there is nothing to draw. A stream is waited for
    /// until the server has all of it, unless this phone reads it by itself ([`Self::drawn`]).
    pub async fn waveform(self: Arc<Self>, song: String) -> Result<Vec<u8>, Trouble> {
        let live = self.signed_in()?;
        let track = song.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            for pause in ASKS_AGAIN {
                let w = live.session.client.api().track_waveform(track).await.map_err(Trouble::of)?;
                if !w.coming || live.session.sound.drawn().is_some() {
                    return Ok(w.levels);
                }
                tokio::time::sleep(pause).await;
            }
            Ok(Vec::new())
        })
        .await
    }

    /// As [`Self::waveform`], of the stream that plays and that this phone reads by itself: what is here of it, the
    /// levels to come 0.
    pub fn drawn(&self) -> Option<Vec<u8>> {
        self.live().and_then(|l| l.session.sound.drawn()).filter(|l| !l.is_empty())
    }

    /// How a song sounds from its usual place, "Opus · 160 kbps"; `None` while nobody knows: a stream that never
    /// played.
    pub async fn sounds(self: Arc<Self>, song: String) -> Result<Option<String>, Trouble> {
        let live = self.signed_in()?;
        let track = song.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let t = match flat::track(live.session.client.reads(), track).await {
                // A stream's format is read when it first plays: the copy here may not have heard.
                Ok(t) if t.codec_known => t,
                _ => live.session.client.api().track(track).await.map_err(Trouble::of)?,
            };
            Ok(t.codec_known.then(|| format(t.codec, t.bitrate_kbps)))
        })
        .await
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

/// A codec in the web's words, with its rate where that says anything.
pub fn format(codec: Codec, kbps: Option<u32>) -> String {
    let word = codec.as_str();
    let name = match word.chars().next() {
        Some(first) if word.len() > 4 => format!("{}{}", first.to_uppercase(), &word[first.len_utf8()..]),
        _ if word == "opus" => "Opus".to_owned(),
        _ => word.to_uppercase(),
    };
    match kbps {
        Some(kbps) if kbps > 0 && codec.class() != AudioClass::Lossless => format!("{name} · {kbps} kbps"),
        _ => name,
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
