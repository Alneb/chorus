# One catalogue: owned and streamed music as one thing

The owner, 2026-12-14 (binding): "I want a Spotify-like experience where local songs are
indistinguishable from remote ones, metadata works perfectly, and remotes as well, and in the UI it's
all seamless and there is no apparent difference between the two." Their answers of the same day,
restated here because public docs can't link the private notes:

- **One page per thing.** An album, artist or song has one page, whether its files are here, it
  streams, or both.
- **No "Not in your library" lists.** A playlist, history row, like or suggestion that names a song
  shows it as a normal row: cover, album, artist links, play.
- **Owned vs streamed** is at most a small mark in the format column, plus an "Owned only" filter in
  every list.
- **Metadata on the fly, cached.** A song known only by name (a listen, a playlist line, a like) is
  identified against the providers when first shown or in the background (most played first); the
  answer is kept in the database, so the next view is instant.
- **Unsure** = the best guess plays, with a small "?" that opens the alternatives; the answer a
  person gives is remembered.
- **Every version on the song page**; a **partly owned album** shows the whole album; **artist
  pages** are chorus's own, merged from every source; search shows each artist and album once.
- Clear-cut "same song?" cases are decided by chorus, never asked.

This file is the audit (§1–§2), the prior art (§3), the target model (§4), the gaps ranked (§5),
the plan and what was built (§6), decisions and their why (§7), questions for the owner (§8).

## Contents
1. [What exists](#1-what-exists)
2. [The audit: every surface](#2-the-audit-every-surface)
3. [Prior art](#3-prior-art)
4. [The target model](#4-the-target-model)
5. [The gaps, ranked](#5-the-gaps-ranked)
6. [The plan, and what was built](#6-the-plan-and-what-was-built)
7. [Decisions and why](#7-decisions-and-why)
8. [Questions for the owner](#8-questions-for-the-owner)

## 1. What exists

**The store is already one catalogue.** The MusicBrainz-shaped model (IDENTITY.md §1) has one
`recording` per song with any number of `copy` rows: a library file, a cached stream, or a remote
stream (`copy.provider` + `provider_ref`). A provider's song that somebody plays, loves or
playlists is **materialised** (`POST /api/discover/materialise`, chorus-store `remote.rs`): it gets a
recording, a release, a track and a remote copy, with the provider's title, artists, album, year,
length and cover. From then on it is a `TrackDto` like any other: it queues, plays, is loved,
playlisted, downloaded, scrobbled, and opens the same song page (with every version,
`/api/library/recordings/{id}/versions`). `TrackDto.streamed` names the provider when no file is
here; the web shows a small stream mark in the format column (`SongTable.svelte`, `format.ts
streams()`). The library's lists (Albums, Artists, Songs) leave such rows out (`owned`), as the
owner decided on 2026-12-13: a song that is not here as a file shows under Loved songs, playlists
and history, not under Songs.

**What is not one thing yet is everything before materialising**, and what the wire carries about it:

| Thing | Wire type today | What it lacks |
|---|---|---|
| A library or materialised song | `TrackDto` | nothing (the one row) |
| A provider's search row | `RemoteHitDto` | no place until played: no heart, no menu, no song page |
| A song on an album's full list | `FullTrackDto` + `PlayWithDto` (`ours` / `hit` / `find`) | the same, for `hit` and `find` |
| A playlist line | `EntryDto`: `track` or only `hints` (text) | when unmatched: no cover, album, links; listed apart, after the matched ones |
| A listen | `ListenDto`: text + `recording` uid | **no track at all**: no cover, no album or artist link, play needs a second request |
| A like | `LikeDto`: text + `recording` uid | no track; **no web page lists likes** |
| An album not here | `FullAlbumDto`, `AlbumCardDto`, `SuggestedAlbumDto` | a second album page (`/found/album/…`) unless some song is here |
| An artist not here | `FullArtistDto`, `DiscoverArtist` | a second artist page (`/found/artist/…`) unless the library knows them |

**The lookups remember the outcome, not the answer.** `playlist_entry_lookup` (migration 0002) and
`listen_lookup` (0003) keep *when* chorus looked and *how it ended* (`found`, `unsure`,
`no_result`…). A sure answer is kept through materialising and linking. An **unsure** answer keeps
nothing: the offers are thrown away, the next view shows the bare text again, and the "best guess"
is only made in the browser when somebody clicks (and lost on reload).

## 2. The audit: every surface

Checked in the code on 2026-12-14 (web pages, the DTOs behind them, client-core and the TUI where
they share DTOs). "Same" means a materialised stream and a file show and act alike there.

| Surface | Owned | Streamed (materialised) | Name only (not identified, or unsure) |
|---|---|---|---|
| **History** (`History.svelte`, `ListenDto`) | title links to the song page; **no cover, no album or artist link** | the same | plain text; a click looks it up (a wait), the best guess plays once and is forgotten |
| **Playlist** (`Playlist.svelte`, `EntryDto`) | rows in `SongTable` | same (stream mark) | **a separate list after the matched rows**, out of the playlist's order, with its own row component (`Match` → `StreamRow`); a guess lives in the browser only |
| **Loved songs** (`LikeDto`) | **no page lists likes in the web** (only the heart on rows and the journal under History → Marks) | – | – |
| **Search** (`Search.svelte`) | `SongTable` | the providers' songs in a **second list below** (`Streams` → `StreamRow`), deduplicated against the library's | – |
| **Album** (`Album.svelte` vs `Found.svelte`) | one page; a partly owned album lists every song (`ListedSongs`) | **an album with no song here opens `/found/album/…`**, a different page with fewer actions (no stars, editions, about, keep-here) | its songs are `find` rows |
| **Artist** (`Artist.svelte` vs `FoundArtist.svelte`) | one page, owned and found albums in the same shelves (cf7d680c) | an artist the library doesn't know opens `/found/artist/…`, a thinner page (no picture, biography, related) | – |
| **Song** (`Song.svelte`) | one page with every version | the same | none until identified |
| **Home / Discover** (`Shelf` kinds) | `AlbumCard`, `SongTable` (rediscover) | – | suggested albums are `FoundCard`s; suggested songs are `ListedSongs` rows |
| **Statistics** (`/api/listens/{songs,albums,artists}`) | ranked | ranked once linked | **left out of the top lists** (counted in the totals only) |
| **Queue / now playing** (`player`) | track ids | the same | must be materialised first (done on play) |
| **Tidy up** | – | – | unsure texts are questions only where a person must decide (owner: clear-cut cases decided by chorus) |
| **TUI / client-core** | `TrackDto` mirror | the same | playlist entries' hints; listens' text |

Metadata per kind (what a streamed song has once materialised): title, artists, album, year,
length, cover, codec and bitrate (once resolved) — **yes**; track number — only when it came from an
album's list; genres — **no** (nothing tags a stream); lyrics — the same lookup as owned songs (by
text); loudness — measured once it plays (G-361).

Actions per kind: like, rate, add to playlist, queue, go to album/artist, download — **the same**
once a track exists (`ui/actions.ts songMenu` takes tracks). Before that, a name-only row offers
only "play" (which identifies it) and "say which song it is".

## 3. Prior art

What each system does with "owned" versus "streamed" (from their public documentation and the
behaviour of the apps; nothing copied — Spotify, Apple Music and Plex are proprietary, inspiration
only):

| System | Model | How owned vs streamed shows | What we take / avoid |
|---|---|---|---|
| **Spotify** | one catalogue; "Local Files" is a separate playlist; a local file matched to a catalogue track shows as that track | local files have a grey "local" look and fewer actions (no radio, no share) | **take**: one row type, one page per catalogue entity. **avoid**: local files as second-class |
| **Apple Music** (with iCloud Music Library) | one library; catalogue songs "added" join it; matched uploads point at the catalogue item | a cloud / download icon only; the "Downloaded" filter | **take**: the mark-plus-filter answer the owner chose ("Owned only"); "add" = a place, not a file |
| **Plex / Plexamp** (with TIDAL, until 2024) | streamed albums merged into artist pages beside owned ones | a small TIDAL mark on cards and rows | **take**: merged artist pages with a per-card mark |
| **Navidrome**, **Jellyfin**, **Feishin**, **Supersonic** | the library only (Subsonic / Jellyfin APIs); nothing streams from outside | – | nothing to take for remote; their flat album lists are why the Subsonic-shaped routes stay (API-LIBRARY-MODEL.md) |
| **Symfonium** (Android) | several servers and providers merged into one local index; duplicates folded by tags | a per-source badge, optional | **take**: one index on the client fed by many sources; **avoid**: merging by tags alone (wrong merges) |
| **MusicBrainz** entity model | recording / release / release group / artist; any number of external URLs per entity | – | **taken already**: the store's schema; a provider's stream is one more *source* of a recording, not a second entity |
| **beets** | the library database is the catalogue; MusicBrainz candidates scored, best match applied above a threshold, asked below | – | **take**: "sure above a threshold, a person below"; the candidates are kept while a person decides |

The common lesson: **the entity is one, its sources are many, and the difference is a mark, not a
row type.** chorus's store already follows it; the remaining work is to make the *names that are not
yet entities* (listens, playlist lines, likes, provider rows) carry an entity answer — sure, a guess,
or "not known yet" — so every list renders one row.

## 4. The target model

**One entity per kind** (recording, release group/release, artist) with **sources attached**
(copies: files, streams). Already built in the store.

**One row per kind on the wire.** A song is a `TrackDto` wherever chorus knows which song it is.
Where a list holds something that *names* a song (a listen, a playlist line, a like), the row carries
one answer, typed so that the illegal mixes can't be written:

```rust
// chorus-wire song.rs
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SongIs {
    /// chorus knows the song and something plays it: here as a file, or streamed.
    Sure { track: Box<TrackDto> },
    /// Nobody is sure. The best guess plays; `others` are what else it could be (the guess first).
    Guess { track: Box<TrackDto>, others: Vec<RemoteHitDto> },
    /// chorus knows the song, and nothing plays it now (its file went, no stream is kept).
    Silent { recording: RecordingUid },
    /// Not identified yet. `lookup`: how the last try ended; absent while never tried.
    Unknown { lookup: Option<StreamLookup> },
}
```

`ListenDto`, `LikeDto` and `EntryDto` gain `song: SongIs`. The web builds every list from it:
`Sure` and `Guess` are ordinary `SongTable` rows (a guess with its "?"), `Unknown` is a row with what
the text says and is identified on play. The older fields (`EntryDto.track`, `recording`) stay for
the TUI and client-core, which read them today; `song` is the one the web reads.

**Remote metadata resolved and cached.** A guess is kept in the database exactly like a sure answer
is: the best guess is materialised (it gets a recording, a release, a track and a remote copy, so it
has a cover, album, artists and length) and remembered per subject with the alternatives (migration
`0005_song_guess.sql`: `entry_guess` per playlist entry, `text_guess` per user and listen text). A
person's answer ("It's right", or another choice) turns the guess into a link and drops it.
Statistics, scrobble forwarding and likes follow **links only**, never guesses: a wrong guess must
not land in somebody's ListenBrainz or their top songs.

## 5. The gaps, ranked

**The owner's order (2026-12-14):** everything matters, but **starting music** and **everywhere** come
first. *Starting music* = one tap to something good (home/Discover, radio, suggestions, weekly
playlists, shuffle), and a streamed song starts as fast and as reliably as an owned one. *Everywhere*
= the same catalogue data works in the desktop and Android apps (Tauri: they reuse `web/` and
client-core), offline included. Then *owning it* (a like downloads, playlists as files), then
*finding things* (search, artist and album pages).

What that means for this work:
- **Starting music.** A name-only row that is looked up only when tapped waits seconds (a provider
  search, then a resolve). Keeping guesses and sure answers *ahead of the tap* (background sweeps, the
  rows on screen) turns every row into a track that plays at once, like an owned one. Still open: the
  Discover shelves "Songs to try" (`FullTrackDto` with `find`) are looked up only on tap (gap 12), and
  stream start speed itself is REFACTOR-discovery-speed's.
- **Everywhere.** `SongIs` is a wire type in chorus-wire, so client-core and the Tauri apps read the
  same answer; the apps run the same web pages. The mirror keeps `EntryDto`/`LikeDto` documents with the
  field (offline: what the last sync brought; an offline-made entry or like is `silent` until the next
  sync). Still open: client-core's own views and the TUI don't read `song` yet (gap 13).

The gaps, by that order and then by what the owner sees daily:

| # | Gap | Where | Weight |
|---|---|---|---|
| 1 | History rows have no cover, album or artist link; a played-elsewhere song is text | `ListenDto` | daily, every row |
| 2 | Unsure answers are forgotten: the "?" and best guess vanish on reload; the next view is bare text again | lookups, `EntryDto`, `ListenDto` | daily: playlists and history are full of them |
| 3 | Playlist songs not identified are listed apart, out of the playlist's order | `Playlist.svelte` | daily |
| 4 | No Loved songs list in the web (the owner's 2026-12-13 decision names it as *the* place for loved songs not owned) | `LikeDto`, web | daily |
| 5 | Name-only rows are identified on click only in History; playlists rely on the hourly sweep | web, sweeps | each first view |
| 6 | An album with no song here opens a second page (`/found/album`) with fewer actions | `Found.svelte` | weekly |
| 7 | An artist the library doesn't know opens a thinner page (`/found/artist`) | `FoundArtist.svelte` | weekly |
| 8 | Search lists the providers' songs in a second table under the library's | `Search.svelte`, `Streams.svelte` | daily, cosmetic |
| 9 | Top songs/albums/artists leave out listens not linked (counted in the totals) | stats SQL | weekly |
| 10 | Streamed songs have no genres | metadata | rare |
| 11 | Likes by text only have no guess (they have no text key on the wire) | `LikeDto` | rare |
| 12 | Discover's "Songs to try" are looked up only when tapped (a wait before the first note) | `FullTrackDto` `find` | daily, *starting music* |
| 13 | client-core's views and the TUI ignore `song` (History and playlists there show text for streamed songs) | client-core, TUI | *everywhere* |

## 6. The plan, and what was built

Each step compiles, is tested and is committed on its own (branch of session 022).

1. **This document** (audit, prior art, model).
2. **Rows carry the song** — `SongIs` on `ListenDto`, `LikeDto`, `EntryDto`, from one helper that
   maps recordings to playable tracks; History rows get covers, album and artist links, and play
   without a second request. (Gaps 1, and the data for 4.)
3. **Guesses are kept** — migration 0005; the playlist and listen lookups (background and on click)
   materialise the best guess and keep it with the alternatives; a person's choice links and drops
   it. Playlist guesses join the song table in their place with a "?"; History shows them as songs.
   (Gap 2, most of 3.)
4. **Loved songs** — a web page listing every like as a song row, owned, streamed or by name.
   (Gap 4.)
5. **Identified on view** — the playlist page asks for the songs on screen that were never looked up.
   (Gap 5.)
6. Later, in this order: one album page for albums with no song here (6), one artist page (7), one
   song list in search (8), stats over guesses' links once confirmed (9).

Status of each step: see §6a, kept current as commits land.

### 6a. Built

The first agent of session 022 wrote steps 2–5 in one go and was stopped (Claude Code restarted)
before committing; the code was saved as a WIP commit, then compiled, tested, merged with `main`
(the UI interactions work: one action model, selection, drag) and split into these commits by a
rescue agent the same day:

| Step | State | What the person gets | Commit |
|---|---|---|---|
| 1. This document | done | – | `8c3fea2f` |
| 2. Rows carry the song | **done** | `SongIs` on `ListenDto`, `LikeDto`, `EntryDto` (chorus-api `song.rs`, one helper `Songs` for all three); History rows have a cover, album and artist links, and play without a second request | server: `eceebcac`; web: `d90284a9` |
| 3. Guesses are kept | **done** | migration `0005_song_guess.sql` (`entry_guess`, `text_guess`, both followed by merges); the sweeps and on-demand lookups materialise the best guess (cover kept) with its alternatives, kept unsigned and signed on every read; a playlist guess plays in its own place with a "?"; History shows a guess as a song with a "?"; a person's answer links/matches it | `eceebcac`, `d90284a9` |
| 4. Loved songs | **done, partly** | Library → Loved songs: every loved song that plays (owned or streamed), Play, Shuffle, "Owned only". Likes by name only are a plain list under the table (gap 11: no guess for them) | `6179cc2f` |
| 5. Identified on view | **done** | History and a playlist look up the rows on screen never looked up (ten per visit), then show the answer | `d90284a9` |

Tests: `tests/it/links.rs` (a listen is `sure` with a streamed track, `guess` with signed
alternatives, `unknown` with `no_result`), `tests/it/playlists.rs` (an unsure line keeps its guess,
the sweep doesn't ask again, a person's match makes it sure), `discover/hits.rs` (kept rows come back
and sign again).

**What the UI agent asked of the data model** (REFACTOR-ui-interactions), and where this branch is:

| Ask | Covered? |
|---|---|
| `ListenDto` carries the song as a full track row (cover, album id, artist id) when linked | **yes**: `song: {kind: "sure", track}` (a `TrackDto`) |
| `PlayingNow` carries the song as a full track row | **no**: `PlayingNow` is still text (left, 2 below) |
| One row type for songs not yet placed in the library, so they use the main song list | **in part**: a guess is a `TrackDto` in `SongTable`; a name nobody has looked up or found (`unknown`, `silent`) is still a separate row (`Match`, Loved's list) (left, 1 below) |
| Found-album cards carry a release id | **no** (left, 4 below) |

**Left, ranked** (by the owner's order: starting music, everywhere, then the rest):

1. **Unknown rows in their place** (gap 3's rest, G-372): a playlist line or a like nobody could
   identify is listed after the song table. Needs a row in `SongTable` that is not a `TrackDto` (a
   "name only" row: title, artist, a play that identifies) — the UI agent's "one row type" ask.
2. **`PlayingNow` with the track** (UI ask): `NowOut.playing` gains `song: SongIs` from the same
   `Songs` helper; History's "now playing" line then gets a cover and links.
3. **Discover's "Songs to try" placed ahead of the tap** (gap 12, *starting music*): sweep or
   look up on view like playlists, so the first note doesn't wait for a provider search.
4. **client-core and the TUI read `song`** (gap 13, *everywhere*): History and playlists there still
   show text for streamed songs; the mirror stores the field already (an offline-made like or entry
   is `silent` until the next sync).
5. **Found-album cards carry a release id** (UI ask), then one album page for albums with no song
   here (gap 6, G-373) and one artist page (gap 7).
6. Likes by text only get a guess (gap 11: the like needs a text key on the wire).
7. One song list in search (gap 8, G-374); stats over confirmed links (gap 9); streamed genres (10).

## 7. Decisions and why

- **Keep the store's model; change the wire.** The store already holds one recording with many
  sources, which is the shape every system in §3 converged on. What differs is only what the API says
  about *names not yet linked*. Rebuilding the store would cost weeks and change nothing visible.
- **`SongIs` is an enum, not more optional fields.** `track: Option` + `guess: Option` + `lookup:
  Option` allows eight combinations of which four are nonsense (a sure track *and* a guess). The enum
  allows exactly the four that exist, and both Rust (exhaustive `match`) and TypeScript (a tagged
  union) make every client handle each.
- **Additive, not breaking.** `EntryDto.track` and `recording` stay: the TUI, client-core's mirror
  and the offline outbox read them, and two other agents work in the same tree today.
- **A guess is materialised.** Its cover, album and length then come from the same place a sure
  answer's do (one code path, one cache, no second "guess" DTO), and playing it needs no further
  request. The cost is a hidden recording per unsure name, a few rows each; they are never listed.
- **Guesses never count.** Statistics, scrobble forwarding and likes follow links only. The owner's
  "the answer remembered" is the person's answer; a guess is a display and playback hint until then.
- **The alternatives are kept unsigned** (the provider's row as stored text) and signed again on
  every read, because a hit's signature lives 24 hours and the guess lives until somebody answers.

## 8. Questions for the owner

1. **Loved songs not owned — in Songs too?** The 2026-12-13 answer says they show only under Loved
   songs (and playlists, history); "one catalogue" could be read as putting them in Songs with the
   stream mark, behind the "Owned only" filter. *Recommendation: keep the 2026-12-13 answer* (Songs
   = what is here; the filter already exists for the other lists). Built that way.
2. **Do guesses count in statistics?** *Recommendation: no* (above): a wrong guess in "top songs"
   or at ListenBrainz is worse than a missing one. Built that way.

_Written in session-022 — 2026-12-14._
_Updated in session-022 — 2026-12-14 (built: steps 2–5; left, ranked)._
