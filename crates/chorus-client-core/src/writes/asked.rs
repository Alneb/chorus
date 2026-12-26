//! A page's own request as an [`Op`]: the page speaks the server's API (docs/design/APP.md §3), so
//! what it asks for without the server has to be recognised to be queued.

use chorus_domain::id::PlaylistUid;
use chorus_domain::rating::ExclusionScope;
use chorus_wire::likes::LikeIn;
use chorus_wire::per_user::{RatingIn, TargetRef};
use chorus_wire::playlists::{AddEntries, MoveEntry, NewPlaylist, PlaylistPatch, RemoveEntries};
use reqwest::Method;

use super::{Op, StarTarget, playlist_name};
use crate::reads::Query;

impl Op {
    /// The op this request is; `None` for anything that can't wait (a delete, a song put
    /// at a place in a playlist…), or that isn't understood.
    pub fn asked(method: &Method, path_and_query: &str, body: &[u8]) -> Option<Self> {
        let (path, query) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));
        let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
        let ["api", rest @ ..] = segments.as_slice() else { return None };
        let on = match *method {
            Method::PUT => true,
            Method::DELETE => false,
            Method::POST => return posted(rest, body),
            Method::PATCH => return patched(rest, body),
            _ => return None,
        };
        Some(match rest {
            ["likes", recording] => {
                let feeling = if on { Some(serde_json::from_slice::<LikeIn>(body).ok()?.feeling) } else { None };
                Self::Like { recording: recording.parse().ok()?, feeling }
            }
            ["stars", kind, id] => {
                let target = match target(kind, id)? {
                    TargetRef::ReleaseGroup(g) => StarTarget::ReleaseGroup(g),
                    TargetRef::Artist(a) => StarTarget::Artist(a),
                    TargetRef::Recording(_) => return None,
                };
                Self::Star { target, on }
            }
            ["ratings", kind, id] => {
                let stars = if on { Some(serde_json::from_slice::<RatingIn>(body).ok()?.stars) } else { None };
                Self::Rate { target: target(kind, id)?, stars }
            }
            ["exclusions", kind, id] => {
                let scope = match Query::parse(query).get("scope") {
                    None => ExclusionScope::ShuffleRadio,
                    Some(s) => ExclusionScope::parse(s)?,
                };
                Self::Exclude { target: target(kind, id)?, scope, on }
            }
            _ => return None,
        })
    }
}

/// `release` isn't one: which album it belongs to is the server's to say.
fn target(kind: &str, id: &str) -> Option<TargetRef> {
    Some(match kind {
        "recording" => TargetRef::Recording(id.parse().ok()?),
        "release_group" => TargetRef::ReleaseGroup(id.parse().ok()?),
        "artist" => TargetRef::Artist(id.parse().ok()?),
        _ => return None,
    })
}

/// A new name, or a pin put on or taken off, and nothing else.
fn patched(rest: &[&str], body: &[u8]) -> Option<Op> {
    let ["playlists", id] = rest else { return None };
    let playlist = id.parse().ok()?;
    match serde_json::from_slice(body).ok()? {
        PlaylistPatch { name: Some(name), folder: None, rules: None, pinned: None } => {
            Some(Op::RenamePlaylist { playlist, name: playlist_name(&name).ok()? })
        }
        PlaylistPatch { name: None, folder: None, rules: None, pinned: Some(on) } => {
            Some(Op::PinPlaylist { playlist, on })
        }
        _ => None,
    }
}

fn posted(rest: &[&str], body: &[u8]) -> Option<Op> {
    let playlist = |id: &str| id.parse::<PlaylistUid>().ok();
    match rest {
        ["playlists"] => {
            let new: NewPlaylist = serde_json::from_slice(body).ok()?;
            if new.folder.is_some() || new.rules.is_some() {
                return None;
            }
            let name = playlist_name(&new.name).ok()?;
            Some(match new.id {
                Some(playlist) => Op::CreatePlaylist { playlist, name },
                None => Op::create_playlist(name).1,
            })
        }
        ["playlists", id, "entries", "move"] => {
            let moved: MoveEntry = serde_json::from_slice(body).ok()?;
            let entries = std::iter::once(moved.entry).chain(moved.with).collect();
            Some(Op::MoveEntries { playlist: playlist(id)?, entries, before: moved.before })
        }
        ["playlists", id, "entries"] => {
            let add: AddEntries = serde_json::from_slice(body).ok()?;
            if add.before.is_some() {
                return None;
            }
            if add.ids.is_empty() {
                return Some(Op::add_entries(playlist(id)?, add.recordings));
            }
            (add.ids.len() == add.recordings.len()).then_some(())?;
            Some(Op::AddEntries { playlist: playlist(id)?, recordings: add.recordings, ids: add.ids })
        }
        ["playlists", id, "entries", "remove"] => {
            let remove: RemoveEntries = serde_json::from_slice(body).ok()?;
            Some(Op::RemoveEntries { playlist: playlist(id)?, entries: remove.entries })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::like::Feeling;

    use super::*;

    const ID: &str = "0190f3a4-7b2c-7d3e-8f40-123456789abc";

    fn asked(method: &Method, path: &str, body: &str) -> Option<Op> {
        Op::asked(method, &path.replace("ID", ID), body.replace("ID", ID).as_bytes())
    }

    #[test]
    fn the_pages_marks_are_ops() {
        let recording = ID.parse().unwrap();
        let artist = ID.parse().unwrap();
        assert_eq!(
            asked(&Method::PUT, "/api/likes/ID", r#"{"feeling":"love"}"#),
            Some(Op::Like { recording, feeling: Some(Feeling::Love) })
        );
        assert_eq!(asked(&Method::DELETE, "/api/likes/ID", ""), Some(Op::Like { recording, feeling: None }));
        assert_eq!(
            asked(&Method::PUT, "/api/stars/artist/ID", ""),
            Some(Op::Star { target: StarTarget::Artist(artist), on: true })
        );
        assert!(matches!(
            asked(&Method::PUT, "/api/ratings/release_group/ID", r#"{"stars":4}"#),
            Some(Op::Rate { stars: Some(_), .. })
        ));
        assert_eq!(
            asked(&Method::DELETE, "/api/exclusions/recording/ID", ""),
            Some(Op::Exclude {
                target: TargetRef::Recording(recording),
                scope: ExclusionScope::ShuffleRadio,
                on: false
            })
        );
    }

    #[test]
    fn songs_join_and_leave_a_playlist() {
        let Some(Op::AddEntries { recordings, ids, .. }) =
            asked(&Method::POST, "/api/playlists/ID/entries", r#"{"recordings":["ID","ID"],"ids":[]}"#)
        else {
            panic!("an add is an op");
        };
        assert_eq!((recordings.len(), ids.len()), (2, 2), "each new entry gets its id here");
        assert!(matches!(
            asked(&Method::POST, "/api/playlists/ID/entries/remove", r#"{"entries":["ID"]}"#),
            Some(Op::RemoveEntries { .. })
        ));
    }

    #[test]
    fn a_playlist_is_made_named_and_put_in_order() {
        let playlist = ID.parse().unwrap();
        let name = || "Night".to_owned();
        assert!(matches!(asked(&Method::POST, "/api/playlists", r#"{"name":" Night "}"#),
            Some(Op::CreatePlaylist { name: n, .. }) if n == name()));
        assert_eq!(
            asked(&Method::POST, "/api/playlists", r#"{"name":"Night","id":"ID"}"#),
            Some(Op::CreatePlaylist { playlist, name: name() })
        );
        assert_eq!(
            asked(&Method::PATCH, "/api/playlists/ID", r#"{"name":"Night"}"#),
            Some(Op::RenamePlaylist { playlist, name: name() })
        );
        assert_eq!(
            asked(&Method::PATCH, "/api/playlists/ID", r#"{"pinned":true}"#),
            Some(Op::PinPlaylist { playlist, on: true })
        );
        let entry = ID.parse().unwrap();
        assert_eq!(
            asked(&Method::POST, "/api/playlists/ID/entries/move", r#"{"entry":"ID","with":["ID"],"before":"ID"}"#),
            Some(Op::MoveEntries { playlist, entries: vec![entry, entry], before: Some(entry) })
        );
    }

    #[test]
    fn what_cannot_wait_is_not_an_op() {
        for (method, path, body) in [
            (Method::POST, "/api/playlists/ID/entries", r#"{"recordings":["ID"],"before":"ID"}"#),
            (Method::POST, "/api/playlists", r#"{"name":"a/b"}"#),
            (Method::POST, "/api/playlists", r#"{"name":"x","folder":"ID"}"#),
            (Method::PATCH, "/api/playlists/ID", r#"{"folder":null}"#),
            (Method::PATCH, "/api/playlists/ID", r#"{"name":"x","pinned":true}"#),
            (Method::PATCH, "/api/playlists/ID", r#"{"name":"x","folder":null}"#),
            (Method::DELETE, "/api/playlists/ID", ""),
            (Method::PUT, "/api/stars/release/ID", ""),
            (Method::PUT, "/api/likes/ID", "nonsense"),
            (Method::GET, "/api/likes/ID", ""),
        ] {
            assert_eq!(asked(&method, path, body), None, "{method} {path}");
        }
    }
}
