//! Playlists at ListenBrainz [G-069] (docs/design/SINKS-IMPORTS.md, "Playlists at ListenBrainz").
//!
//! * **Put there** ([`ListenBrainz::put`]): only by its owner's own choice, playlist by playlist, private unless
//!   they say otherwise. It is made at once, with their own scrobble account. From then on [`ListenBrainz::keep_up`]
//!   sends what changed here, and with it undoes what was changed there, except whether it is public.
//! * **Followed** ([`ListenBrainz::follow`]): a public playlist of anybody's becomes an external playlist here, its
//!   songs matched as any import's, read-only, and read again by [`ListenBrainz::refresh`]. It is asked for without
//!   an account and always from the configured server: a pasted address only gives the id.
//!
//! **Few calls:** a playlist is asked about only when its name or songs are not the ones last sent (a hash tells),
//! and one that fails waits longer each time. A pass ends when ListenBrainz says to wait or doesn't answer.

use std::collections::{HashMap, VecDeque};

use chorus_auth::seal::Sealer;
use chorus_domain::id::{PlaylistEntryId, PlaylistId, ScrobbleAccountId, UserId};
use chorus_domain::outbox::{AccountState, BaseUrl, FailureClass, Sink};
use chorus_domain::playlist::{Access, EntryHints};
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_providers::http::ProviderError;
use chorus_providers::listenbrainz::{ListenBrainz as Client, SentPlaylist};
use chorus_store::{
    Desired, EntryRow, NewEntry, PlaylistFollow, PlaylistOnLb, ReadAgain, SinkAccount, SinkNote, Store, StoreError,
};
use tracing::{info, warn};

use crate::error::ServiceError;
use crate::playlist_files::sync::{SyncError, match_hints};
use crate::playlist_files::{Format, read};
use crate::scrobble::now;
use crate::scrobble::resolve::FindCache;
use crate::services::{Services, write};

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
/// How often a followed playlist is read again, and one that is no longer there.
const REFRESH_MS: i64 = DAY_MS / 2;
const GONE_MS: i64 = 7 * DAY_MS;
/// How long after a failure it is tried again: twice as long each time, a day at most.
const RETRY_MS: i64 = 10 * MINUTE_MS;
/// At the next pass.
const SOON: UnixMs = UnixMs(0);
/// Followed playlists read in one pass.
const READ_AT_ONCE: u32 = 30;
/// Where followed playlists go, as the weekly ones do.
const FOLDER: &str = "ListenBrainz";
/// Characters of a playlist's name that are kept.
const LONGEST_NAME: usize = 200;
const PAGE: &str = "https://listenbrainz.org/playlist/";

/// One playlist at a time is written to ListenBrainz: the background's pass and a person's click would otherwise
/// both send the same songs.
static SENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Debug, thiserror::Error)]
pub enum LbError {
    #[error(transparent)]
    Service(#[from] ServiceError),
    #[error(transparent)]
    Match(#[from] SyncError),
    /// ListenBrainz refused or didn't answer; the text is for the person.
    #[error("{0}")]
    Away(&'static str),
}

impl From<StoreError> for LbError {
    fn from(e: StoreError) -> Self {
        Self::Service(e.into())
    }
}

fn refused(why: &str) -> LbError {
    LbError::Service(ServiceError::Refused(why.to_owned()))
}

const TOKEN_REFUSED: &str = "ListenBrainz refuses your token. Connect it again in Settings.";

/// What a failure is for the person who asked.
fn told(e: &ProviderError) -> &'static str {
    match (e.class, e.status) {
        (_, Some(401)) => TOKEN_REFUSED,
        (_, Some(403)) => "ListenBrainz says this playlist is of another account.",
        (RetryClass::RateLimited { .. }, _) => "ListenBrainz is busy. Try again in a minute.",
        (RetryClass::Transient, _) => "ListenBrainz does not answer. Try again later.",
        _ => "ListenBrainz refused the playlist.",
    }
}

/// The page of the playlist `id` there.
pub fn page_of(id: &str) -> String {
    format!("{PAGE}{id}")
}

/// The id in a playlist's address as people copy it.
fn id_in(address: &str) -> Option<String> {
    let rest = address.trim();
    let rest = rest.strip_prefix("https://").or_else(|| rest.strip_prefix("http://")).unwrap_or(rest);
    let (host, path) = rest.split_once('/')?;
    if !["listenbrainz.org", "www.listenbrainz.org", "beta.listenbrainz.org"].contains(&host) {
        return None;
    }
    let id = path.strip_prefix("playlist/")?.split(['/', '?', '#']).next()?;
    uuid(id)
}

/// An id as MusicBrainz and ListenBrainz write it.
fn uuid(id: &str) -> Option<String> {
    uuid::Uuid::parse_str(id.trim()).ok().filter(|id| !id.is_nil()).map(|id| id.to_string())
}

/// When what failed `failures` times is tried again.
fn retry_at(now: UnixMs, failures: u32) -> UnixMs {
    let wait = RETRY_MS.saturating_mul(1 << failures.saturating_sub(1).min(20));
    UnixMs(now.0 + wait.min(DAY_MS))
}

/// Playlists at ListenBrainz, with the people's own accounts.
#[derive(Debug, Clone, Copy)]
pub struct ListenBrainz<'a> {
    store: &'a Store,
    sealer: &'a Sealer,
    /// The server where new accounts go too.
    base: &'a BaseUrl,
}

impl<'a> Services<'a> {
    pub const fn listenbrainz(self, sealer: &'a Sealer, base: &'a BaseUrl) -> ListenBrainz<'a> {
        ListenBrainz { store: self.store, sealer, base }
    }
}

/// A playlist as it should be there.
struct Wanted {
    title: String,
    songs: Vec<String>,
    left_out: usize,
    hash: [u8; 32],
}

/// What a followed playlist's source answered: its songs, and who made it.
type Look = Result<Option<(Vec<Desired>, Option<String>)>, ProviderError>;

/// How sending a playlist ended.
enum Sent {
    Done(PlaylistOnLb),
    Failed(PlaylistOnLb, ProviderError),
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl ListenBrainz<'_> {
    /// Put `user`'s playlist on ListenBrainz with their account there, or say anew whether the one there is public;
    /// one that was deleted there is made again.
    pub async fn put(&self, user: UserId, playlist: PlaylistId, public: bool) -> Result<PlaylistOnLb, LbError> {
        self.owned(user, playlist).await?;
        let _one_at_a_time = SENDING.lock().await;
        let wanted = self.wanted(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
        if let Some(on) = self.store.playlist_on_lb(playlist).await?.filter(|on| !on.gone) {
            let account = usable(self.store.sink_account(on.account).await?)?;
            match self.send(&self.client(&account)?, &on, &wanted, Some(public), now()).await? {
                Sent::Done(on) if !on.gone => return Ok(on),
                Sent::Done(_) => {}
                Sent::Failed(_, e) => return Err(LbError::Away(told(&e))),
            }
        }
        self.make(user, playlist, &wanted, public).await
    }

    async fn make(
        &self,
        user: UserId,
        playlist: PlaylistId,
        wanted: &Wanted,
        public: bool,
    ) -> Result<PlaylistOnLb, LbError> {
        let from = self.store.playlist_place(playlist).await?.and_then(|p| p.source_uri);
        if from.is_some_and(|uri| uri.starts_with(PAGE)) {
            return Err(refused("This playlist comes from ListenBrainz."));
        }
        if wanted.songs.is_empty() {
            return Err(refused("None of its songs has a MusicBrainz id, and ListenBrainz takes no others."));
        }
        let mine = self.store.sink_accounts(user).await?;
        let mine = mine.into_iter().find(|a| a.protocol == Sink::ListenBrainz && a.base_url == *self.base);
        let account = usable(mine)?;
        let lb = self.client(&account)?;
        let sent = SentPlaylist { title: &wanted.title, public, songs: &wanted.songs };
        let remote = match lb.create_playlist(sent).await {
            Ok(id) => id,
            Err(e) => {
                self.note(&account, &e).await?;
                return Err(LbError::Away(told(&e)));
            }
        };
        let on = PlaylistOnLb {
            playlist,
            account: account.id,
            remote,
            public,
            sent: wanted.hash,
            sent_at: now(),
            songs: count(wanted.songs.len()),
            left_out: count(wanted.left_out),
            gone: false,
            failures: 0,
            failure: None,
        };
        let kept = write(self.store, async |tx| tx.put_playlist_on_lb(&on, SOON).await).await;
        if matches!(kept, Ok(true)) {
            info!(user = user.raw(), songs = on.songs, left_out = on.left_out, "a playlist was put on ListenBrainz");
            return Ok(on);
        }
        // Nothing here would know of it.
        if let Err(e) = lb.delete_playlist(&on.remote).await {
            warn!(user = user.raw(), error = %e, "a playlist stays at ListenBrainz that nothing here knows of");
        }
        kept?;
        Err(StoreError::NotFound("playlist").into())
    }

    /// Stop keeping `user`'s playlist at ListenBrainz; `delete` deletes it there too, and when that fails nothing
    /// changes.
    pub async fn take_off(&self, user: UserId, playlist: PlaylistId, delete: bool) -> Result<(), LbError> {
        self.owned(user, playlist).await?;
        let _one_at_a_time = SENDING.lock().await;
        let on = self.store.playlist_on_lb(playlist).await?.ok_or(StoreError::NotFound("playlist on ListenBrainz"))?;
        if delete && !on.gone {
            let account = usable(self.store.sink_account(on.account).await?)?;
            if let Err(e) = self.client(&account)?.delete_playlist(&on.remote).await {
                self.note(&account, &e).await?;
                return Err(LbError::Away(told(&e)));
            }
        }
        write(self.store, async |tx| tx.forget_playlist_on_lb(user, playlist).await).await?;
        Ok(())
    }

    /// Send what changed in the playlists that are kept at ListenBrainz. How many were sent.
    pub async fn keep_up(&self, at: UnixMs) -> Result<u32, LbError> {
        let (mut sent, mut clients) = (0, HashMap::<ScrobbleAccountId, Client>::new());
        for due in self.store.playlists_on_lb_due(at).await? {
            let _one_at_a_time = SENDING.lock().await;
            // As it is now: it may have been taken off, or its token refused, while the others were sent.
            let Some(on) = self.store.playlist_on_lb(due.playlist).await?.filter(|on| !on.gone) else { continue };
            let Some(wanted) = self.wanted(on.playlist).await? else { continue };
            // After a failure, what is there is not known.
            if wanted.hash == on.sent && on.failures == 0 {
                continue;
            }
            let Ok(account) = usable(self.store.sink_account(on.account).await?) else { continue };
            let lb = match clients.entry(account.id) {
                std::collections::hash_map::Entry::Occupied(c) => c.into_mut(),
                std::collections::hash_map::Entry::Vacant(c) => c.insert(self.client(&account)?),
            };
            match self.send(lb, &on, &wanted, None, at).await? {
                Sent::Done(on) => {
                    info!(playlist = on.playlist.raw(), gone = on.gone, "a playlist was sent to ListenBrainz");
                    sent += 1;
                }
                Sent::Failed(on, e) => {
                    warn!(playlist = on.playlist.raw(), error = %e, "a playlist could not be sent to ListenBrainz");
                    if e.class.retryable() {
                        break;
                    }
                }
            }
        }
        Ok(sent)
    }

    /// Make the playlist there what it is here, and keep how that went. `public`: only when somebody just said so.
    async fn send(
        &self,
        lb: &Client,
        on: &PlaylistOnLb,
        wanted: &Wanted,
        public: Option<bool>,
        at: UnixMs,
    ) -> Result<Sent, LbError> {
        let (on, due, failed) = match change(lb, &on.remote, wanted, public).await {
            Ok(Some(public)) => {
                let done = PlaylistOnLb {
                    public,
                    sent: wanted.hash,
                    sent_at: at,
                    songs: count(wanted.songs.len()),
                    left_out: count(wanted.left_out),
                    failures: 0,
                    failure: None,
                    ..on.clone()
                };
                (done, SOON, None)
            }
            Ok(None) => (PlaylistOnLb { gone: true, failures: 0, failure: None, ..on.clone() }, SOON, None),
            Err(e) => {
                if let Some(account) = self.store.sink_account(on.account).await? {
                    self.note(&account, &e).await?;
                }
                let failures = on.failures.saturating_add(1);
                let due = if let RetryClass::RateLimited { until } = e.class { until } else { retry_at(at, failures) };
                let failed = PlaylistOnLb { failures, failure: Some(told(&e).to_owned()), ..on.clone() };
                (failed, due, Some(e))
            }
        };
        write(self.store, async |tx| tx.put_playlist_on_lb(&on, due).await).await?;
        Ok(match failed {
            Some(e) => Sent::Failed(on, e),
            None => Sent::Done(on),
        })
    }

    /// Follow the public ListenBrainz playlist at `address`: a read-only playlist of `user`'s with its songs.
    pub async fn follow(&self, user: UserId, address: &str) -> Result<PlaylistId, LbError> {
        let id = id_in(address).ok_or_else(|| refused("This is not the address of a ListenBrainz playlist."))?;
        let address = page_of(&id);
        if self.store.has_playlist_from(user, &address).await? {
            return Err(LbError::Service(ServiceError::Conflict("You have this playlist already.".into())));
        }
        let found = self.anybody()?.playlist_with_names(&id).await.map_err(|e| {
            info!(error = %e, "a ListenBrainz playlist to follow could not be read");
            LbError::Away(match e.class {
                RetryClass::Permanent => "ListenBrainz did not give this playlist.",
                _ => told(&e),
            })
        })?;
        let Some((jspf, said)) = found else {
            return Err(refused("ListenBrainz has no public playlist at this address."));
        };
        let doc =
            read(Format::Jspf, jspf.as_bytes()).ok_or(LbError::Away("ListenBrainz did not give this playlist."))?;
        let entries = self.matched(doc.entries.into_iter().map(|e| e.hints)).await?;
        let due = UnixMs(now().0 + REFRESH_MS);
        let followed = write(self.store, async |tx| {
            let folder = tx.ensure_playlist_folders(user, &[FOLDER]).await?;
            let from = (address.as_str(), said.creator.as_deref());
            tx.follow_playlist(user, folder, from, &name_here(&said.title), &entries, due).await
        })
        .await?;
        info!(user = user.raw(), songs = entries.len(), "a ListenBrainz playlist is followed");
        Ok(followed)
    }

    /// Read the followed playlists whose turn it is again. How many changed.
    pub async fn refresh(&self, at: UnixMs) -> Result<u32, LbError> {
        let due = self.store.playlist_follows_due(at, READ_AT_ONCE).await?;
        if due.is_empty() {
            return Ok(0);
        }
        let (lb, mut changed) = (self.anybody()?, 0);
        for of in due {
            let found = self.look(&lb, &of).await?;
            let (failed, wait) = match &found {
                Ok(Some(_)) => (None, UnixMs(at.0 + REFRESH_MS)),
                Ok(None) => (None, UnixMs(at.0 + GONE_MS)),
                Err(e) => (Some(e), retry_at(at, of.failures.saturating_add(1))),
            };
            let news = match &found {
                Ok(Some((entries, creator))) => ReadAgain::There { entries, creator: creator.as_deref() },
                Ok(None) => ReadAgain::Gone,
                Err(_) => ReadAgain::Failed,
            };
            let seen = write(self.store, async |tx| tx.refresh_followed(&of, news, wait).await).await?;
            changed += u32::from(seen);
            if let Some(e) = failed {
                info!(playlist = of.playlist.raw(), error = %e, "a followed playlist could not be read; trying again later");
                if e.class.retryable() {
                    break;
                }
            }
        }
        Ok(changed)
    }

    /// A followed playlist's songs as its source has them now, those that are here already as they are, and who
    /// made it; `None`: it is no longer there.
    async fn look(&self, lb: &Client, of: &PlaylistFollow) -> Result<Look, LbError> {
        let Some(id) = id_in(&of.address) else { return Ok(Ok(None)) };
        let (jspf, said) = match lb.playlist_with_names(&id).await {
            Ok(Some(found)) => found,
            Ok(None) => return Ok(Ok(None)),
            Err(e) => return Ok(Err(e)),
        };
        let Some(doc) = read(Format::Jspf, jspf.as_bytes()) else {
            return Ok(Err(ProviderError::permanent("the playlist doesn't read as JSPF")));
        };
        let mut here = by_identity(self.store.playlist_entries(of.owner, of.playlist).await?);
        let (mut cache, mut songs) = (FindCache::default(), Vec::with_capacity(doc.entries.len()));
        for hints in doc.entries.into_iter().map(|e| e.hints) {
            let kept = hints.identity().and_then(|i| here.get_mut(&i)?.pop_front());
            songs.push(match kept {
                Some(e) => Desired::Keep(e),
                None => Desired::New(NewEntry { matched: match_hints(self.store, &hints, &mut cache).await?, hints }),
            });
        }
        Ok(Ok(Some((songs, said.creator))))
    }

    async fn matched(&self, songs: impl Iterator<Item = EntryHints>) -> Result<Vec<NewEntry>, LbError> {
        let (mut cache, mut out) = (FindCache::default(), Vec::new());
        for hints in songs {
            out.push(NewEntry { matched: match_hints(self.store, &hints, &mut cache).await?, hints });
        }
        Ok(out)
    }

    /// What `playlist` is to be there; `None` when it is gone.
    async fn wanted(&self, playlist: PlaylistId) -> Result<Option<Wanted>, LbError> {
        let Some(place) = self.store.playlist_place(playlist).await? else { return Ok(None) };
        let all = self.store.playlist_mbids(playlist).await?;
        let songs: Vec<String> = all.iter().filter_map(|m| uuid(m.as_deref()?)).collect();
        let mut hash = blake3::Hasher::new();
        for part in std::iter::once(&place.name).chain(&songs) {
            hash.update(part.as_bytes()).update(b"\n");
        }
        let left_out = all.len() - songs.len();
        Ok(Some(Wanted { title: place.name, left_out, hash: *hash.finalize().as_bytes(), songs }))
    }

    async fn owned(&self, user: UserId, playlist: PlaylistId) -> Result<(), LbError> {
        match self.store.playlist(user, playlist).await?.access {
            Access::Owner => Ok(()),
            _ => Err(StoreError::Forbidden("only its owner can do this").into()),
        }
    }

    fn client(&self, a: &SinkAccount) -> Result<Client, LbError> {
        let token = self.sealer.open_sink(a.user, a.protocol, &a.base_url, &a.sealed).map_err(|e| {
            warn!(account = a.id.raw(), error = %e, "a scrobble account's credential does not open");
            LbError::Away(TOKEN_REFUSED)
        })?;
        Client::new(a.base_url.as_str(), token).map_err(|e| LbError::Away(told(&e)))
    }

    /// Without an account: what is public.
    fn anybody(&self) -> Result<Client, LbError> {
        Client::new(self.base.as_str(), Secret::new(String::new())).map_err(|e| LbError::Away(told(&e)))
    }

    /// A refused token needs its owner: the account's alert says so. Another refusal is about the playlist only.
    async fn note(&self, account: &SinkAccount, e: &ProviderError) -> Result<(), LbError> {
        if e.status == Some(401) {
            let note = SinkNote::Failed { class: FailureClass::Auth, text: e.message.clone() };
            write(self.store, async |tx| tx.note_sink_result(account.id, account.generation, &note).await).await?;
        }
        Ok(())
    }
}

/// The account, when it can be written with.
fn usable(account: Option<SinkAccount>) -> Result<SinkAccount, LbError> {
    let why = match account {
        Some(a) if a.enabled && a.state == AccountState::Active => return Ok(a),
        Some(a) if a.enabled => TOKEN_REFUSED,
        Some(_) => "Your ListenBrainz account is off in Settings.",
        None => "Connect your ListenBrainz account in Settings first.",
    };
    Err(LbError::Service(ServiceError::Conflict(why.into())))
}

/// Ask what the playlist `id` is there and change it where it isn't `wanted`. Whether it is public now; `None`:
/// there is no such playlist any more.
async fn change(lb: &Client, id: &str, wanted: &Wanted, public: Option<bool>) -> Result<Option<bool>, ProviderError> {
    let Some(there) = lb.playlist_there(id).await? else { return Ok(None) };
    let public = public.unwrap_or(there.public);
    lb.change_playlist(id, &there, SentPlaylist { title: &wanted.title, public, songs: &wanted.songs }).await?;
    Ok(Some(public))
}

/// The entries that are here, by what they say their song is; one that is there twice twice, in order.
fn by_identity(entries: Vec<EntryRow>) -> HashMap<String, VecDeque<PlaylistEntryId>> {
    let mut out: HashMap<String, VecDeque<PlaylistEntryId>> = HashMap::new();
    for e in entries {
        if let Some(identity) = e.hints.identity() {
            out.entry(identity).or_default().push_back(e.id);
        }
    }
    out
}

/// A name from there as playlists here can have it: they are files too.
fn name_here(title: &str) -> String {
    let name: String = title.replace('/', "∕").replace('\0', "").trim().chars().take(LONGEST_NAME).collect();
    if name.trim().is_empty() { FOLDER.to_owned() } else { name }
}

#[cfg(test)]
mod tests;
