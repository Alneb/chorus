//! What the mirror keeps: a [`Doc`] under its [`DocKey`], and the entities each one shows.

use chorus_domain::id::{ArtistUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_wire::catalog::{ArtistProfile, CopyList, CreditPartDto, EditionPage, RecordingPage, ReleaseGroupPage};
use chorus_wire::likes::LikeDto;
use chorus_wire::per_user::{ExclusionDto, RatingDto, StarDto};
use chorus_wire::playlists::{PlaylistDetail, PlaylistList};
use chorus_wire::queue::QueueDto;
use chorus_wire::settings::UserSettingsDto;

use super::{MirrorError, Result, uid};

/// Which document: a detail page by its entity's id, or one of the user's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DocKey {
    Group(ReleaseGroupUid),
    Edition(ReleaseUid),
    Recording(RecordingUid),
    Copies(RecordingUid),
    Artist(ArtistUid),
    Playlist(PlaylistUid),
    Playlists,
    Likes,
    Stars,
    Ratings,
    Exclusions,
    Queue,
    Settings,
    CopyRules,
}

chorus_domain::wire_enum! {
    /// A document's kind (`doc.kind`): the only way to name one when listing or counting [G-066].
    #[derive(PartialOrd, Ord)]
    pub enum DocKind {
        Group = "group",
        Edition = "edition",
        Recording = "recording",
        Copies = "copies",
        Artist = "artist",
        Playlist = "playlist",
        Playlists = "playlists",
        Likes = "likes",
        Stars = "stars",
        Ratings = "ratings",
        Exclusions = "exclusions",
        Queue = "queue",
        Settings = "settings",
        CopyRules = "copy_rules",
    }
}

impl DocKey {
    pub const fn kind(self) -> DocKind {
        match self {
            Self::Group(_) => DocKind::Group,
            Self::Edition(_) => DocKind::Edition,
            Self::Recording(_) => DocKind::Recording,
            Self::Copies(_) => DocKind::Copies,
            Self::Artist(_) => DocKind::Artist,
            Self::Playlist(_) => DocKind::Playlist,
            Self::Playlists => DocKind::Playlists,
            Self::Likes => DocKind::Likes,
            Self::Stars => DocKind::Stars,
            Self::Ratings => DocKind::Ratings,
            Self::Exclusions => DocKind::Exclusions,
            Self::Queue => DocKind::Queue,
            Self::Settings => DocKind::Settings,
            Self::CopyRules => DocKind::CopyRules,
        }
    }

    /// The entity's uuid; `""` for the per-user singletons.
    pub fn id(self) -> String {
        match self {
            Self::Group(u) => u.to_string(),
            Self::Edition(u) => u.to_string(),
            Self::Recording(u) | Self::Copies(u) => u.to_string(),
            Self::Artist(u) => u.to_string(),
            Self::Playlist(u) => u.to_string(),
            Self::Playlists
            | Self::Likes
            | Self::Stars
            | Self::Ratings
            | Self::Exclusions
            | Self::Queue
            | Self::Settings
            | Self::CopyRules => String::new(),
        }
    }

    /// Read back a key this crate wrote.
    pub fn parse(kind: &str, id: &str) -> Result<Self> {
        let kind = DocKind::parse(kind).ok_or_else(|| MirrorError::Corrupt(format!("document kind {kind:?}")))?;
        Self::of(kind, id)
    }

    /// The key of `kind` with this stored id.
    pub(super) fn of(kind: DocKind, id: &str) -> Result<Self> {
        Ok(match kind {
            DocKind::Group => Self::Group(uid(id)?),
            DocKind::Edition => Self::Edition(uid(id)?),
            DocKind::Recording => Self::Recording(uid(id)?),
            DocKind::Copies => Self::Copies(uid(id)?),
            DocKind::Artist => Self::Artist(uid(id)?),
            DocKind::Playlist => Self::Playlist(uid(id)?),
            DocKind::Playlists => Self::Playlists,
            DocKind::Likes => Self::Likes,
            DocKind::Stars => Self::Stars,
            DocKind::Ratings => Self::Ratings,
            DocKind::Exclusions => Self::Exclusions,
            DocKind::Queue => Self::Queue,
            DocKind::Settings => Self::Settings,
            DocKind::CopyRules => Self::CopyRules,
        })
    }

    /// A catalogue detail page (shared by every user), as opposed to the user's own data.
    pub fn is_catalogue(self) -> bool {
        match self {
            Self::Group(_) | Self::Edition(_) | Self::Recording(_) | Self::Copies(_) | Self::Artist(_) => true,
            Self::Playlist(_)
            | Self::Playlists
            | Self::Likes
            | Self::Stars
            | Self::Ratings
            | Self::Exclusions
            | Self::Queue
            | Self::Settings
            | Self::CopyRules => false,
        }
    }
}

/// One mirrored answer, typed. Adding a kind is a compile error in every `match` below, in the
/// sync engine's fetch, and in the reads: none can forget it.
#[derive(Debug, Clone, PartialEq)]
pub enum Doc {
    Group(ReleaseGroupPage),
    Edition(EditionPage),
    Recording(RecordingPage),
    Copies(CopyList),
    Artist(ArtistProfile),
    Playlist(PlaylistDetail),
    Playlists(PlaylistList),
    Likes(Vec<LikeDto>),
    Stars(Vec<StarDto>),
    Ratings(Vec<RatingDto>),
    Exclusions(Vec<ExclusionDto>),
    Queue(QueueDto),
    Settings(UserSettingsDto),
    CopyRules(Vec<chorus_wire::per_user::CopyRuleDto>),
}

fn credit_refs(credit: &[CreditPartDto], out: &mut Vec<DocKey>) {
    out.extend(credit.iter().map(|c| DocKey::Artist(c.artist)));
}

impl Doc {
    /// The key it is stored under: its own id (after a merge, the survivor's).
    pub fn key(&self) -> DocKey {
        match self {
            Self::Group(p) => DocKey::Group(p.group.id),
            Self::Edition(p) => DocKey::Edition(p.edition.id),
            Self::Recording(p) => DocKey::Recording(p.id),
            Self::Copies(c) => DocKey::Copies(c.recording),
            Self::Artist(a) => DocKey::Artist(a.id),
            Self::Playlist(p) => DocKey::Playlist(p.playlist.id),
            Self::Playlists(_) => DocKey::Playlists,
            Self::Likes(_) => DocKey::Likes,
            Self::Stars(_) => DocKey::Stars,
            Self::Ratings(_) => DocKey::Ratings,
            Self::Exclusions(_) => DocKey::Exclusions,
            Self::Queue(_) => DocKey::Queue,
            Self::Settings(_) => DocKey::Settings,
            Self::CopyRules(_) => DocKey::CopyRules,
        }
    }

    /// The catalogue entities this document shows (by their own document's key). A change to
    /// any of them refetches this document. The user's lists embed no catalogue text worth a
    /// refetch: each has its own change.
    pub fn refs(&self) -> Vec<DocKey> {
        let mut out = Vec::new();
        match self {
            Self::Group(p) => {
                credit_refs(&p.group.credit, &mut out);
                for e in &p.editions {
                    out.push(DocKey::Edition(e.id));
                    credit_refs(&e.credit, &mut out);
                }
            }
            Self::Edition(p) => {
                out.push(DocKey::Group(p.edition.group));
                credit_refs(&p.edition.credit, &mut out);
                for t in p.media.iter().flat_map(|m| &m.tracks) {
                    out.push(DocKey::Recording(t.recording));
                    credit_refs(&t.credit, &mut out);
                }
            }
            Self::Recording(p) => {
                credit_refs(&p.credit, &mut out);
                for a in &p.appearances {
                    out.extend([DocKey::Edition(a.edition), DocKey::Group(a.group)]);
                }
                out.extend(p.roles.iter().map(|r| DocKey::Artist(r.artist)));
            }
            Self::Copies(c) => {
                out.push(DocKey::Recording(c.recording));
                out.extend(c.copies.iter().filter_map(|x| x.found_on_edition).map(DocKey::Edition));
            }
            Self::Artist(a) => {
                out.extend(a.relations.iter().map(|r| DocKey::Artist(r.artist)));
                for g in &a.groups {
                    out.push(DocKey::Group(g.id));
                    credit_refs(&g.credit, &mut out);
                }
            }
            Self::Playlist(p) => {
                for e in &p.entries {
                    out.extend(e.recording.map(DocKey::Recording));
                    if let Some(t) = &e.track {
                        out.push(DocKey::Edition(t.album_id));
                        out.extend(t.artist_id.map(DocKey::Artist));
                    }
                }
            }
            Self::Playlists(_)
            | Self::Likes(_)
            | Self::Stars(_)
            | Self::Ratings(_)
            | Self::Exclusions(_)
            | Self::Queue(_)
            | Self::Settings(_)
            | Self::CopyRules(_) => {}
        }
        let own = self.key();
        out.retain(|k| *k != own);
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The column lists built from documents sort by.
    pub(super) fn sort(&self) -> Option<&str> {
        match self {
            Self::Group(p) => Some(&p.group.title),
            _ => None,
        }
    }

    pub(super) fn body(&self) -> Result<String> {
        let v = match self {
            Self::Group(x) => serde_json::to_value(x),
            Self::Edition(x) => serde_json::to_value(x),
            Self::Recording(x) => serde_json::to_value(x),
            Self::Copies(x) => serde_json::to_value(x),
            Self::Artist(x) => serde_json::to_value(x),
            Self::Playlist(x) => serde_json::to_value(x),
            Self::Playlists(x) => serde_json::to_value(x),
            Self::Likes(x) => serde_json::to_value(x),
            Self::Stars(x) => serde_json::to_value(x),
            Self::Ratings(x) => serde_json::to_value(x),
            Self::Exclusions(x) => serde_json::to_value(x),
            Self::Queue(x) => serde_json::to_value(x),
            Self::Settings(x) => serde_json::to_value(x),
            Self::CopyRules(x) => serde_json::to_value(x),
        }
        .map_err(|e| MirrorError::Corrupt(format!("{}: {e}", self.key().kind().as_str())))?;
        Ok(unsigned(v).to_string())
    }
}

/// `v` with every `…_url` string cut at its query: the signature (`?s=…&exp=…&sig=…`) expires,
/// the path stays true. The parity test applies the same function to the server's answers.
pub fn unsigned(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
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

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    fn n<T>(i: u128) -> Uid<T> {
        Uid::from_uuid(uuid::Uuid::from_u128(i))
    }

    #[test]
    fn signatures_are_cut_and_keys_round_trip() {
        let v = serde_json::json!({"cover_url": "/cover/x?s=d1&exp=2&sig=y", "a": [{"stream_url": "/stream/t?sig=z"}],
                                   "title": "a?b", "gone_url": null});
        assert_eq!(
            unsigned(v),
            serde_json::json!({"cover_url": "/cover/x", "a": [{"stream_url": "/stream/t"}], "title": "a?b", "gone_url": null})
        );
        for k in [DocKey::Group(n(1)), DocKey::Copies(n(2)), DocKey::Playlist(n(3)), DocKey::Queue, DocKey::Likes] {
            assert_eq!(DocKey::parse(k.kind().as_str(), &k.id()).unwrap(), k);
        }
    }
}
