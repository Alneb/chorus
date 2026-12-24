//! Loves given by a MusicBrainz id only (ListenBrainz feedback): MusicBrainz tells the title and artist. From then on
//! they wait for their song and its stream like the loves known by their text.

use chorus_domain::entity::Recording;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::matching::MbRecording;
use chorus_domain::retry::RetryClass;
use chorus_store::{MbCached, Store};
use tracing::{debug, warn};

use super::musicbrainz::{RecordingLookup, SweepReport, library_link, recordings_together};
use super::{ScrobbleError, now};

/// Ids looked up together per user and pass: five requests, half of what the texts with an id get.
const BY_ID_PER_PASS: u32 = 250;

/// Ask MusicBrainz for the names of `user`'s loves that have none, together first; at most `limit` that this leaves
/// open are asked for one by one. Returns how many those were; the inner error is MusicBrainz being busy.
pub(super) async fn name_loves<L: RecordingLookup>(
    store: &Store,
    lookup: &L,
    user: UserId,
    limit: u32,
    r: &mut SweepReport,
) -> Result<Result<u32, String>, ScrobbleError> {
    let ids = store.loves_without_names(user, now(), BY_ID_PER_PASS).await?;
    let mut together = Vec::new();
    // One alone gains nothing here.
    if ids.len() > 1 {
        together = match recordings_together(lookup, &ids).await {
            Ok(hits) => hits,
            Err(busy) => return Ok(Err(busy)),
        };
    }
    let mut alone = 0;
    for id in ids {
        let hit = match together.iter().find(|h| h.mbid == id) {
            Some(hit) => Some(hit.clone()),
            None if alone >= limit => continue,
            None => {
                alone += 1;
                match recording_alone(lookup, id).await {
                    Ok(hit) => hit,
                    Err(busy) => return Ok(Err(busy)),
                }
            }
        };
        r.looked_up += 1;
        let named = hit.and_then(|h| ListenText::new(&h.artist, &h.title, None).ok().map(|text| (h, text)));
        if let Some((hit, text)) = named {
            r.matched += 1;
            r.linked += name(store, id, &hit, &text).await?;
        } else {
            r.no_match += 1;
            let mut tx = store.write().await?;
            let again = tx.put_mb_miss(&MessyKey::of_recording(id)).await?;
            tx.commit().await?;
            debug!(%id, again = again.0, "MusicBrainz: a loved song's id is unknown");
        }
    }
    Ok(Ok(alone))
}

/// The recording `id` is, if MusicBrainz has it; none when it refuses. The error is MusicBrainz being busy.
async fn recording_alone<L: RecordingLookup>(lookup: &L, id: Mbid<Recording>) -> Result<Option<MbRecording>, String> {
    match lookup.recording(id).await {
        Ok(hit) => Ok(hit),
        Err(e) if e.class == RetryClass::Permanent => {
            warn!(error = %e.message, "MusicBrainz refused a loved song's id; treated as unknown");
            Ok(None)
        }
        Err(e) => Err(e.message),
    }
}

/// Give everybody's loves of `id` its names, and link those whose song is here already. Returns how many were linked.
async fn name(store: &Store, id: Mbid<Recording>, hit: &MbRecording, text: &ListenText) -> Result<u32, ScrobbleError> {
    const WHY: &str = "loved by its MusicBrainz id";
    let key = text.key();
    // Another recording may have these names, and texts are matched to it: that answer stays.
    let known = matches!(store.mb_cached(&key).await?, Some(MbCached::Matched { .. }));
    let mut tx = store.write().await?;
    let loves = tx.name_loves(id, text).await?;
    if !known {
        tx.put_mb_match(&key, hit, 1.0, WHY).await?;
    }
    tx.commit().await?;

    let by_id = store.recording_by_mbid(hit.mbid).await?;
    let mut linked = 0;
    for (user, like) in loves {
        let mut song = by_id;
        if song.is_none() {
            song = store.link_of(user, &key).await?.map(|l| l.recording);
        }
        if song.is_none() {
            song = library_link(store, hit, 1.0, WHY).await?.map(|l| l.found.target);
        }
        if let Some(song) = song {
            let mut tx = store.write().await?;
            linked += u32::from(tx.link_like_found(user, like, song).await?);
            tx.commit().await?;
        }
    }
    Ok(linked)
}
