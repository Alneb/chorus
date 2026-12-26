//! Opus out of WebM, as YouTube sends it, into Ogg, which holds tags and plays everywhere. The sound stays as it is, byte
//! for byte (RFC 7845).

use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::Path;

use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

/// One logical stream in a file of its own: any number does.
const SERIAL: u32 = 1;
/// Samples of 48 kHz on one page: a second, as RFC 7845 advises at most.
const PAGE: u64 = 48_000;

/// Write the Opus sound of `from` to `to`, a new file, with tags that are empty yet.
pub(super) fn into_ogg(from: &Path, to: &Path) -> Result<(), String> {
    let said = |e: &dyn std::fmt::Display| e.to_string();
    let source =
        MediaSourceStream::new(Box::new(File::open(from).map_err(|e| said(&e))?), MediaSourceStreamOptions::default());
    let mut format = symphonia::default::get_probe()
        .probe(&Hint::new(), source, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| said(&e))?;
    let track = format.default_track(TrackType::Audio).ok_or("no sound in it")?;
    let id = track.id;
    let sound = track.codec_params.as_ref().and_then(|p| p.audio()).filter(|p| p.codec == CODEC_ID_OPUS);
    let head = sound.and_then(|p| p.extra_data.clone()).filter(|h| h.starts_with(b"OpusHead") && h.len() >= 19);
    let head = head.ok_or("no Opus in it")?;

    let mut out = PacketWriter::new(BufWriter::new(File::create_new(to).map_err(|e| said(&e))?));
    let mut page = |data: Vec<u8>, end, until| out.write_packet(data, SERIAL, end, until).map_err(|e| said(&e));
    page(head.into_vec(), PacketWriteEndInfo::EndPage, 0)?;
    page(no_tags(), PacketWriteEndInfo::EndPage, 0)?;
    // The last packet closes the stream, so each is written once the next one is known.
    let (mut at, mut on_page, mut waiting) = (0, 0, None::<Vec<u8>>);
    while let Some(packet) = format.next_packet().map_err(|e| said(&e))? {
        if packet.track_id != id || packet.data.is_empty() {
            continue;
        }
        if let Some(before) = waiting.replace(packet.data.to_vec()) {
            let long = samples(&before);
            (at, on_page) = (at + long, on_page + long);
            let full = on_page >= PAGE;
            page(before, if full { PacketWriteEndInfo::EndPage } else { PacketWriteEndInfo::NormalPacket }, at)?;
            on_page = if full { 0 } else { on_page };
        }
    }
    let last = waiting.ok_or("no sound in it")?;
    at += samples(&last);
    page(last, PacketWriteEndInfo::EndStream, at)?;
    let mut file = out.into_inner();
    file.flush().map_err(|e| said(&e))?;
    file.get_ref().sync_all().map_err(|e| said(&e))
}

/// `OpusTags` that name only the writer.
fn no_tags() -> Vec<u8> {
    let vendor = b"chorus";
    let mut tags = b"OpusTags".to_vec();
    tags.extend(6u32.to_le_bytes());
    tags.extend(vendor);
    tags.extend(0u32.to_le_bytes());
    tags
}

/// How long a packet plays, in samples of 48 kHz (RFC 6716 §3.1).
fn samples(packet: &[u8]) -> u64 {
    let Some(first) = packet.first() else { return 0 };
    let frame = match first >> 3 {
        config @ 0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        config @ 12..=15 => [480, 960][usize::from(config % 2)],
        config => [120, 240, 480, 960][usize::from(config % 4)],
    };
    let frames = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => packet.get(1).map_or(0, |n| u64::from(n & 0x3f)),
    };
    frame * frames
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decode::TrackDecoder;
    use crate::audio::test_audio::{RATE, sine};

    fn heard(path: &Path) -> Vec<f32> {
        let mut song = TrackDecoder::open_file(path).unwrap();
        let mut all = Vec::new();
        while let Some(block) = song.next_block().unwrap() {
            all.extend_from_slice(block);
        }
        all
    }

    #[test]
    fn opus_out_of_webm_sounds_the_same_in_ogg() {
        let dir = tempfile::tempdir().unwrap();
        let webm = sine(dir.path(), "song", "webm", 0, u64::from(RATE) * 3);
        let ogg = dir.path().join("song.opus");
        into_ogg(&webm, &ogg).unwrap();
        let (before, after) = (heard(&webm), heard(&ogg));
        // WebM may cut the padding at the end, which Ogg then plays: a packet at most.
        let same = before.len().min(after.len());
        assert!(same >= usize::try_from(RATE).unwrap() * 2 * 29 / 10, "{same}");
        assert!(before.len().abs_diff(after.len()) <= 2 * 2 * 960, "{} {}", before.len(), after.len());
        assert_eq!(before[..same], after[..same]);
        assert!(into_ogg(&webm, &ogg).is_err(), "it writes over nothing");
    }

    #[test]
    fn what_holds_no_opus_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let flac = sine(dir.path(), "song", "flac", 0, u64::from(RATE));
        let to = dir.path().join("song.opus");
        assert!(into_ogg(&flac, &to).is_err());
        assert!(!to.exists());
    }

    #[test]
    fn a_packet_says_how_long_it_plays() {
        // 20 ms of CELT, one frame; two of them; three of 60 ms of SILK by their count.
        assert_eq!([samples(&[31 << 3]), samples(&[31 << 3 | 1]), samples(&[3 << 3 | 3, 3])], [960, 1920, 8640]);
        assert_eq!(samples(&[]), 0);
    }
}
