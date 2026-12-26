//! A person's marks: hate, stars given, albums and artists starred, things kept out of shuffle. Each is shown
//! at once and sent when the server can be reached (the core's outbox), as hearts are.

use std::sync::Arc;

use chorus_client_core::offline::Pin;
use chorus_client_core::writes::{Op, StarTarget};
use chorus_domain::like::Feeling;
use chorus_domain::queue::QueueOp;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_wire::per_user::TargetRef;

use crate::app::{Chorus, recording_of};
use crate::live::Live;
use crate::shelf::pin;
use crate::steer::Ask;
use crate::views::{Place, Trouble};

#[uniffi::export]
impl Chorus {
    /// Hate a song, or take it back.
    pub async fn hate(self: Arc<Self>, song: String, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let track = song.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let recording = recording_of(&live, track).await?;
            send(live, Op::Like { recording, feeling: on.then_some(Feeling::Hate) }).await
        })
        .await
    }

    /// Stars for a song, an album or an artist; 0 takes them away.
    pub async fn rate(self: Arc<Self>, place: Place, stars: u8) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let stars =
            if stars == 0 { None } else { Some(Stars::new(stars).ok_or_else(|| Trouble::of("1 to 5 stars."))?) };
        self.on_core(async move {
            let target = target(&live, &place).await?;
            send(live, Op::Rate { target, stars }).await
        })
        .await
    }

    /// Star an album or an artist.
    pub async fn star(self: Arc<Self>, place: Place, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let target = match pin(&place) {
            Some(Pin::Album(id)) => StarTarget::ReleaseGroup(id),
            Some(Pin::Artist(id)) => StarTarget::Artist(id),
            _ => return Err(Trouble::of("Only albums and artists are starred.")),
        };
        self.on_core(send(live, Op::Star { target, on })).await
    }

    /// Keep a song, an album or an artist out of shuffle and radio, or let it back in.
    pub async fn hide(self: Arc<Self>, place: Place, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let target = target(&live, &place).await?;
            send(live.clone(), Op::Exclude { target, scope: ExclusionScope::ShuffleRadio, on }).await?;
            turn_away(&live);
            Ok(())
        })
        .await
    }

    /// Turn an artist away, or take it back: never suggested, and out of shuffles, mixes and radios. Picked on
    /// purpose they still play.
    pub async fn refuse(self: Arc<Self>, artist: String, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let target = TargetRef::Artist(artist.parse().map_err(Trouble::of)?);
        self.on_core(async move {
            for scope in [ExclusionScope::Recommendations, ExclusionScope::ShuffleRadio] {
                send(live.clone(), Op::Exclude { target, scope, on }).await?;
            }
            turn_away(&live);
            Ok(())
        })
        .await
    }
}

/// What was turned away leaves the shuffle that plays. The server does it; without it, this phone.
fn turn_away(live: &Live) {
    if !live.away() {
        return;
    }
    let (queue, shelf) = (live.snapshots.borrow().queue.clone(), live.shelf());
    let entries: Vec<_> = queue.by_chance().iter().filter(|e| shelf.kept_out(e.track)).map(|e| e.id).collect();
    if !entries.is_empty() {
        live.ask(Ask::Edit(vec![QueueOp::Remove { entries }]));
    }
}

/// What a mark is put on.
pub async fn target(live: &Live, place: &Place) -> Result<TargetRef, Trouble> {
    match pin(place) {
        Some(Pin::Track(id)) => recording_of(live, id).await.map(TargetRef::Recording),
        Some(Pin::Album(id)) => Ok(TargetRef::ReleaseGroup(id)),
        Some(Pin::Artist(id)) => Ok(TargetRef::Artist(id)),
        Some(Pin::Playlist(_) | Pin::Loved) | None => Err(Trouble::of("That can't be marked.")),
    }
}

/// Show the mark, and send it. Without the server it waits; one the server refuses goes again, with the reason.
pub async fn send(live: Live, op: Op) -> Result<(), Trouble> {
    let client = live.session.client.clone();
    let queued = client.writes().queue(op).await;
    live.read_marks().await;
    let seq = queued.map_err(Trouble::of)?;
    if let Err(e) = client.send_writes().await {
        tracing::warn!(error = %e, "the mark waits");
    }
    let Some(why) = client.writes().why_refused(seq).await.map_err(Trouble::of)? else { return Ok(()) };
    live.read_marks().await;
    Err(Trouble::of(why))
}
