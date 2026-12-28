//! A recording's copies, and what a chosen one plays from.

use std::collections::HashMap;

use chorus_domain::asset::{CopyKind, CopyMedia, CopyStatus, Provenance, Service};
use chorus_domain::audio::Codec;
use chorus_domain::catalog::HiddenRows;
use chorus_domain::copy_rule::Network;
use chorus_domain::entity::{self, Recording, Release, Track};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::DurationMs;

use super::{opt_wire, raw_ids, u64_of, wire};
use crate::browse::{PlaySource, PlayableFile, PlayableStream, PlayedPart, id_list, served_copies, u32_of, uid_of};
use crate::{Result, Store};

/// Whether a copy plays for the reader, and whether by their pin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyChoice {
    /// What `/stream/{track}` plays for this recording's playable track today, for the reader
    /// (their pin, else the default pick).
    pub plays: bool,
    /// The reader pinned this copy on every edition (`copy_preference`).
    pub pinned: bool,
    /// The editions on which the reader pinned this copy.
    pub pinned_on: Vec<Uid<entity::Release>>,
}

/// One copy of a recording (the format selector's row).
#[expect(clippy::struct_excessive_bools, reason = "each is a property of the copy by itself")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRow {
    pub id: Id<entity::Copy>,
    pub uid: Uid<entity::Copy>,
    pub kind: CopyKind,
    pub media: CopyMedia,
    pub codec: Codec,
    /// The codec was read from what plays (`false`: a stream's provider's usual codec, until it plays).
    pub codec_known: bool,
    /// Marked as explicit by its tags or its service [G-307].
    pub explicit: bool,
    pub lossless: bool,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub channels: Option<u32>,
    pub duration_ms: Option<u64>,
    pub provenance: Provenance,
    /// The service a download or purchase came from, when known.
    pub service: Option<Service>,
    pub status: CopyStatus,
    /// `(start, end)` in ms when the copy is a range of its file; `None` end = to the end.
    pub segment: Option<(u64, Option<u64>)>,
    /// The library file, for local and cached copies.
    pub path: Option<String>,
    pub provider: Option<String>,
    /// A stream's public page; for SoundCloud its player's, as an id doesn't tell the song's own.
    pub web_url: Option<String>,
    /// The track (and its release) whose tags named this copy.
    pub found_on: Option<(Uid<Track>, Uid<Release>)>,
    pub added_at: i64,
    /// Whether it plays, and why, for the reader.
    pub choice: CopyChoice,
    /// `/stream/copies/{id}` can play it (a present local whole file).
    pub streamable: bool,
}

fn web_page(provider: Option<&str>, key: Option<&str>) -> Option<String> {
    let stream = StreamRef::parse(ProviderId::parse(provider?)?, key?).ok()?;
    // SoundCloud's own page of a song has a name nobody knows from the id. Its player's page plays it and leads there.
    let player =
        || format!("https://w.soundcloud.com/player/?url=https%3A//api.soundcloud.com/tracks/{}", stream.key());
    stream.web_url().or_else(|| (stream.provider() == ProviderId::SoundCloud).then(player))
}

impl Store {
    /// A recording's copies, best first (present, lossless, higher bitrate); with `Exclude`
    /// only present ones.
    pub async fn recording_copies(
        &self,
        id: Id<Recording>,
        hidden: HiddenRows,
        reader: Option<UserId>,
    ) -> Result<Vec<CopyRow>> {
        Ok(self.recordings_copies(&[id], hidden, reader).await?.remove(&id).unwrap_or_default())
    }

    /// [`Self::recording_copies`] for many recordings, in a fixed number of queries. A recording
    /// with no copy is absent.
    pub async fn recordings_copies(
        &self,
        ids: &[Id<Recording>],
        hidden: HiddenRows,
        reader: Option<UserId>,
    ) -> Result<HashMap<Id<Recording>, Vec<CopyRow>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let (list, all) = (id_list(&raw_ids(ids))?, hidden.include());
        let rows = sqlx::query!(
            r#"SELECT c.recording_id AS "rec!: i64", c.id AS "id!: i64", c.uuid AS "uid!: String", c.kind AS "kind!: String",
                      c.media AS "media!: String", c.codec AS "codec!: String", c.codec_known AS "codec_known!: bool", c.explicit AS "explicit!: bool", c.lossless AS "lossless!: bool", c.bitrate_kbps,
                      c.sample_rate, c.bit_depth, c.channels, c.duration_ms, c.provenance AS "provenance!: String", c.service,
                      c.status AS "status!: String", c.segment_start_ms, c.segment_end_ms, f.path AS "path?: String", c.provider, c.provider_ref, c.playable AS "playable!: bool",
                      t.uuid AS "track_uid?: String", rel.uuid AS "release_uid?: String", c.added_at AS "added!: i64"
               FROM copy c
               LEFT JOIN file f ON f.id = c.file_id
               LEFT JOIN track t ON t.id = c.track_id
               LEFT JOIN release rel ON rel.id = t.release_id
               WHERE c.recording_id IN (SELECT value FROM json_each(?1)) AND (?2 OR c.status = 'present')
               ORDER BY c.recording_id, c.status = 'present' DESC, c.pick_rank DESC, c.id"#,
            list,
            all
        )
        .fetch_all(self.reader())
        .await?;
        let defaults = self.default_copies(ids, reader).await?;
        let pins = match reader {
            Some(u) => self.copy_pins_of(u, ids).await?,
            None => HashMap::new(),
        };
        let mut out: HashMap<Id<Recording>, Vec<CopyRow>> = HashMap::new();
        for r in rows {
            // Another library's file (`narrowed.rs`): the song plays, and there is no copy to tell of.
            if r.kind == CopyKind::Remote.as_str() && r.provider.is_none() {
                continue;
            }
            let rec = Id::from_raw(r.rec);
            let pins = pins.get(&rec).map_or(&[][..], Vec::as_slice);
            let kind = wire("copy", "kind", r.kind, CopyKind::parse)?;
            let status = wire("copy", "status", r.status, CopyStatus::parse)?;
            let segment = r.segment_start_ms.map(|s| (u64_of(s), r.segment_end_ms.map(u64_of)));
            let found_on = match (r.track_uid, r.release_uid) {
                (Some(t), Some(rel)) => Some((uid_of("track", t)?, uid_of("release", rel)?)),
                _ => None,
            };
            out.entry(rec).or_default().push(CopyRow {
                id: Id::from_raw(r.id),
                uid: uid_of("copy", r.uid)?,
                kind,
                media: wire("copy", "media", r.media, CopyMedia::parse)?,
                codec: wire("copy", "codec", r.codec, Codec::parse)?,
                codec_known: r.codec_known,
                explicit: r.explicit,
                lossless: r.lossless,
                bitrate_kbps: r.bitrate_kbps.map(u32_of),
                sample_rate: r.sample_rate.map(u32_of),
                bit_depth: r.bit_depth.map(u32_of),
                channels: r.channels.map(u32_of),
                duration_ms: r.duration_ms.map(u64_of),
                provenance: wire("copy", "provenance", r.provenance, Provenance::parse)?,
                service: opt_wire("copy", "service", r.service, Service::parse)?,
                status,
                segment,
                streamable: r.playable,
                path: r.path,
                web_url: web_page(r.provider.as_deref(), r.provider_ref.as_deref()),
                provider: r.provider,
                found_on,
                added_at: r.added,
                choice: CopyChoice {
                    plays: defaults.get(&rec) == Some(&r.id),
                    pinned: pins.iter().any(|(e, c)| e.is_none() && c.raw() == r.id),
                    pinned_on: pins.iter().filter(|(_, c)| c.raw() == r.id).filter_map(|(e, _)| *e).collect(),
                },
            });
        }
        Ok(out)
    }

    /// The copy the plain stream plays for each recording: its playable track's served copy
    /// (the same two rules playlists and `/stream/{track}` use).
    async fn default_copies(
        &self,
        ids: &[Id<Recording>],
        reader: Option<UserId>,
    ) -> Result<HashMap<Id<Recording>, i64>> {
        let tracks = self.playable_tracks(ids).await?;
        let raw: Vec<i64> = tracks.values().map(|t| t.id.raw()).collect();
        let mut conn = self.reader().acquire().await?;
        let served = served_copies(&mut conn, &raw, reader, Network::Any).await?;
        Ok(tracks.into_iter().filter_map(|(rec, t)| served.get(&t.id.raw()).map(|c| (rec, *c))).collect())
    }

    /// What a chosen copy plays from: its file, the part of a file it is, or its stream, else `None` (a missing file;
    /// parts of a stream and discs aren't served yet).
    pub async fn copy_source(&self, id: Id<entity::Copy>) -> Result<Option<PlaySource>> {
        let row: Option<SourceRow> = sqlx::query_as(
            "SELECT d.path AS dir, f.path, c.codec, f.size, f.mtime_ms AS mtime, c.bitrate_kbps, c.provider, c.provider_ref,
                    c.segment_start_ms AS starts, c.segment_end_ms AS ends
             FROM copy c LEFT JOIN file f ON f.id = c.file_id LEFT JOIN library_dir d ON d.id = f.dir_id
             WHERE c.id = ? AND c.playable = 1",
        )
        .bind(id.raw())
        .fetch_optional(self.reader())
        .await?;
        // Without either it is another library's (`narrowed.rs`), which is no copy to choose.
        let Some(r) = row.filter(|r| r.path.is_some() || r.provider.is_some()) else { return Ok(None) };
        let (codec, bitrate_kbps) = (wire("copy", "codec", r.codec, Codec::parse)?, r.bitrate_kbps.map(u32_of));
        let (Some(dir), Some(path)) = (r.dir, r.path) else {
            let stream = crate::browse::stream_of(r.provider, r.provider_ref)?;
            return Ok(Some(PlaySource::Stream(PlayableStream { stream, codec, bitrate_kbps })));
        };
        Ok(Some(PlaySource::File(PlayableFile {
            at: crate::library_dir::stored_at(&dir, &path)?,
            codec,
            size: u64_of(r.size.unwrap_or(0)),
            mtime_ms: r.mtime.unwrap_or(0),
            bitrate_kbps,
            part: r
                .starts
                .map(|s| PlayedPart { start: DurationMs(u64_of(s)), end: r.ends.map(|e| DurationMs(u64_of(e))) }),
        })))
    }
}

/// What [`Store::copy_source`] reads.
#[derive(sqlx::FromRow)]
struct SourceRow {
    dir: Option<String>,
    path: Option<String>,
    codec: String,
    size: Option<i64>,
    mtime: Option<i64>,
    bitrate_kbps: Option<i64>,
    provider: Option<String>,
    provider_ref: Option<String>,
    starts: Option<i64>,
    ends: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::web_page;

    #[test]
    fn a_stream_has_the_public_page_its_id_tells() {
        let page = |provider, key| web_page(Some(provider), Some(key));
        for (provider, key, at) in [
            ("youtube", "4IJI6soiQhI", "https://www.youtube.com/watch?v=4IJI6soiQhI"),
            ("ytmusic", "4IJI6soiQhI", "https://music.youtube.com/watch?v=4IJI6soiQhI"),
            ("bandcamp", "https://a.bandcamp.com/track/b", "https://a.bandcamp.com/track/b"),
            ("soundcloud", "123456", "https://w.soundcloud.com/player/?url=https%3A//api.soundcloud.com/tracks/123456"),
        ] {
            assert_eq!(page(provider, key).as_deref(), Some(at));
        }
        assert_eq!(page("soundcloud", "x"), None, "no id of theirs");
        assert_eq!(web_page(None, None), None, "a file");
    }
}
