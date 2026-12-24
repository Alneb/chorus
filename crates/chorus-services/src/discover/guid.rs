//! A found song's id for apps whose ids are uuids (Jellyfin's) [G-179] (JELLYFIN.md).
//!
//! * **It says which stream it is.** A video's id and SoundCloud's number fit into a uuid, so nothing is kept
//!   for them: an id an app held over a restart is read again.
//! * **Bandcamp names a song by its page,** which doesn't fit. Its id holds a hash, looked for among the songs
//!   shown lately and those that have their place here.
//! * **Only this server makes them.** Each holds a check under the server's key: an id somebody made up to learn
//!   what is searched for here (pictures need no credential) names nothing.
//! * **It is never a row's id:** version 8, where chorus's own are version 7.
//!
//! The 122 bits a uuid leaves: 2 for the service, 66 for the song's name there, 54 for the check.

use std::collections::{HashMap, HashSet};

use chorus_auth::{ServerKey, mark};
use chorus_domain::stream::{ProviderId, RemoteRef, SoundCloudTrackId, StreamRef, VideoId};
use uuid::Uuid;

use super::Discover;
use crate::error::Result;
use crate::library::Library;

const NAME_BITS: u32 = 66;
const CHECK_BITS: u32 = 54;
/// The bits of a uuid after its variant.
const LOW_BITS: u32 = 62;
const VERSION: usize = 8;

// The services, as ids say them: never renumbered.
const YT_MUSIC: u128 = 0;
const YOUTUBE: u128 = 1;
const SOUNDCLOUD: u128 = 2;
const BANDCAMP: u128 = 3;

/// The letters of a video's id, six bits each.
const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const VIDEO_LETTERS: u32 = 11;

const fn low(bits: u128, count: u32) -> u128 {
    bits & ((1 << count) - 1)
}

/// 122 bits as a uuid of version 8, which is for ids of one's own making (RFC 9562).
const fn shaped(bits: u128) -> Uuid {
    let (high, middle) = (bits >> (LOW_BITS + 12), low(bits >> LOW_BITS, 12));
    Uuid::from_u128((high << 80) | (8 << 76) | (middle << 64) | (2 << LOW_BITS) | low(bits, LOW_BITS))
}

/// What [`shaped`] was given.
const fn bits(id: Uuid) -> u128 {
    let id = id.as_u128();
    ((id >> 80) << (LOW_BITS + 12)) | (low(id >> 64, 12) << LOW_BITS) | low(id, LOW_BITS)
}

fn worth(letter: u8) -> u128 {
    (0..).zip(LETTERS).find(|(_, l)| **l == letter).map_or(0, |(n, _)| n)
}

fn packed(video: &VideoId) -> u128 {
    video.as_str().bytes().fold(0, |n, letter| (n << 6) | worth(letter))
}

fn unpacked(name: u128) -> Option<VideoId> {
    let letter = |n: u32| LETTERS.get(usize::try_from(low(name >> (6 * n), 6)).ok()?).copied().map(char::from);
    VideoId::parse(&(0..VIDEO_LETTERS).rev().filter_map(letter).collect::<String>()).ok()
}

/// The id of these 68 bits: the service and the song's name there.
fn made(key: &ServerKey, name: u128) -> Uuid {
    let check = mark(key, "stream-guid", &name.to_be_bytes()) >> (u128::BITS - CHECK_BITS);
    shaped((name << CHECK_BITS) | check)
}

/// The id of a stream: always the same one.
pub fn guid(key: &ServerKey, stream: &StreamRef) -> Uuid {
    let (service, name) = match stream {
        StreamRef::YtMusic(v) => (YT_MUSIC, packed(v)),
        StreamRef::YouTube(v) => (YOUTUBE, packed(v)),
        StreamRef::SoundCloud(n) => (SOUNDCLOUD, u128::from(n.get())),
        StreamRef::Bandcamp(page) => {
            (BANDCAMP, mark(key, "stream-page", page.as_str().as_bytes()) >> (u128::BITS - NAME_BITS))
        }
    };
    made(key, (service << NAME_BITS) | name)
}

/// The id of an album's or artist's page: always the same one. Its name doesn't fit, so it is looked for among those shown
/// lately ([`Discover::page_of_guid`]).
pub fn page_guid(key: &ServerKey, page: &RemoteRef) -> Uuid {
    let kind = match page {
        RemoteRef::Track { stream, .. } => return guid(key, stream),
        RemoteRef::Album(_) => "album",
        RemoteRef::Artist(_) => "artist",
    };
    let name = format!("{kind} {} {}", page.provider(), page.key());
    let name = mark(key, "remote-page", name.as_bytes()) >> (u128::BITS - NAME_BITS);
    made(key, (BANDCAMP << NAME_BITS) | name)
}

/// Whether an id has the shape of a stream's. No row has one of these.
pub const fn is_streams(id: Uuid) -> bool {
    id.get_version_num() == VERSION
}

/// What an id of ours says.
#[derive(Debug, PartialEq, Eq)]
enum Says {
    Stream(StreamRef),
    /// A page, by its hash: a song's of Bandcamp's, or an album's or artist's of anybody's.
    Page,
}

fn read(key: &ServerKey, id: Uuid) -> Option<Says> {
    let name = bits(id) >> CHECK_BITS;
    if made(key, name) != id {
        return None;
    }
    let (service, name) = (name >> NAME_BITS, low(name, NAME_BITS));
    let stream = match service {
        YT_MUSIC => StreamRef::YtMusic(unpacked(name)?),
        YOUTUBE => StreamRef::YouTube(unpacked(name)?),
        SOUNDCLOUD => StreamRef::SoundCloud(SoundCloudTrackId::parse(&name.to_string()).ok()?),
        _ => return Some(Says::Page),
    };
    Some(Says::Stream(stream))
}

impl Library<'_> {
    /// The streams whose [`guid`]s these are. Left out: any other id, and that of a Bandcamp song nobody used that
    /// was shown too long ago.
    pub async fn streams_of_guids(
        &self,
        discover: &Discover,
        key: &ServerKey,
        ids: &[Uuid],
    ) -> Result<HashMap<Uuid, StreamRef>> {
        let mut out = HashMap::new();
        let mut pages: HashSet<Uuid> = HashSet::new();
        for id in ids {
            match read(key, *id) {
                Some(Says::Stream(stream)) => drop(out.insert(*id, stream)),
                Some(Says::Page) => {
                    pages.insert(*id);
                }
                None => {}
            }
        }
        if pages.is_empty() {
            return Ok(out);
        }
        let mut look = |among: Vec<StreamRef>| {
            for stream in among {
                let id = guid(key, &stream);
                if pages.remove(&id) {
                    out.insert(id, stream);
                }
            }
            pages.is_empty()
        };
        let shown = discover.inner.beyond.shown.keys();
        if !look(shown.into_iter().filter(|s| s.provider() == ProviderId::Bandcamp).collect()) {
            look(self.store.streams_at(ProviderId::Bandcamp).await?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(s: &str) -> StreamRef {
        s.parse().unwrap()
    }

    #[test]
    fn an_id_says_its_stream_to_this_server_alone() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let other = ServerKey::load_or_create(&dir.path().join("b")).unwrap();
        let max = format!("soundcloud:{}", u64::MAX);
        let named = ["ytmusic:4IJI6-oi_hI", "youtube:4IJI6-oi_hI", "youtube:-----------", "ytmusic:___________"];
        let mut ids = Vec::new();
        for name in named.into_iter().chain(["ytmusic:AAAAAAAAAAA", "soundcloud:1", &max]) {
            let id = guid(&key, &stream(name));
            assert_eq!(read(&key, id), Some(Says::Stream(stream(name))), "{name}");
            assert_eq!(read(&other, id), None, "another server's");
            assert_eq!(read(&key, Uuid::from_u128(id.as_u128() ^ (1 << 90))), None, "changed");
            ids.push(id);
        }
        let page = guid(&key, &stream("bandcamp:https://burial.bandcamp.com/track/archangel"));
        assert_eq!(read(&key, page), Some(Says::Page));
        ids.push(page);
        for id in &ids {
            assert_eq!((id.get_version_num(), id.get_variant()), (8, uuid::Variant::RFC4122), "{id}");
            assert_eq!(shaped(bits(*id)), *id);
        }
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "each its own");
        let row = Uuid::now_v7();
        assert!(!is_streams(row) && read(&key, row).is_none());
    }
}
