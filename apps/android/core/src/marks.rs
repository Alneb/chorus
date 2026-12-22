//! A person's marks: hate, stars given, albums and artists starred, things kept out of shuffle. Each is shown
//! at once and sent when the server can be reached (the core's outbox), as hearts are.

use std::sync::Arc;

use chorus_client_core::writes::{Op, StarTarget};
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_wire::per_user::TargetRef;

use crate::app::{Chorus, recording};
use crate::live::Live;
use crate::views::{Place, Trouble};

#[uniffi::export]
impl Chorus {
    /// Hate a song, or take it back.
    pub async fn hate(self: Arc<Self>, song: String, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let track = song.parse().map_err(Trouble::of)?;
        let recording = recording(&live, track).ok_or_else(|| Trouble::of("This song isn't known here yet."))?;
        self.on_core(send(live, Op::Like { recording, feeling: on.then_some(Feeling::Hate) })).await
    }

    /// Stars for a song, an album or an artist; 0 takes them away.
    pub async fn rate(self: Arc<Self>, place: Place, stars: u8) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let target = target(&live, &place)?;
        let stars =
            if stars == 0 { None } else { Some(Stars::new(stars).ok_or_else(|| Trouble::of("1 to 5 stars."))?) };
        self.on_core(send(live, Op::Rate { target, stars })).await
    }

    /// Star an album or an artist.
    pub async fn star(self: Arc<Self>, place: Place, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let target = match target(&live, &place)? {
            TargetRef::ReleaseGroup(g) => StarTarget::ReleaseGroup(g),
            TargetRef::Artist(a) => StarTarget::Artist(a),
            TargetRef::Recording(_) => return Err(Trouble::of("Only albums and artists are starred.")),
        };
        self.on_core(send(live, Op::Star { target, on })).await
    }

    /// Keep a song, an album or an artist out of shuffle and radio, or let it back in.
    pub async fn hide(self: Arc<Self>, place: Place, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let target = target(&live, &place)?;
        self.on_core(send(live, Op::Exclude { target, scope: ExclusionScope::ShuffleRadio, on })).await
    }
}

/// What a mark is put on.
pub fn target(live: &Live, place: &Place) -> Result<TargetRef, Trouble> {
    Ok(match place {
        Place::Song { id } => TargetRef::Recording(
            recording(live, id.parse().map_err(Trouble::of)?)
                .ok_or_else(|| Trouble::of("This song isn't known here yet."))?,
        ),
        Place::Album { id } => TargetRef::ReleaseGroup(id.parse().map_err(Trouble::of)?),
        Place::Artist { id } => TargetRef::Artist(id.parse().map_err(Trouble::of)?),
        Place::Playlist { .. }
        | Place::Songs
        | Place::Here
        | Place::Loved
        | Place::Month
        | Place::Picked { .. }
        | Place::Genre { .. }
        | Place::Composer { .. }
        | Place::Decade { .. }
        | Place::Edition { .. } => {
            return Err(Trouble::of("That can't be marked."));
        }
    })
}

async fn send(live: Live, op: Op) -> Result<(), Trouble> {
    let client = live.session.client.clone();
    client.writes().queue(op).await.map_err(Trouble::of)?;
    live.read_marks().await;
    if let Err(e) = client.writes().flush(client.api()).await {
        tracing::warn!(error = %e, "the mark waits");
    }
    Ok(())
}
