//! chorus-wire: the native API's wire types, one definition for both ends. chorus-api serves
//! them (and derives the OpenAPI document from them, feature `openapi`); chorus-client-core
//! decodes them. A field renamed here changes both sides in one compile.
//!
//! What lives here: every JSON body of `/api/*` and every event-socket message. What doesn't:
//! query-string extractors and conversions from store rows (server-only, in chorus-api), and the
//! vocabulary chorus-domain already owns (ids, `QueueOp`, `Codec`…), used as is.
//!
//! Rules: library entities are named by public uuids (`TrackUid`, never a row
//! id), spelled as aliases (never `Uid<Track>`: the OpenAPI derive
//! needs a named type); no axum, sqlx or tokio (client-core builds for Android); every type derives both
//! `Serialize` and `Deserialize`, so either side can read what the other writes.

pub mod accounts;
pub mod alerts;
pub mod bandcamp;
pub mod batch;
pub mod catalog;
pub mod connect;
pub mod curation;
pub mod discogs;
pub mod discover;
pub mod discs;
pub mod downloads;
pub mod edits;
pub mod error;
pub mod genres;
pub mod imports;
pub mod info;
pub mod library;
pub mod likes;
pub mod links;
pub mod login;
pub mod lyrics;
pub mod metadata;
pub mod moves;
pub mod own_songs;
pub mod pairing;
pub mod per_user;
pub mod playlists;
pub mod plays;
pub mod queue;
pub mod radio;
pub mod reports;
pub mod romanise;
pub mod settings;
pub mod sinks;
pub mod song;
pub mod status;
pub mod streams;
pub mod sync;
pub mod tag_writes;
pub mod taste_map;
pub mod uploads;
pub mod uptime;
pub mod wanted;
pub mod whole;
pub mod wrapped;

/// A present field, `null` included (`Some(None)`); an absent one stays `None` by `default`.
/// For patch fields where "absent" (leave it) and `null` (clear it) differ.
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::Speed;

    use crate::connect::{ClientMsg, Command, ConnectFailure, ConnectOut, EndpointId, Epoch, Handoff, Remote};
    use crate::library::{Page, TrackDto};
    use crate::sync::{Push, SyncPush};

    /// What the server writes, the client reads back as the same value (the untagged unions
    /// included: serde tries each side in turn).
    fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
        let json = serde_json::to_string(v).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), v, "{json}");
    }

    #[test]
    fn event_socket_messages_round_trip() {
        round_trip(&Push::Sync(SyncPush::Hello { latest: 3 }));
        round_trip(&Push::Sync(SyncPush::Alive));
        round_trip(&Push::Sync(SyncPush::Error { message: "no".into() }));
        round_trip(&Push::Connect(ConnectOut::Welcome { endpoint: EndpointId(7) }));
        for command in [
            Command::Handoff(Handoff::Stop { epoch: Epoch(2) }),
            Command::Remote(Remote::Seek { position_ms: 5, entry: None }),
        ] {
            round_trip(&Push::Connect(ConnectOut::Command { from: EndpointId(1), command }));
        }
        round_trip(&Push::Connect(ConnectOut::Failed { failure: ConnectFailure::NoAnswer { device: "phone".into() } }));
        let (device, why) = ("phone".to_owned(), "no such file".to_owned());
        let failure = ConnectFailure::CouldNotPlay { device, why: why.clone(), back: Some("desk".into()) };
        assert_eq!(failure.to_string(), "phone couldn't play this: no such file. The music is back on desk.");
        round_trip(&Push::Connect(ConnectOut::Failed { failure }));
        round_trip(&ClientMsg::CouldNotPlay { epoch: Epoch(2), why });
        round_trip(&ClientMsg::Trouble { what: "the next song came 45.7 s after the end".into() });
        round_trip(&ClientMsg::Command { target: None, command: Remote::Pause });
        // The exact bytes are pinned on the server side (chorus-api's tests); spot-check one.
        let stop: Command = serde_json::from_str(r#"{"kind":"stop"}"#).unwrap();
        assert_eq!(stop, Command::Handoff(Handoff::Stop { epoch: Epoch(0) }), "a server from before epochs");
        let old = r#"{"type":"state","playing":true,"position_ms":5,"entry":null}"#;
        let state = ClientMsg::State {
            epoch: None,
            playing: true,
            position_ms: 5,
            entry: None,
            volume: None,
            speed: Speed::default(),
        };
        assert_eq!(serde_json::from_str::<ClientMsg>(old).unwrap(), state, "a client from before epochs");
    }

    #[test]
    fn a_message_type_this_client_does_not_know_is_an_error_not_a_guess() {
        assert!(serde_json::from_str::<Push>(r#"{"type":"from_the_future"}"#).is_err());
    }

    #[test]
    fn the_last_page_omits_next() {
        let page: Page<TrackDto> = serde_json::from_str(r#"{"items":[],"offset":0,"limit":50}"#).unwrap();
        assert_eq!(page.next, None);
        assert!(!serde_json::to_string(&page).unwrap().contains("next"));
    }
}
