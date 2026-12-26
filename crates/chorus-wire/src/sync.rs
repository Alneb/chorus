//! `/api/sync` pages and the event socket's server → client messages (SYNC.md).

use chorus_domain::change::Op;
pub use chorus_domain::change::SumKind;
use chorus_domain::id::{
    ArtistUid, DeviceUid, ListenUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid, RequestId, TrackUid,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::connect::ConnectOut;

/// One change, flattened: `{"seq":41,"at":…,"entity":"release","id":"0190…","op":"upsert"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChangeDto {
    pub seq: i64,
    /// Commit time, Unix ms.
    pub at: i64,
    #[serde(flatten)]
    pub change: SyncChange,
    /// It is about something this account isn't told of (any more), as of another library on the server: what is held of
    /// it goes, and what isn't held needs no look.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
}

/// A mirror asks for its documents with this header: one its person isn't told of is then not there (404), though a page
/// opened by its address shows it.
pub const KEEPS: &str = "x-chorus-keeps";

/// Names a write, so that one sent again because its answer was lost isn't done a second time: the server then answers
/// 208 and `{}`. Any text of 16 to 64 letters, digits and hyphens that no other write has.
pub const WRITE: &str = "x-chorus-write";

/// What changed, as a client sees it: `chorus_domain::change::Change` with library entities
/// named by their public uuids, and without the user (a client only ever sees its own user's
/// private changes). The server maps one to the other; the store's log keeps both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "entity", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum SyncChange {
    Artist {
        id: ArtistUid,
        op: Op,
    },
    Release {
        id: ReleaseUid,
        op: Op,
    },
    Recording {
        id: RecordingUid,
        op: Op,
    },
    /// A recording's assets changed (a file appeared, a stream was added).
    Assets {
        recording: RecordingUid,
    },
    Playlist {
        id: PlaylistUid,
        op: Op,
    },
    /// The user's feeling about a recording (`delete` = none).
    Like {
        recording: RecordingUid,
        op: Op,
    },
    /// An album (release group) the user starred.
    AlbumStar {
        group: ReleaseGroupUid,
        op: Op,
    },
    ArtistStar {
        artist: ArtistUid,
        op: Op,
    },
    /// The user's 1–5 star rating (`delete` = none).
    Rating {
        target: TargetUid,
        op: Op,
    },
    /// Kept out of shuffle and radio.
    Exclusion {
        target: TargetUid,
        op: Op,
    },
    Listen {
        id: ListenUid,
        op: Op,
    },
    Queue {
        version: u64,
    },
    Device {
        id: DeviceUid,
        op: Op,
    },
    Request {
        id: RequestId,
        op: Op,
    },
    /// The user's settings changed (`GET /api/me/settings`).
    Settings,
    /// The user pinned a copy of this recording, or took the pin off: its copy list changed.
    CopyPin {
        recording: RecordingUid,
    },
    /// The user's copy rules changed: refetch them, and every copy list (`plays_by_default`).
    CopyRules,
    /// The user's alerts may have changed: fetch `GET /api/alerts` again (online only).
    Alerts,
}

/// What a user can rate or exclude, by public id (`chorus_domain::rating::Target` on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum TargetUid {
    Recording(RecordingUid),
    ReleaseGroup(ReleaseGroupUid),
    Artist(ArtistUid),
}

/// A fingerprint of what the answers a client mirrors can hold. A mirror keeps them as they came, so a
/// field added by an upgrade is missing from every page nobody has edited since: when one of these numbers
/// changes, on either side, the client copies that kind once more, where it is, and the rest stays.
/// chorus-api's `openapi::` tests work them out from the schema and say the new ones.
pub const MIRROR_SHAPES: MirrorShapes = MirrorShapes {
    albums: 0xda18_266e,
    editions: 0xdb71_96be,
    artists: 0x39dc_381d,
    recordings: 0xcffe_9726,
    copies: 0x856c_1a9b,
    own: 0xea84_be75,
    ..SHAPES_OF_0_0_14
};

/// What the answers of 0.0.14 could hold, by the same reckoning.
pub const SHAPES_OF_0_0_14: MirrorShapes = MirrorShapes {
    sees: 0,
    albums: 0xce74_0691,
    editions: 0xb405_bdaf,
    artists: 0x40ef_3a74,
    recordings: 0x8e22_9d96,
    copies: 0x2675_fce7,
    own: 0xdba3_ddb7,
};

/// 0.0.14 had one number for all kinds, this one. Its apps are told it as long as there are any: they
/// drop the fields they don't know, so copying everything again would bring them nothing.
pub const MIRROR_SHAPE: u32 = 0x30ab_1864;

/// See [`MIRROR_SHAPES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MirrorShapes {
    /// Which part of everything this account and key may see (a guest, a key that may not read the
    /// lists). When it changes no change in the log says so: only a fresh snapshot is right.
    pub sees: u32,
    pub albums: u32,
    pub editions: u32,
    pub artists: u32,
    pub recordings: u32,
    pub copies: u32,
    /// The person's own: playlists, loves, stars, ratings, the queue, the settings.
    pub own: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SyncPage {
    /// The cursor can't be continued: re-snapshot, then sync from `cursor`.
    pub reset: bool,
    pub changes: Vec<ChangeDto>,
    /// Ask from here next time (also when `changes` is empty: invisible changes are skipped).
    pub cursor: i64,
    /// Send it back with `cursor`: it tells this server's history from that of a database restored
    /// from a backup, whose log grew past the same number again. Absent when the log can't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<i64>,
    /// [`MIRROR_SHAPE`], for clients of 0.0.14. Absent from servers before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<u32>,
    /// The server's [`MIRROR_SHAPES`]. Absent from servers before 0.0.15.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shapes: Option<MirrorShapes>,
    /// The server's own id, the same at every address it has: a client knows a server that moved by it.
    /// Absent from servers before 0.0.14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The newest seq the server has issued.
    pub latest: i64,
    /// More changes are waiting: ask again right away.
    pub more: bool,
}

/// One page of a bulk snapshot (`GET /api/sync/snapshot/{kind}`, MIRROR.md §Bootstrap): the
/// detail route's answers, in keyset order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SnapshotPage<T> {
    pub items: Vec<T>,
    /// The `after` of the next page; absent on the last page. An opaque cursor, not an id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// On the first page (`after` = 0) only: how many of this kind the caller sees, for a
    /// progress display ("albums 120/823"). Rows added or removed during the walk make it a
    /// close estimate, not a promise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

/// One document, by the number its content comes to ([`sum`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DocSum {
    /// The uuid of what it is about.
    pub id: String,
    pub sum: u32,
}

/// `v` with every `…_url` string cut at its query: the signature (`?s=…&exp=…&sig=…`) expires, the path stays
/// true. A mirror keeps documents so, and [`sum`] reads them so.
pub fn unsigned(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| match v {
                    Value::String(s) if k.ends_with("_url") => {
                        let cut = s.split('?').next().unwrap_or_default().to_owned();
                        (k, Value::String(cut))
                    }
                    v => (k, unsigned(v)),
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(unsigned).collect()),
        v => v,
    }
}

/// What an app keeps for listening without the server: all of it, each time. Its playlists and loved songs need no
/// word, the server knows them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct KeptIn {
    /// The songs that are on the device.
    pub tracks: Vec<TrackUid>,
    /// The albums (release groups) and artists kept whole, on the device already or not.
    pub albums: Vec<ReleaseGroupUid>,
    pub artists: Vec<ArtistUid>,
}

/// The number an answer's content comes to: the same on the server that builds it and on the client that kept
/// it, whatever the order of its fields. Signatures and fields that are null don't count, and a fraction counts
/// to a thousandth, because reading one from text may move its last digit.
pub fn sum(doc: &Value) -> u32 {
    let mut h = Fnv(0x811c_9dc5);
    h.value(doc);
    h.0
}

/// FNV-1a, 32 bits: it tells an accident, not an attack.
struct Fnv(u32);

impl Fnv {
    fn bytes(&mut self, b: &[u8]) {
        for x in b {
            self.0 = (self.0 ^ u32::from(*x)).wrapping_mul(0x0100_0193);
        }
    }

    /// `s` and its length, so that two texts in a row can't pass for two others.
    fn text(&mut self, s: &str) {
        self.bytes(&s.len().to_le_bytes());
        self.bytes(s.as_bytes());
    }

    fn value(&mut self, v: &Value) {
        match v {
            Value::Null => self.bytes(b"n"),
            Value::Bool(b) => self.bytes(if *b { b"t" } else { b"f" }),
            Value::Number(n) => self.number(n),
            Value::String(s) => {
                self.bytes(b"s");
                self.text(s);
            }
            Value::Array(a) => {
                self.bytes(b"[");
                for v in a {
                    self.value(v);
                }
                self.bytes(b"]");
            }
            Value::Object(m) => self.object(m),
        }
    }

    fn number(&mut self, n: &serde_json::Number) {
        self.bytes(b"#");
        match (n.as_i64(), n.as_f64()) {
            (Some(whole), _) => self.text(&whole.to_string()),
            (None, Some(f)) if n.is_f64() => self.text(&format!("{:.0}/", f * 1000.0)),
            _ => self.text(&n.to_string()),
        }
    }

    fn object(&mut self, m: &serde_json::Map<String, Value>) {
        let mut fields: Vec<_> = m.iter().filter(|(_, v)| !v.is_null()).collect();
        fields.sort_unstable_by_key(|(k, _)| *k);
        self.bytes(b"{");
        for (k, v) in fields {
            self.text(k);
            match v {
                Value::String(s) if k.ends_with("_url") => self.text(s.split('?').next().unwrap_or_default()),
                v => self.value(v),
            }
        }
        self.bytes(b"}");
    }
}

/// Server → client WebSocket messages (client → server is `ClientMsg`): sync's own, or Chorus
/// Connect's. Untagged over two `type`-tagged enums, so every message is one flat object with a
/// `type` (an untagged *variant* would be mis-described by the OpenAPI derive).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum Push {
    Sync(SyncPush),
    /// `welcome`, `devices`, `player`, `command`, `queue`.
    Connect(ConnectOut),
}

/// Sync's messages on the event socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncPush {
    /// Sent once on connect: the newest seq (a client further behind should pull now).
    Hello { latest: i64 },
    /// Browsers only, every few seconds: the server is still there. A page can't see a socket's pings.
    Alive,
    /// Something visible to this user was committed.
    Changed { latest: i64 },
    /// A client message was refused (malformed, or a Connect rule said no).
    Error { message: String },
    /// Curators only: the review inbox's open count, on connect and whenever it changes.
    Reviews { open: u64 },
    /// Curators only: a library scan's progress, as it goes; `None` when it ended.
    Scan { progress: Option<crate::curation::ScanProgress> },
    /// Curators only: the download being made now, as it goes (`None`: none is); `changed`: the
    /// list (`GET /api/downloads`) changed since the last message, so who shows it reads it again.
    Downloads { now: Option<crate::downloads::DownloadNowDto>, changed: bool },
    /// The user's own streams that are loading or just failed, whenever that changes: all of them
    /// each time (what `GET /api/streams` answers).
    Streams { items: Vec<crate::streams::StreamActivityDto> },
    /// The user's apps of other APIs that play now (Jellyfin's, Subsonic's), whenever one says something: all of
    /// them each time. Apps from before 0.0.15 skip it. `ready`: those that are open and could play.
    Apps {
        apps: Vec<crate::plays::AppPlaying>,
        #[serde(default)]
        ready: Vec<crate::plays::AppReady>,
    },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_sum_is_of_the_content_and_not_of_its_dress() {
        let told =
            json!({"title": "Archangel", "cover_url": "/cover/x?exp=1&sig=a", "gain": -7.25, "isrc": null, "n": 3});
        let kept = json!({"n": 3, "gain": -7.250_000_000_000_001, "cover_url": "/cover/x", "title": "Archangel"});
        assert_eq!(sum(&told), sum(&kept));
        assert_eq!(sum(&told), sum(&unsigned(told.clone())));
        for other in [
            json!({"title": "Archangel", "cover_url": "/cover/y", "gain": -7.25, "n": 3}),
            json!({"title": "archangel", "cover_url": "/cover/x", "gain": -7.25, "n": 3}),
            json!({"title": "Archangel", "cover_url": "/cover/x", "gain": -7.0, "n": 3}),
            json!({"title": "Archangel", "cover_url": "/cover/x", "gain": -7.25, "n": 4}),
        ] {
            assert_ne!(sum(&told), sum(&other), "{other}");
        }
        assert_ne!(sum(&json!(["ab", "c"])), sum(&json!(["a", "bc"])));
        assert_ne!(sum(&json!([[1], 2])), sum(&json!([[1, 2]])));
        assert_ne!(sum(&json!([1, 2])), sum(&json!([2, 1])), "the order of a list counts");
    }
}
