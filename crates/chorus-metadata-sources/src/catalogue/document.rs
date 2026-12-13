//! The catalogue's rows as documents, and those as records (see the parent module).

use chorus_domain::release::{PartialDate, parse_release_types};
use chorus_metadata::lookup::{Record, Related, RelatedRecord, Stated};
use chorus_metadata::model::{
    Facts, FieldId, RecordKind, RecordRef, RecordingField, ReleaseField, ReleaseGroupField, Share, Source,
};
use chorus_metadata::normal::Length;
use serde::{Deserialize, Serialize};

#[derive(sqlx::FromRow)]
pub(super) struct Row(
    String,
    Option<String>,
    String,
    i64,
    i64,
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
    i64,
    i64,
    Option<String>,
    Option<String>,
    String,
);

// ───────────────────────────── encodings (CATALOGUE.md §3) ─────────────────────────────

const BASE62: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

pub(super) fn spotify_bytes(id: &str) -> Option<[u8; 16]> {
    if id.len() != 22 {
        return None;
    }
    id.bytes()
        .try_fold(0u128, |n, c| {
            let digit = BASE62.iter().position(|b| *b == c)?;
            n.checked_mul(62)?.checked_add(u128::try_from(digit).ok()?)
        })
        .map(u128::to_be_bytes)
}

fn spotify_text(mut n: u128) -> String {
    let mut out = [b'0'; 22];
    for c in out.iter_mut().rev() {
        *c = BASE62[usize::try_from(n % 62).unwrap_or_default()];
        n /= 62;
    }
    out.iter().map(|b| char::from(*b)).collect()
}

/// A Spotify id read with [`super::typed`].
pub(super) fn spotify_id(cell: &str) -> String {
    read(cell, |n| n.to_string())
}

/// An ISRC as the file's base-36 number; `None` for another shape (kept as text there).
pub(super) fn isrc_number(isrc: &str) -> Option<i64> {
    let plain = isrc.len() == 12 && isrc.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase());
    plain.then(|| i64::from_str_radix(isrc, 36).ok()).flatten()
}

fn isrc_text(mut n: u64) -> String {
    let mut out = [b'0'; 12];
    for c in out.iter_mut().rev() {
        *c = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[usize::try_from(n % 36).unwrap_or_default()];
        n /= 36;
    }
    out.iter().map(|b| char::from(*b)).collect()
}

/// A [`typed`] value as text, its number decoded by `decode`.
fn read(cell: &str, decode: impl Fn(u64) -> String) -> String {
    match cell.split_once(':') {
        Some(("integer", n)) => n.parse().map_or_else(|_| n.to_owned(), decode),
        Some(("blob", hex)) => u128::from_str_radix(hex, 16).map_or_else(|_| hex.to_owned(), spotify_text),
        Some((_, text)) => text.to_owned(),
        None => String::new(),
    }
}

// ───────────────────────────── records ─────────────────────────────

/// A catalogue track with its album, as kept in `source_record`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Document {
    id: String,
    isrc: Option<String>,
    name: String,
    duration_ms: u64,
    disc: u32,
    number: u32,
    popularity: i64,
    pub(super) album_id: String,
    album: String,
    upc: Option<String>,
    pub(super) date: Option<String>,
    total_tracks: u32,
    album_type: Option<String>,
    label: Option<String>,
    /// `(Spotify id, name)`, the main artist first.
    artists: Vec<(String, String)>,
}

impl Document {
    pub(super) fn read(r: Row) -> Self {
        let artists: Vec<(String, String)> = serde_json::from_str(&r.15).unwrap_or_default();
        let small = |n: i64| u32::try_from(n).unwrap_or(0);
        let date = read(&r.10, |n| format!("{:04}-{:02}-{:02}", n / 10_000, n / 100 % 100, n % 100));
        // Precision 0 is a year, 1 a month, 2 a day.
        let shown = match r.11 {
            0 => date.get(..4),
            1 => date.get(..7),
            _ => Some(date.as_str()),
        };
        Self {
            id: read(&r.0, |n| n.to_string()),
            isrc: r.1.map(|i| read(&i, isrc_text)).filter(|i| !i.is_empty()),
            name: r.2,
            duration_ms: u64::try_from(r.3).unwrap_or(0),
            disc: small(r.4),
            number: small(r.5),
            popularity: r.6,
            album_id: read(&r.7, |n| n.to_string()),
            album: r.8,
            // Stored with a leading 1, so its own zeros survive.
            upc: r.9.map(|u| read(&u, |n| n.to_string().split_off(1))).filter(|u| !u.is_empty()),
            date: shown.and_then(PartialDate::parse).map(|d| d.to_string()),
            total_tracks: small(r.12),
            album_type: r.13,
            label: r.14,
            artists: artists.into_iter().map(|(id, name)| (read(&id, |n| n.to_string()), name)).collect(),
        }
    }

    pub(super) fn record(self) -> Option<Record> {
        let reference = RecordRef::new(Source::Catalogue, RecordKind::Track, self.id.clone()).ok()?;
        let names: Vec<String> = self.artists.iter().map(|(_, n)| n.clone()).collect();
        let credit = (!names.is_empty()).then(|| names.join(", "));
        let mut stated = Vec::new();
        let mut say = |field, value| say(&mut stated, field, value);
        say(FieldId::Recording(RecordingField::Title), Some(self.name.clone()));
        say(FieldId::Recording(RecordingField::Credit), credit.clone());
        say(FieldId::Recording(RecordingField::Length), Some(self.duration_ms.to_string()));
        say(FieldId::Recording(RecordingField::Isrc), self.isrc.clone());
        self.say_album(&mut stated);
        let album = RecordRef::new(Source::Catalogue, RecordKind::Album, self.album_id.clone()).ok();
        let album = album.map(|reference| RelatedRecord {
            relation: Related::Group,
            reference,
            name: self.album.clone(),
            credited_as: None,
            share: Share::FULL,
        });
        let related = self.artists.iter().filter_map(credited).chain(album).collect();
        let payload = serde_json::to_string(&self).ok()?;
        let facts = Facts {
            release_title: Some(self.album.clone()),
            track_count: Some(self.total_tracks),
            date: self.date.as_deref().and_then(PartialDate::parse),
            barcode: self.upc.clone(),
            ..self.song()
        };
        Some(Record { reference, facts, tracks: Vec::new(), stated, related, payload })
    }

    /// The facts of the song itself.
    fn song(self) -> Facts {
        let artists: Vec<String> = self.artists.into_iter().map(|(_, n)| n).collect();
        Facts {
            title: Some(self.name),
            credit: (!artists.is_empty()).then(|| artists.join(", ")),
            artists,
            isrcs: self.isrc.into_iter().collect(),
            length: Some(Length::millis(self.duration_ms)),
            disc: Some(self.disc),
            track_position: Some(self.number),
            ..Facts::default()
        }
    }

    /// What it says of its album.
    fn say_album(&self, stated: &mut Vec<Stated>) {
        say(stated, FieldId::Release(ReleaseField::Title), Some(self.album.clone()));
        say(stated, FieldId::Release(ReleaseField::Date), self.date.clone());
        say(stated, FieldId::Release(ReleaseField::Barcode), self.upc.clone());
        say(stated, FieldId::Release(ReleaseField::Label), self.label.clone());
    }
}

fn say(stated: &mut Vec<Stated>, field: FieldId, value: Option<String>) {
    stated.extend(value.map(|value| Stated { field, value, share: Share::FULL }));
}

fn credited((id, name): &(String, String)) -> Option<RelatedRecord> {
    Some(RelatedRecord {
        relation: Related::CreditedArtist,
        reference: RecordRef::new(Source::Catalogue, RecordKind::Artist, id.clone()).ok()?,
        name: name.clone(),
        credited_as: None,
        share: Share::FULL,
    })
}

/// An album from its tracks in order, as kept: the tracks' documents. The file names no album
/// artist: it is the one who leads half the tracks or more, else nobody (a compilation).
pub(super) fn album_record(tracks: Vec<Document>) -> Option<Record> {
    let first = tracks.first()?;
    let reference = RecordRef::new(Source::Catalogue, RecordKind::Album, first.album_id.clone()).ok()?;
    let payload = serde_json::to_string(&tracks).ok()?;
    let mut stated = Vec::new();
    first.say_album(&mut stated);
    let words: Vec<&str> = first.album_type.iter().map(String::as_str).collect();
    let (primary, secondary) = parse_release_types(&words);
    let group = FieldId::ReleaseGroup;
    say(&mut stated, group(ReleaseGroupField::PrimaryType), primary.map(|p| p.as_str().to_owned()));
    for s in secondary {
        say(&mut stated, group(ReleaseGroupField::SecondaryType), Some(s.as_str().to_owned()));
    }
    let leads = |id: &str| tracks.iter().filter(|t| t.artists.first().is_some_and(|a| a.0 == id)).count();
    let artist = tracks.iter().filter_map(|t| t.artists.first()).find(|a| leads(&a.0) * 2 >= tracks.len());
    let facts = Facts {
        title: Some(first.album.clone()),
        credit: artist.map(|a| a.1.clone()),
        artists: artist.map(|a| a.1.clone()).into_iter().collect(),
        track_count: Some(first.total_tracks),
        date: first.date.as_deref().and_then(PartialDate::parse),
        barcode: first.upc.clone(),
        ..Facts::default()
    };
    let related = artist.and_then(credited).into_iter().collect();
    // The track's own id there, as `Record::tracks` wants.
    let tracks = tracks.into_iter().map(|t| Facts { mbid: Some(t.id.clone()), ..t.song() }).collect();
    Some(Record { reference, facts, tracks, stated, related, payload })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_codes_round_trip() {
        for id in ["4uLU6hMCjMI75M1A2tKUQC", "0000000000000000000001", "7ouMYWpwJ422jRcDASZB7P"] {
            assert_eq!(spotify_text(u128::from_be_bytes(spotify_bytes(id).unwrap())), id);
        }
        assert_eq!(spotify_bytes("short"), None);
        assert_eq!(spotify_bytes("ZZZZZZZZZZZZZZZZZZZZZZ"), None, "over 128 bits: kept as text");
        let n = isrc_number("GBAYE0601498").unwrap();
        assert_eq!(isrc_text(u64::try_from(n).unwrap()), "GBAYE0601498");
        assert_eq!(isrc_number("GB-AYE-06-01"), None);
        assert_eq!(read("integer:10094631", |n| n.to_string().split_off(1)), "0094631");
    }
}
