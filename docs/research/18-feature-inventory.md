# 18 — Missing features and API inventory (Subsonic coverage, comparable servers)

The owner's order for session 015 (line A): after the measurement scripts, "the missing features
and API inventory", every finding registered in [GAPS.md](../GAPS.md). The plan, roadmap and design
docs are already covered: `gaps.py --check` requires every gap marker there to carry an id, so this
inventory looks *outside* our own docs, at two references:

1. **The OpenSubsonic API**: every endpoint of the spec against chorus's dispatcher
   (`crates/chorus-subsonic/src/lib.rs`, `Method::parse`).
2. **Comparable servers**: features users of Navidrome, Jellyfin, gonic, Ampache, Funkwhale,
   Lyrion and Plex/Plexamp take for granted, against chorus's native API (151 operations,
   `docs/api/openapi.json`) and the gap registry.

**New ids:** G-242 – G-255 (14). Everything else found already had an id; this doc names it.

## 1. OpenSubsonic endpoints

Source: the endpoint index at opensubsonic.github.io/docs/endpoints/ (read 2026-12-11; the old
netlify address redirects there): 87 endpoints in 16 categories, 11 extensions (API Key
Authentication, getPodcastEpisode, HTTP form POST, Index based Queue, Playback Report, Song
Lyrics, Sonic similarity, Top songs by artist ID, Transcode Offset, Transcoding, and the template).
The table is generated from that list and `Method::parse`, so a built endpoint cannot be listed
as missing.

**87 endpoints: 28 built, 56 missing, 3 won't** (26/58 when this was written; `tokenInfo` and `getUser` were built the same day).

| Category | Endpoint | chorus |
|---|---|---|
| bookmarks | `createBookmark` | missing [G-030] |
| bookmarks | `deleteBookmark` | missing [G-030] |
| bookmarks | `getBookmarks` | missing [G-030] |
| bookmarks | `getPlayQueue` | missing [G-153] |
| bookmarks | `savePlayQueue` | missing [G-153] |
| bookmarks | `getPlayQueueByIndex` | missing [G-153] |
| bookmarks | `savePlayQueueByIndex` | missing [G-153] |
| browsing | `getMusicFolders` | built |
| browsing | `getIndexes` | missing [G-243] |
| browsing | `getMusicDirectory` | missing [G-243] |
| browsing | `getGenres` | built (session 017, G-245) |
| browsing | `getArtists` | built |
| browsing | `getArtist` | built |
| browsing | `getAlbum` | built |
| browsing | `getSong` | built |
| browsing | `getVideos` | missing [G-141] |
| browsing | `getVideoInfo` | missing [G-141] |
| browsing | `getArtistInfo` | built (session 017, G-247) |
| browsing | `getArtistInfo2` | built (session 017, G-247) |
| browsing | `getAlbumInfo` | built (session 017, G-247) |
| browsing | `getAlbumInfo2` | built (session 017, G-247) |
| browsing | `getSimilarSongs` | missing [G-248] |
| browsing | `getSimilarSongs2` | missing [G-248] |
| browsing | `getTopSongs` | missing [G-248] |
| browsing | `getSonicSimilarTracks` | missing [G-036] |
| browsing | `findSonicPath` | missing [G-036] |
| chat | `getChatMessages` | won't (owner, 2026-12-11): deprecated in practice; no client in research/07 uses it |
| chat | `addChatMessage` | won't (owner, 2026-12-11): same |
| internet radio | `getInternetRadioStations` | missing [G-123] |
| internet radio | `createInternetRadioStation` | missing [G-123] |
| internet radio | `updateInternetRadioStation` | missing [G-123] |
| internet radio | `deleteInternetRadioStation` | missing [G-123] |
| jukebox | `jukeboxControl` | missing [G-122] |
| lists | `getAlbumList` | built [G-244] |
| lists | `getAlbumList2` | built |
| lists | `getRandomSongs` | built [G-246] |
| lists | `getSongsByGenre` | built (session 017, G-245) |
| lists | `getNowPlaying` | missing [G-249] |
| lists | `getStarred` | built |
| lists | `getStarred2` | built |
| media annotation | `star` | built |
| media annotation | `unstar` | built |
| media annotation | `setRating` | built |
| media annotation | `scrobble` | built |
| media annotation | `reportPlayback` | missing [G-249] |
| media library scanning | `getScanStatus` | built [G-218] |
| media library scanning | `startScan` | built [G-218] |
| media retrieval | `stream` | built |
| media retrieval | `download` | built |
| media retrieval | `hls` | missing [G-141] |
| media retrieval | `getCaptions` | missing [G-141] |
| media retrieval | `getCoverArt` | built |
| media retrieval | `getLyrics` | built |
| media retrieval | `getLyricsBySongId` | built |
| media retrieval | `getAvatar` | won't (owner, 2026-12-11): no user images in chorus; clients fall back to initials |
| playlists | `getPlaylists` | built |
| playlists | `getPlaylist` | built |
| playlists | `createPlaylist` | built |
| playlists | `updatePlaylist` | built |
| playlists | `deletePlaylist` | built |
| podcast | `getPodcasts` | missing [G-124] |
| podcast | `getNewestPodcasts` | missing [G-124] |
| podcast | `getPodcastEpisode` | missing [G-124] |
| podcast | `refreshPodcasts` | missing [G-124] |
| podcast | `createPodcastChannel` | missing [G-124] |
| podcast | `deletePodcastChannel` | missing [G-124] |
| podcast | `deletePodcastEpisode` | missing [G-124] |
| podcast | `downloadPodcastEpisode` | missing [G-124] |
| searching | `search` | built [G-244] |
| searching | `search2` | built [G-244] |
| searching | `search3` | built |
| sharing | `getShares` | missing [G-031] |
| sharing | `createShare` | missing [G-031] |
| sharing | `updateShare` | missing [G-031] |
| sharing | `deleteShare` | missing [G-031] |
| system | `ping` | built |
| system | `getLicense` | built |
| system | `getOpenSubsonicExtensions` | built |
| system | `tokenInfo` | built (session 015) [G-242] |
| transcoding | `getTranscodeDecision` | missing [G-251] |
| transcoding | `getTranscodeStream` | missing [G-251] |
| user management | `getUser` | built, own user only (session 015) [G-250] |
| user management | `getUsers` | missing [G-250] |
| user management | `createUser` | missing [G-250] |
| user management | `updateUser` | missing [G-250] |
| user management | `deleteUser` | missing [G-250] |
| user management | `changePassword` | missing [G-250] |

### What the missing endpoints mean for real clients

Ordered by how much a client notices (from the client survey in [07-m3-clients](07-m3-clients.md)
and the clients' own behaviour; G-233 checks Symfonium and Feishin for real before the deploy):

- **Cheap, and clients call them on startup or often:**
  - `tokenInfo` [G-242]: the API-key extension's own check. chorus accepts `apiKey` but lacks the
    endpoint that says whose key it is.
  - `getUser` [G-250]: most clients read their own roles (scrobbling, download, playlist).
  - `getRandomSongs` [G-246]: the "shuffle all" and random-mix button in every client.
  - `getAlbumList`, `search2` [G-244]: the non-ID3 forms, which the ID3 handlers can serve.
  - ~~`getScanStatus`, `startScan`~~ [G-218], built in session 017.
- **Needed by whole client families:**
  - `getIndexes`, `getMusicDirectory` [G-243]: folder-mode clients (DSub, Ultrasonic and others)
    browse only this way.
  - `getGenres`, `getSongsByGenre` [G-245]: genre browsing; built in session 017.
  - `savePlayQueue`, `getPlayQueue` [G-153]: resuming on another device.
- **Metadata the server already has, or will:**
  - `getArtistInfo2`, `getAlbumInfo2` [G-247]: biography, images, MusicBrainz links, similar artists.
  - `getTopSongs`, `getSimilarSongs2` [G-248]: from listens and the artist graph (G-181).
  - `getNowPlaying`, `reportPlayback` [G-249]: devices already report what they play.
- **Deferred by the owner, with ids already:** bookmarks (G-030), shares (G-031), jukebox
  (G-122), internet radio (G-123), podcasts (G-124), video (G-141), sonic similarity (G-036).
- **Won't** (owner, 2026-12-11): the chat pair, `getAvatar`.

## 2. Comparable servers

From each project's documentation and feature list as known to the author (not re-verified this
session; the projects' licences and designs are in [00-existing-systems](00-existing-systems.md)
and [02-servers-scrobblers-recommenders](02-servers-scrobblers-recommenders.md)). Only features at
least two of them ship are listed. chorus's column says *built*, or the gap that tracks it.

| Feature | Who ships it | chorus |
|---|---|---|
| Web player | all | G-200, G-202 (web, M6) |
| Smart playlists (rules) | Navidrome, Jellyfin, Ampache, Plex | G-117 |
| Instant mix / radio from a song or artist | Jellyfin, Plexamp, Navidrome (via similar songs), Lyrion | G-248 (+ G-181, G-036) |
| Artist biography and images | Navidrome, Jellyfin, Plex, Ampache | G-247 (+ G-057) |
| Genre browsing | all | G-245 (+ G-057) |
| Folder browsing | Navidrome, gonic, Ampache, Lyrion | G-243 |
| ReplayGain / loudness | Navidrome, Jellyfin, Plexamp, gonic | G-010 |
| Gapless, crossfade | Plexamp, Lyrion, Jellyfin clients | G-011, G-114 |
| Transcoding with negotiation | all | device stream quality built; G-251 (the OpenSubsonic extension), G-092 (cache budget) |
| Public share links | Navidrome, Jellyfin, Ampache, Funkwhale | G-031 |
| Multi-user with per-user libraries | Navidrome, Jellyfin, Ampache, Plex | users built; G-041 (per-user folders) |
| Library watching (rescan on change) | Navidrome, Jellyfin, Plex, gonic | G-253 |
| Scheduled scans | Navidrome, Jellyfin, Plex | G-092 |
| Album / playlist download as one archive | Navidrome, Jellyfin, Ampache | G-252 |
| Scrobbling to Last.fm / ListenBrainz | Navidrome, Jellyfin (plugin), gonic, Ampache | built (sinks); G-234 (Last.fm without Pro) |
| Lyrics (synced) | Navidrome, Jellyfin, Plexamp | built (fetch, Subsonic); TUI/web display tracked in CAPABILITIES.md |
| Podcasts | Jellyfin, Ampache, gonic, Lyrion | G-124 (deferred) |
| Internet radio | Navidrome, Ampache, Lyrion, gonic | G-123 (deferred) |
| Jukebox (the server plays) | Ampache, gonic, Lyrion (its core) | G-122 |
| UPnP/DLNA server, Sonos | Jellyfin, Plex, Lyrion, Ampache | G-254 (deferred) |
| Chromecast | Jellyfin, Plex, Lyrion (plugin) | G-233 (signed stream URLs checked with Cast) |
| Sleep timer, equalizer, playback speed (client) | Plexamp, Symfonium, Jellyfin clients | G-255 |
| Tag editing | Ampache, Jellyfin (metadata only), Plex (metadata only) | G-190, G-191 (writing to files), edits built |
| Federation (ActivityPub) | Funkwhale | not proposed: one household, no gap |
| Audiobooks | Jellyfin, Plex | not proposed: owner said "music only" (session 008), later deferred podcasts only. Ask before registering |

## What chorus has that these don't

This is why the inventory reads as a long missing list. It is measured against seven
mature servers, while chorus's own features are mostly ones they lack:
- the listen history as data, with links to the library and undo;
- the two-layer queue shared across devices;
- copies and editions of a song;
- per-entity history and undo of edits;
- the discovery tier;
- the catalogue.

The capability matrix ([design/CAPABILITIES.md](../design/CAPABILITIES.md)) tracks those features
across layers.

- Discovery streams skip non-music video parts with SponsorBlock [G-256] (owner, 2026-12-11).
- Listens keep where they were played (ListenBrainz `origin_url`, `music_service`) [G-257] (owner, 2026-12-11).

_Updated in session-015 — 2026-12-11._
_Updated in session-016 — 2026-12-11._

_Updated in session-017 — 2026-12-12 (Subsonic scans built: G-218)._
_Updated after session-017 — 2026-12-12 (genres built)._
_Updated after session-017 — 2026-12-12 (artist and album info built)._
