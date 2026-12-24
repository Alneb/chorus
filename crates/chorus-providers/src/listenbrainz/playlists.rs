//! Playlists somebody keeps at ListenBrainz: putting one there, changing it, and reading a public one
//! (<https://listenbrainz.readthedocs.io/en/latest/users/api/playlist.html>, checked 2026-12-24).
//!
//! * `POST /1/playlist/create`: JSPF with a title, `public` and the songs, each named by its MusicBrainz
//!   recording; answers the id.
//! * `GET /1/playlist/<id>`: JSPF. One that is private answers 404 to anybody else, as a missing one does.
//!   `fetch_metadata=false` leaves the names out, which spares its database.
//! * `POST /1/playlist/edit/<id>`: title and `public`. **Collaborators left out are taken off**, so they
//!   are sent along as they were.
//! * `POST /1/playlist/<id>/item/add/<offset>`: at most [`MAX_SONGS_PER_ADD`] songs.
//! * `POST /1/playlist/<id>/item/delete`: `index` and `count`.
//! * `POST /1/playlist/<id>/delete`.

use serde_json::{Value, json};

use super::{ListenBrainz, unreadable};
use crate::http::{Answer, ProviderError};

/// `MAX_RECORDINGS_PER_ADD`.
pub const MAX_SONGS_PER_ADD: usize = 100;
/// Where a playlist's own fields are in JSPF.
const EXTENSION: &str = "https://musicbrainz.org/doc/jspf#playlist";

/// A playlist as ListenBrainz has it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemotePlaylist {
    pub title: String,
    /// The name of the account it is of.
    pub creator: Option<String>,
    pub public: bool,
    pub collaborators: Vec<String>,
    /// The recordings in order. `None` for a song without one: it has its place in the list too.
    pub songs: Vec<Option<String>>,
}

/// A playlist as it should be there.
#[derive(Debug, Clone, Copy)]
pub struct SentPlaylist<'a> {
    pub title: &'a str,
    pub public: bool,
    /// MusicBrainz recording ids, in order.
    pub songs: &'a [String],
}

fn remote_playlist(body: &str) -> Result<RemotePlaylist, serde_json::Error> {
    let v: Value = serde_json::from_str(body)?;
    let list = v.get("playlist").unwrap_or(&Value::Null);
    let own = list.get("extension").and_then(|e| e.get(EXTENSION)).unwrap_or(&Value::Null);
    let text = |v: &Value, field: &str| v.get(field).and_then(Value::as_str).map(str::to_owned);
    let all = |v: &Value, field: &str| v.get(field).and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(RemotePlaylist {
        title: text(list, "title").unwrap_or_default(),
        creator: text(own, "creator").or_else(|| text(list, "creator")),
        public: own.get("public").and_then(Value::as_bool).unwrap_or(false),
        collaborators: all(own, "collaborators").iter().filter_map(|c| c.as_str().map(str::to_owned)).collect(),
        songs: all(list, "track").iter().map(super::song_of).collect(),
    })
}

/// Songs as JSPF tracks.
fn tracks(songs: &[String]) -> Value {
    songs.iter().map(|m| json!({ "identifier": [format!("https://musicbrainz.org/recording/{m}")] })).collect()
}

/// A 404 is an answer: there is no such playlist (any more), or not for this account.
fn unless_missing<T>(said: Result<T, ProviderError>) -> Result<Option<T>, ProviderError> {
    match said {
        Err(e) if e.status == Some(404) => Ok(None),
        said => said.map(Some),
    }
}

impl ListenBrainz {
    /// Somebody's playlist as JSPF, its songs with their names; `None` when there is none to see.
    pub async fn playlist_with_names(&self, id: &str) -> Result<Option<(String, RemotePlaylist)>, ProviderError> {
        let url = self.address(&["playlist", id])?;
        let Some(body) = unless_missing(self.send(self.http.get(url), Answer::Page).await)? else { return Ok(None) };
        let read = remote_playlist(&body).map_err(|e| unreadable("playlist", &e))?;
        Ok(Some((body, read)))
    }

    /// What is in a playlist, without its songs' names; `None` when there is none to see.
    pub async fn playlist_there(&self, id: &str) -> Result<Option<RemotePlaylist>, ProviderError> {
        let mut url = self.address(&["playlist", id])?;
        url.query_pairs_mut().append_pair("fetch_metadata", "false");
        let Some(body) = unless_missing(self.send(self.http.get(url), Answer::Page).await)? else { return Ok(None) };
        remote_playlist(&body).map(Some).map_err(|e| unreadable("playlist", &e))
    }

    /// Make a playlist of this account's; its id.
    pub async fn create_playlist(&self, list: SentPlaylist<'_>) -> Result<String, ProviderError> {
        let body = json!({ "playlist": {
            "title": list.title,
            "extension": { EXTENSION: { "public": list.public } },
            "track": tracks(list.songs),
        }});
        let said = self.send(self.http.post(self.address(&["playlist", "create"])?).json(&body), Answer::Ack).await?;
        let said: Value = serde_json::from_str(&said).map_err(|e| unreadable("answer", &e))?;
        // The id goes into addresses.
        match said.get("playlist_mbid").and_then(Value::as_str) {
            Some(id) if super::is_plain_id(id) => Ok(id.to_owned()),
            _ => Err(ProviderError::transient("ListenBrainz made a playlist without saying its id")),
        }
    }

    /// Make the playlist `id`, which has `there` in it now, say `wanted`, in as few calls as it takes:
    /// what stands between the same beginning and the same end is replaced.
    pub async fn change_playlist(
        &self,
        id: &str,
        there: &RemotePlaylist,
        wanted: SentPlaylist<'_>,
    ) -> Result<(), ProviderError> {
        if there.title != wanted.title || there.public != wanted.public {
            let body = json!({ "playlist": {
                "title": wanted.title,
                "extension": { EXTENSION: { "public": wanted.public, "collaborators": there.collaborators } },
            }});
            self.post_playlist(&["playlist", "edit", id], &body).await?;
        }
        let Change { at, gone, new } = change(&there.songs, wanted.songs);
        if gone > 0 {
            self.post_playlist(&["playlist", id, "item", "delete"], &json!({ "index": at, "count": gone })).await?;
        }
        for (n, songs) in new.chunks(MAX_SONGS_PER_ADD).enumerate() {
            let at = (at + n * MAX_SONGS_PER_ADD).to_string();
            let body = json!({ "playlist": { "track": tracks(songs) } });
            self.post_playlist(&["playlist", id, "item", "add", &at], &body).await?;
        }
        Ok(())
    }

    /// Delete a playlist of this account's; `false`: it was gone already.
    pub async fn delete_playlist(&self, id: &str) -> Result<bool, ProviderError> {
        Ok(unless_missing(self.post_playlist(&["playlist", id, "delete"], &json!({})).await)?.is_some())
    }

    async fn post_playlist(&self, at: &[&str], body: &Value) -> Result<(), ProviderError> {
        self.send(self.http.post(self.address(at)?).json(body), Answer::Ack).await.map(drop)
    }
}

/// What turns one list of songs into another: from `at` on, `gone` songs go and `new` ones come.
#[derive(Debug, PartialEq, Eq)]
struct Change<'a> {
    at: usize,
    gone: usize,
    new: &'a [String],
}

fn change<'a>(there: &[Option<String>], wanted: &'a [String]) -> Change<'a> {
    let same = |(a, b): &(&Option<String>, &String)| a.as_ref() == Some(*b);
    let at = there.iter().zip(wanted).take_while(same).count();
    let (there, wanted) = (&there[at..], &wanted[at..]);
    let end = there.iter().rev().zip(wanted.iter().rev()).take_while(same).count();
    Change { at, gone: there.len() - end, new: &wanted[..wanted.len() - end] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn songs(of: &str) -> Vec<String> {
        of.chars().map(String::from).collect()
    }

    #[test]
    fn only_what_changed_is_sent() {
        let change = |there: &str, wanted: &str| {
            let there: Vec<_> = there.chars().map(|c| (c != '?').then(|| c.to_string())).collect();
            let wanted = songs(wanted);
            let c = super::change(&there, &wanted);
            (c.at, c.gone, c.new.concat())
        };
        assert_eq!(change("abc", "abc"), (3, 0, String::new()));
        assert_eq!(change("abc", "abcde"), (3, 0, "de".into()));
        assert_eq!(change("abcd", "ad"), (1, 2, String::new()));
        assert_eq!(change("abcd", "axd"), (1, 2, "x".into()));
        assert_eq!(change("aa", "aaa"), (2, 0, "a".into()), "the same song twice");
        assert_eq!(change("a?c", "abc"), (1, 1, "b".into()), "a song without an id keeps its place");
        assert_eq!(change("abc", ""), (0, 3, String::new()));
        assert_eq!(change("", "ab"), (0, 0, "ab".into()));
    }

    #[test]
    fn a_playlist_is_read_as_documented() {
        let body = r#"{"playlist":{"title":"Night","creator":"rob","identifier":"https://listenbrainz.org/playlist/x",
            "extension":{"https://musicbrainz.org/doc/jspf#playlist":{"creator":"rob","public":true,"collaborators":["ann"]}},
            "track":[{"identifier":["https://musicbrainz.org/recording/a"]},{"title":"No address"}]}}"#;
        let said = remote_playlist(body).unwrap();
        assert_eq!((said.title.as_str(), said.creator.as_deref(), said.public), ("Night", Some("rob"), true));
        assert_eq!(said.collaborators, ["ann"]);
        assert_eq!(said.songs, [Some("a".to_owned()), None]);
        assert!(!remote_playlist(r#"{"playlist":{}}"#).unwrap().public, "public only when it says so");
    }
}
