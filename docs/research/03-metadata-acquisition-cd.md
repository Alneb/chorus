# Research 03: metadata APIs, acquisition, taggers, lyrics, CD, desktop features (2026-12-08)

_A web research pass made in session 001. "(unverified)" marks licences that came from packagers or mirrors rather than the project's LICENSE file._

## 1. Metadata APIs
- **Spotify Web API** (what changed most):
  - **2024-11-27:** new and dev-mode apps lost Related Artists, Recommendations, Audio Features/Analysis, Featured/Category playlists, previews and algorithmic playlists ([blog](https://developer.spotify.com/blog/2024-11-27-changes-to-the-web-api), [TechCrunch](https://techcrunch.com/2024/11/27/spotify-cuts-developer-access-to-several-of-its-recommendation-features)).
  - **2025-05-15:** extended access is only for "established, scalable" apps ([blog](https://developer.spotify.com/blog/2025-04-15-updating-the-criteria-for-web-api-extended-access)).
  - **2026-02-11:** dev mode **needs Premium** and allows at most 5 users. Batch gets, top tracks, new releases, categories and `/users/{id}/playlists` are gone; `popularity`/`label`/`followers` removed; search is capped at 10 results per page; playlists only when the user owns them ([migration guide](https://developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide)). `external_ids` (ISRC) came back in March 2026.
  - **2026-07-23:** quota per developer account ([blog](https://developer.spotify.com/blog/2026-07-23-web-api-quota-updates)).
  - **For chorus:** the owner has no Premium, so **no Spotify API**. Use the account-data export instead (library, playlists, extended streaming history), and resolve Spotify links through the public page/oEmbed.
  - Spotify has taken down rippers (SpotiFLAC, 2026-10).
- **MusicBrainz:** 1 req/s per IP, a contact User-Agent is required, no key ([rate limits](https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting)). Crates: `musicbrainz_rs` (MIT, 0.9) and the `_nova` fork.
  The Cover Art Archive has no rate limit. The LB Labs mbid-mapping endpoints were removed (AI scrapers).
  **Picard** is GPL-2.0-or-later; its 3.0 matcher (Oct 2026) is the one to port.
- **Last.fm:** needs a key; error 29 when rate-limited; commercial use needs permission ([ToS](https://www.last.fm/api/tos)).
- **Discogs:** 60/min with a token, 25 without.
- **Deezer:** the public catalogue (`/track`, `/album`, `/artist`, `/search`) works without a key and carries `isrc`. Test the `/track/isrc:` route live. New app registration has been closed since 2025.
- **iTunes Search:** no key, ~20 calls/min. **TIDAL:** official JSON:API, catalogue via client credentials. **Qobuz:** no public API.
- **Wikidata/Wikipedia:** User-Agent required, 2026 rate limits. **fanart.tv:** project key, plus a personal key for faster new images, keyed by MBID. **TheAudioDB:** test key "123" at 30/min.
  **Genius:** no lyrics in its API. **AcoustID:** free for non-commercial use.

## 2. Acquisition
- **yt-dlp** (Unlicense): since 2025.11 it needs a JS runtime (Deno by default; **the owner uses QuickJS**: `--js-runtimes quickjs`) plus the `yt-dlp-ejs` component.
  PO tokens via bgutil/`rustypipe-botguard` are optional; the owner reports they are not needed.
- **Rust YouTube Music:** **[RustyPipe](https://codeberg.org/thetadev/rustypipe)** (GPL-3): search, albums, artists, radio, lyrics, charts. It replaces the Python ytmusicapi helper. Also `ytmapi-rs` (used by youtui).
- **Bandcamp:** no official API. `iliana/bandcamp-dl` handles purchases (licence to check). coldstore has its own purchases code.
- **SoundCloud:** scdl is **GPL-2.0-only, so don't port it**. Since v3 it just wraps yt-dlp, so call yt-dlp directly. SoundCloud moved to OAuth 2.1.
- **Soulseek:** slskd (AGPL-3.0), soularr (GPL-3.0, unverified), the [Nicotine+ protocol doc](https://nicotine-plus.org/doc/SLSKPROTOCOL.html).
- **spotDL** (MIT): its matcher is worth porting. **Lidarr** (GPL-3+): metadata server rebuilt in Aug 2025; plugins (Tubifarry) need nightly.
- **streamrip** (GPL-3; Qobuz/Tidal/Deezer) and deemix (mostly broken): they break those services' ToS. **Off by default, the owner's decision.**

## 3. Taggers and libraries
- **beets** (MIT): musicbrainz, discogs, spotify, deezer, lastgenre (genre tree reworked in 2.4), lyrics, fetchart, chroma, replaygain, autobpm.
- **OneTagger** (Rust, GPL-3): Beatport, Traxsource, Juno, Discogs, MusicBrainz, Spotify, Bandcamp matchers.
- lofty (MIT/Apache, 0.23), symphonia (MPL-2.0, 0.6 restructured in 2026), ebur128 (MIT) for ReplayGain 2.

## 4. Lyrics
- **lrclib**: free, line-synced.
- **Musixmatch**: the free tier is partial; word-level "richsync" exists.
- **NetEase YRC / QQ QRC**: word-level; parse with `amll-lyric` (TTML/YRC/QRC) and `lyric-decoder` (MIT).
- **LyricsPlus** (unofficial); Apple TTML needs a developer token.
- **Storage:** internally as TTML or enhanced LRC.

## 5. CD playback and ripping
- **Licences:** libcdio (GPL-3+), libcdio-paranoia (GPL-3), libdiscid (LGPL-2.1+). Avoid the original cdparanoia (licence unclear).
- **Rust crates:**
  - `libcdio-sys` 3.0 (paranoia, CD-TEXT);
  - `cd-da-reader` 1.0 (pure Rust, cross-platform);
  - `discid` (LGPL; MCN/ISRC);
  - **`cdtoc`** (WTFPL: AccurateRip, CDDB, CTDB and MusicBrainz IDs).
- **Rippers:** whipper (GPL-3), **cyanrip** (LGPL-2.1+, AccurateRip v1/v2), CTDB (LGPL client, public-domain database).
- **Players:** Strawberry plays CDs through GStreamer and scrobbles them.
- **Design (adopted):**
  1. read the TOC and compute the disc ID;
  2. look it up in MusicBrainz (CD-TEXT as fallback);
  3. play through paranoia (desktop) or a server drive;
  4. scrobble with recording MBIDs;
  5. verified rip → FLAC/Opus.

## 6. Desktop features
| Feature | Crate / tool | Licence / notes |
|---|---|---|
| MPRIS / media keys | mpris-server, souvlaki | MPL, MIT |
| Discord presence | filthy-rich, PresenceForge | MIT |
| Scrobbling | rustfm-scrobble, `listenbrainz` | MIT, MIT |
| Chromecast | rust_cast, cast-sender, fcast-sender-sdk | |
| UPnP/DLNA | rupnp | MIT/Apache |
| AirPlay | no Rust sender found | |
| Snapcast | JSON-RPC on :1705, plus a Rust port | GPL-3 |
| Visualiser | projectM 4 | LGPL-2.1, dynamic linking |
| Gapless, crossfade, EQ | built on symphonia | |

## Licence flags
- **Don't port:** scdl (GPL-2.0-only).
- **Check first:** original cdparanoia, Tubifarry, iliana/bandcamp-dl, LyricsPlus.

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
