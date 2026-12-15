# Credits and borrowed code

chorus is AGPL-3.0-or-later. It reuses code and designs from other projects under licences that
allow it (AGPL-3.0, GPL-3.0, LGPL with dynamic linking, MPL-2.0, MIT, Apache-2.0, BSD, WTFPL).
GPL-2.0-*only* code and non-commercial licences are excluded. For every file copied from elsewhere:
the original copyright and licence notice stays at its top, the file is marked as modified, and it is
listed below **when it lands**. Designs and API contracts that were reimplemented, not copied, are
listed separately. Licences were checked on 2026-12-08 ([research/](research/)); re-check a project's
LICENSE file at the moment code is copied.

## Code copied (with notices)
| File in chorus | From | Licence | Since |
|---|---|---|---|
| `crates/chorus-domain/src/name.rs` | coldstore `backend/src/music/naming.rs` (our own project) | ours | M0 |
| `crates/chorus-api/src/client_addr.rs` (the right-to-left `X-Forwarded-For` walk) | fileparty `crates/fp-auth/src/client_ip.rs` (the owner's project) | AGPL-3.0-or-later | M1 (session 004) |
| `extract/src/chorus_extract/items.py` (YouTube Music row normalisation: artists, album, duration, the kind of a search row) | coldstore `runtime/music/ytm_helper.py` (the owner's project) | ours | M8 (phase B1, session 013) |

- **Atlas** (same author, AGPL-3.0-or-later): the CI layout and its measured cache design: `docs/scripts/ci-annotate.mjs` (adapted from `scripts/dev/ci-annotate.mjs`: chorus's gate stages instead of Atlas's verdict table, no Playwright parser), `.github/actions/rust-cache` (sccache per crate, `~/.cargo` per runner image), `.github/actions/system-libs` (cached .debs, apt timeouts), the image workflow's registry layer cache and thin-LTO-on-push, the Dependabot policy.

## Planned sources (copied in later milestones; licence to re-check at copy time)
| What | Project | Licence (2026-12-08) | Milestone |
|---|---|---|---|
| OpenSubsonic request/response types, tag identity model, tests | [nghe](https://github.com/vnghia/nghe) | AGPL-3.0 | M1 |
| `.nsp` smart playlist format, scrobble agents | [Navidrome](https://github.com/navidrome/navidrome) | GPL-3.0 | M1–M2 |
| Subsonic spec structs | [gonic](https://github.com/sentriz/gonic) | GPL-3.0 | M1 |
| Range streaming, indexing | [Polaris](https://github.com/agersant/polaris) | MIT | M1 |
| Listen schema pattern, importers | [Koito](https://github.com/gabehf/Koito) | MIT | M2 |
| Dedup and "real scrobble" heuristics | multi-scrobbler | MIT | M2 |
| Normalisation and splitting rules | [Maloja](https://github.com/krateng/maloja) | GPL-3.0 | M2 |
| MSID idea, reports, radio pipelines | [Alistral](https://github.com/RustyNova016/Alistral) | MIT | M2, M9 |
| Wrapped / card ideas | [listendeck](https://github.com/snw-mint/listendeck) | GPL-3.0 | M6 |
| Sonic analysis (dependency) | bliss-audio | GPL-3.0-only (combinable with AGPL) | M9 |
| Text-to-music embeddings | LAION CLAP weights | CC0 / Apache-2.0 | M9 |
| Discovery fetch/match | Explo | MIT | M8 |
| Stream extraction (a Python dependency of the `chorus-extract` sidecar) | [yt-dlp](https://github.com/yt-dlp/yt-dlp), [yt-dlp-ejs](https://github.com/yt-dlp/ejs) | Unlicense | M8 (phase B1) |
| YouTube Music metadata (sidecar dependency) | [ytmusicapi](https://github.com/sigma67/ytmusicapi) | MIT | M8 (phase B1) |
| JS runtime for yt-dlp's challenge solver | [QuickJS-ng](https://github.com/quickjs-ng/quickjs) 0.18.0 (`qjs` shipped in the image) | MIT | M8 (phase B1) |
| Native YouTube Music search (`stream::innertube`) | request shape and parsing rules ported from [ytmusicapi](https://github.com/sigma67/ytmusicapi) | MIT | M8 (session 014) |
| CSV → YouTube Music matching rules (name + duration within 3 s) | [spotify_to_ytmusic](https://github.com/sigma67/spotify_to_ytmusic) | MIT | M8 (phase B7) |
| The search corpus tool (live captures + replay) | coldstore `tools/music-ytm-corpus.py` (our own project) | ours | M8 (phase B5) |
| ListenBrainz personalised playlist sync (createdfor → JSPF → resolve, weekly folders) | tuna `src/sync.rs` (the owner's project) | ours | M8 (phase B10) |
| Song-to-song audio features, optional | [bliss-rs](https://github.com/Polochon-street/bliss-rs) | GPL-3.0 (combinable with AGPL) | M9 |
| Release radar design | muspy | AGPL | M10 |
| YouTube Music client | RustyPipe | GPL-3.0 | M4–M5 |
| Matchers | spotDL (MIT), Picard 3 (GPL-2.0-or-later), OneTagger (GPL-3.0), beets plugins (MIT) | | M4–M5 |
| Soulseek | slskd (AGPL-3.0), soularr (GPL-3.0) | | M5 |
| CD | cdtoc (WTFPL), discid (LGPL), cyanrip (LGPL-2.1+) | | M13 |
| Android base | [Subtracks](https://github.com/austinried/subtracks) | GPL-3.0 | M11 |

## Development tools (not shipped)
- **jscpd** 5.4.3 (MIT, github.com/kucherenko/jscpd), pinned in `docs/scripts/jscpd/`: the copied-code detector behind `docs/scripts/duplicates.py` (session 015, the owner's choice over a home-made finder).

## Crates used for security-sensitive work (dependencies, not copied code)
| What | Crate | Licence | Since |
|---|---|---|---|
| Password hashing (argon2id, PHC strings) | [argon2](https://github.com/RustCrypto/password-hashes) (RustCrypto) | MIT OR Apache-2.0 | M1 (session 004) |
| Password prompt without echo (`chorusd user passwd`) | [rpassword](https://github.com/conradkleinespel/rpassword) | Apache-2.0 | M1 (session 004) |
| OIDC client (discovery, PKCE, ID-token checks) | [openidconnect](https://github.com/ramosbugs/openidconnect-rs) | MIT | M1 (session 001) |
| Sealing stored service credentials (XChaCha20-Poly1305 AEAD) | [chacha20poly1305](https://github.com/RustCrypto/AEADs) (RustCrypto) | Apache-2.0 OR MIT | M2 (session 004) |
| Form/query decoding of Last.fm-style `/2.0/` requests | [serde_urlencoded](https://github.com/nox/serde_urlencoded) | MIT OR Apache-2.0 | M2 (session 004) |

## Designs learned from (no code copied)
- Scrobbles (docs/design/SCROBBLES.md §Prior art), session 004: Maloja (GPL-3.0) for splitting a looped play into several listens; multi-scrobbler (MIT) for duplicate windows (exact/close/"during" a track) and reading recent listens before submitting; Koito and Tapedeck for the ListenBrainz-compatible base URLs clients expect; Web Scrobbler (MIT) for which responses it treats as success; Navidrome (GPL-3.0) for `submission=false` as now playing only.
- Navidrome's reverse-proxy header trust (`ReverseProxyUserHeader` + whitelist) and its 0.65 cross-site advisory: chorus's `proxy-header` mode (docs/design/AUTH.md §Prior art).
- Jellyfin's per-user lockout, as a counter-example: chorus limits per (username, peer) instead of disabling accounts.
- Koito's history importers (MIT, `internal/importer/*.go`): the input shapes and Spotify field names for chorus's importers; its whole-file decodes, integer `listened_at` and `trackdone`-only Spotify rule were deliberately not followed (docs/design/SINKS-IMPORTS.md §Prior art).
- File formats read at their source, no code copied: listenbrainz-server's `background/export.py` (GPL-2.0-or-later; the export zip and line format), Maloja's `export.py` / `sqldb.py` (GPL-3.0; the export keys).
- Per-user sink credentials (docs/design/SCROBBLES.md §"Sink accounts"), session 004: Navidrome (GPL-3.0) `core/agents/session_keys.go` + `adapters/lastfm/agent.go`: credentials per user in a properties table, and dropping a rejected Last.fm session key only if it is still the current one (compare-and-delete); chorus keeps the idea as an account *generation* and seals the credential instead of storing it plain. multi-scrobbler (MIT): the Last.fm web-auth flow and its notes on free API keys and the two-week scrobble window.
- Playlist hand-over (docs/design/API-SURFACE.md §Handing a playlist over), session 012: Google Drive's ownership transfer (the previous owner stays an editor); Navidrome (GPL-3.0) admins changing a playlist's owner; Nextcloud's `occ files:transfer-ownership`. Config-locked settings (docs/design/SETTINGS.md §The flag locks the mode): GitLab's settings locked by an instance administrator, shown disabled naming who locked them; Grafana's database settings silently overriding its config file, as the failure avoided.
- pylast (Apache-2.0): cross-check of Last.fm's error codes and which are retryable; rustfm-scrobble (MIT): `format` stays out of the Last.fm signature.

- **M3 client-core and TUI** (research/07, 2026-12-09; no code copied): the outbox **admission policy** as an exhaustive match on the API error (the owner's ferrowarden, `docs/REFACTOR-offline-writes.md`); `Silent`/`Wav` audio outputs for headless checks (the owner's nitro-saga `poke-audio`); one action table behind the keymap file, help page and palette (spotify-player, MIT; jellyfin-tui's keymap semantics, GPL-3.0; rmpc, BSD-3-Clause); tuna's views, keys and lessons (the owner's project).
- **TUI redesign** (session 012; design/TUI.md §Redesign, no code copied): tuna (the owner's) for the cover panel on every screen, querying the terminal before raw mode and the accent from the cover (its single-most-vivid-pixel pick replaced by chroma-weighted hue bins); rmpc (BSD-3-Clause) for an art pane beside lists and clearing the image area when the art changes or a popup opens; spotify-player (MIT) for centred popups and seeking by clicking the progress bar; ncspot (BSD-2-Clause) for the status bar with the progress in the middle and mouse on lists; termusic (GPL-3.0) for the image protocol as a config key with an automatic default. WCAG 2.x relative luminance and contrast ratio (W3C) for the accent's contrast floor.
- **TUI cover art fixes** (session 012, design/TUI.md §Cover art "What was wrong", no code copied): ratatui-image's own `Picker` source and compatibility matrix (MIT; read to learn why Konsole got half-blocks: it blacklists sixel when `KONSOLE_VERSION` is set) and its 13.0 release candidate's notes on the two Konsole bugs; yazi's image adapters (MIT) for recognising terminals from the environment (`KONSOLE_VERSION`, `TERM`) when the graphics query isn't decisive; tuna's track view (the owner's) for the lyrics-above-spectrum split on Now playing (lyrics `Min(3)`, a blank row, an 8-row spectrum); mpv-mpris and other local-file players for publishing `mpris:artUrl` as a `file://` URL of an image file with its real extension.
- **Synced lyrics** (session 012; design/LYRICS.md §2, no code copied): tuna and coldstore (the owner's) for the source order sidecar → tag → LRCLIB, the instrumental verdict, the `[length:]` trap and "current line = last stamp reached, a little early"; Navidrome (GPL-3.0) for matching sidecars by the audio file's name and a configurable source list; Jellyfin (GPL-2.0-only: behaviour only) for lyrics as a provider.
- **Server cover art** (session 012, design/COVER-ART.md, no code copied): Navidrome (GPL-3.0) for knowing from the scan which track carries embedded art and for a size-bounded image cache; Jellyfin (GPL-2.0-only, design only) for extracting embedded images once into its own directory keyed by the source file's version; beets (MIT) for choosing the front cover by picture type; coldstore's `music/art.rs` (the owner's) for sidecar-or-embedded and its note that thumbnails belong in a disk cache keyed like the entry. Libraries: [lofty](https://github.com/Serial-ATA/lofty-rs) (MIT OR Apache-2.0) reads the embedded pictures of every container; [image](https://github.com/image-rs/image) 0.25 (MIT OR Apache-2.0) now also in chorus-services, to sniff picture types and make the JPEG thumbnails.
- **First sync speed (session 012; design/MIRROR.md §"First sync speed and progressive display"):** the N+1 cure as in graphql/dataloader (MIT) and Rails' `preload` (collect a page's ids, load each relation once, assemble); a total on the first snapshot page as Navidrome's native API (`X-Total-Count`, GPL-3.0) and Jellyfin's `/Items` (`TotalRecordCount`, GPL-2.0: behaviour only) send one; per-category counts while a first copy runs as Symfonium shows them (proprietary: behaviour only). No code copied.
- **Shuffle** (session 012–013; design/SHUFFLE.md, research/14-shuffle.md; the algorithms built in `chorus-domain/src/shuffle.rs`, no code copied; the generator is the `rand_pcg` crate, MIT OR Apache-2.0): Spotify's engineering posts "How to shuffle songs?" (2014; spreading an artist's songs by offsets) and "Fewer Repeats" (2025); Martin Fiedler's Balanced Shuffle (2007; padding and column merging, measured as an alternative); Fisher–Yates / Durstenfeld for pure random; Efraimidis–Spirakis weighted sampling without replacement (one sort over exponential keys −ln(U)/w) for the weighted order; iTunes Smart Shuffle, MPD, mpv, foobar2000, Winamp and tuna (the owner's) for behaviour at repeat and skip.
- **Tag writer, renamer and reorganiser** (session 013, design/TAGS-AND-RENAMER.md and research/15; design only, no code copied): MusicBrainz Picard (GPL-2.0-or-later) for its documented tag mapping table (restated as chorus' typed mapping), `ARTIST` printed + `ARTISTS` names, "move additional files" and the Windows-compatibility option; beets (MIT) for path formats chosen by the first matching query, `%aunique`, its default path sanitising and `beet move --pretend`; Mp3tag (proprietary; inspiration only) and puddletag (GPL-3.0) for previewed multi-file edits with "keep" and undo; foobar2000's title formatting (proprietary; inspiration only) for the optional `[ ]` group; Lidarr (GPL-3.0) for fixed naming tokens checked when saved; f2 and brename (MIT) for dry-run by default, the named conflict categories and an undo log of renames; lofty (MIT OR Apache-2.0, already a dependency) read for its write options and per-format limits.

- **Discovery design** (session 013; docs/design/DISCOVERY.md, research/13-discovery.md; designs only, no code copied): ListenBrainz's Spark ALS recommendations, session-based similar artists, similar users and fresh releases (listenbrainz-server, GPL-2.0-or-later: behaviour and API contracts only); troi's personalised playlists and LB Radio (GPL-2.0-only: inspiration only); Spotify's published "many candidate sources, one ranker" approach; Hu, Koren & Volinsky's implicit-feedback ALS and maximal marginal relevance (Carbonell & Goldstein) for diversity; Explo (MIT) and tuna (ours) for LB recommendations in a self-hosted player; muspy (AGPL) and Lidarr import lists (GPL-3.0) for release-radar follows; bandcamp-fetch (MIT) for the shapes of Bandcamp's discover and fan-collection endpoints; AudioMuse-AI (AGPL-3.0) and Essentia (AGPL-3.0; models CC BY-NC-SA, optional only) for sonic similarity on a self-hosted server; the Rust `yt-dlp` crate (GPL-3.0-only) for verifying a release's SHA-256 before installing it, and Android/ChromeOS A/B updates for the canary-then-swap-then-rollback scheme; Every Noise at Once for genre neighbourhoods.
- **Artist and album information, covers and portraits** (session 017; docs/design/ARTIST-INFO.md, COVER-ART.md; no code copied): the **Cover Art Archive** (MetaBrainz and the Internet Archive; covers belong to their owners), **fanart.tv** (community art, by its API with the server's own key), **Wikidata** (CC0), **Wikipedia** (texts CC BY-SA 4.0, shown with their page) and **Wikimedia Commons** (each picture under its own licence, shown with its author). Fetched by each server for its own use. Navidrome (GPL-3.0) for the ordered list of info sources.
- **Audio identification** (session 017; docs/design/FINGERPRINTS.md; no code copied): **Chromaprint** (`fpcalc`, LGPL-2.1, run as a separate program) and the **AcoustID** web service by Lukáš Lalinský, free for non-commercial use.
- **Genres** (session 017; docs/design/GENRES.md; no code copied): beets' `lastgenre` (MIT) for tags mapped onto a canonical list, Navidrome (GPL-3.0) for separators in file tags. Genre names and votes come from MusicBrainz (supplementary data, CC BY-NC-SA 3.0), fetched by each server for its own use and never shipped.
- **Metadata design** (session 016; docs/design/METADATA.md §16; design only, no code copied): beets (MIT) for the autotagger's weighted distance, recommendation levels and sources as plugins, and `lastgenre`'s canonical genre tree; MusicBrainz Picard (GPL-2.0-or-later; porting allowed) for release scoring, preferred types/countries and clustering by quorum; the MusicBrainz server (GPL-2.0-or-later) for the entity model and edit history as provenance; Lidarr (GPL-3.0) and Navidrome (GPL-3.0) for edition rules and ordered info agents; Jellyfin (GPL-2.0, inspiration only) for locked fields and provider order; Roon and Plex (proprietary, inspiration only) for "prefer file / prefer service" per field group; OneTagger (GPL-3.0) for per-platform matchers; truth discovery (TruthFinder; Dawid–Skene) for source reliability; W3C PROV for the claim's shape.

- **Cohesion measure (`docs/scripts/cohesion.py`, session 015).** LCOM4: M. Hitz and B. Montazeri, "Measuring Coupling and Cohesion in Object-Oriented Systems" (1995): cohesion as the number of connected components of methods linked by shared fields and calls, adapted from a class to a Rust file. Louvain: V. Blondel, J.-L. Guillaume, R. Lambiotte, E. Lefebvre, "Fast unfolding of communities in large networks" (2008), reimplemented in ~40 lines (stdlib only, as the gate's scripts are; networkx, BSD-3, was the alternative). Modularity and its null model: M. Newman, "Modularity and community structure in networks" (2006); the bipartite configuration-model shuffle follows the same idea for significance. No code copied.

- **Change coupling and hotspots (`docs/scripts/coupling.py`, session 015).** Adam Tornhill's code-maat (GPL-3, Clojure) and "Your Code as a Crime Scene" (2015): coupling degree = shared commits / average revisions, its min-revs / min-shared / max-changeset filters, and commits × size hotspots. Reimplemented in Python from the description; no code copied.
- **Cyclomatic complexity (`docs/scripts/complexity.py`, session 015).** Thomas McCabe, "A Complexity Measure" (1976), counted with lizard's rules (Terry Yin, MIT): one per branch keyword, match arm and boolean operator, warning past 15. Reimplemented on the shared lexer; no code copied. `?` left out on purpose (Rust's error propagation).

## Reimplemented from specifications (no code copied)
- ListenBrainz API (`/1/submit-listens`, `validate-token`, `user/{u}/listens`, `user/{u}/playing-now`): request shapes, limits and error texts from its documentation (ListenBrainz server is GPL-2.0-or-later; behaviour studied, no code used). Session 004.
- Last.fm scrobble API 2.0 (`auth.getMobileSession`, `track.scrobble`, `track.updateNowPlaying`, error and ignored codes) from its documentation (via the lastfm-docs mirror). Session 004.
- OpenSubsonic API and extensions (spec: Apache-2.0).
- LRC (the de-facto format: stamps, ID tags, `[offset:]`, enhanced word stamps), OpenSubsonic `songLyrics` (`getLyricsBySongId`, structured lyrics) and classic `getLyrics`, and the LRCLIB API (`/api/get`, its User-Agent request and rate notes): the lyrics parser, the Subsonic answers and `chorus_providers::lrclib` (session 012). [lofty](https://github.com/Serial-ATA/lofty-rs) (MIT OR Apache-2.0) reads the embedded lyrics tags, `SYLT` included.
- Likes and deletes (docs/design/SCROBBLES.md §Likes and deletes), session 004: ListenBrainz feedback API (`recording-feedback`, `get-feedback`) and `delete-listen` contracts from its docs (GPL-2.0-or-later server; behaviour only); NaviSync (MIT) for the need to mirror stars as Last.fm loves (no code); Navidrome (GPL-3.0) for star = heart semantics; lofty (MIT/Apache-2.0) also writes the e2e test's WAV tags.
- Matching and link management (docs/design/SCROBBLES.md §Matching, §Link management), session 004 (overnight), designs reimplemented, no code copied: the ListenBrainz MBID mapper (`mbid_mapper.py`, `matcher.py`; GPL-2.0-or-later) for the folding, the Levenshtein quality classes (exact / ≤ 2 / ≤ 5 edits), detuning ("feat.", brackets, " - ") and the no-match backoff (1 day doubling to 32); Picard (GPL-2.0-or-later) for weighted field similarity that skips missing fields and its 30 s length score; beets (MIT) for the track-length grace and 30 s maximum; Alistral (MIT) for `listens unlinked` (grouped by text, counted) and `wrong-mapping` (text-vs-recording similarity with a whitelist, our "confirm"); Koito (MIT) for MusicBrainz behind an interface with a mock and a rate-limited queue; musicbrainz_rs (MIT) for the JSON shapes (not used as a dependency: SCROBBLES.md says why). MusicBrainz web service rules (1 request/s, User-Agent with a contact, 503) from its documentation.
- [strsim](https://github.com/rapidfuzz/strsim-rs) (MIT): Levenshtein distance and normalised similarity in `chorus_domain::matching`.
- [caseless](https://github.com/unicode-rs/rust-caseless) (MIT): full Unicode case folding in `chorus_domain::key` (name keys, session 005). The splitter's rules (`chorus_domain::split`) follow MusicBrainz's artist-credit model and Picard/beets behaviour as described in research/09 (design only, no code copied).
- ListenBrainz client side: `submit-listens` (`single`, `import`, `playing_now`), `delete-listen`, `feedback/recording-feedback`, `validate-token`, the `X-RateLimit-*` headers (`chorus-providers::listenbrainz`).
- Last.fm 2.0 web service: `track.scrobble`, `track.updateNowPlaying`, `track.love`/`unlove`, web auth (`auth.getToken`/`auth.getSession`), `user.getRecentTracks`, the `api_sig` recipe (`chorus-providers::lastfm`).
- RFC 8628 (OAuth 2.0 device authorization grant) for native pairing. Prior art surveyed, no code copied: GitHub's device flow (code format), Jellyfin Quick Connect, plex.tv/link, TV device logins, Tailscale login links (docs/design/AUTH.md §"Device logins").

## Libraries doing protocol work behind our adapters
- [openidconnect](https://github.com/ramosbugs/openidconnect-rs) (MIT): the browser login, ID-token verification, and the TUI's IdP device grant (`chorus-client-core::login::Idp`).
- [reqwest](https://github.com/seanmonstar/reqwest) (MIT OR Apache-2.0): the HTTP client of `chorus-providers` (no redirects, timeouts, rustls).
- [zip](https://github.com/zip-rs/zip2) (MIT): reading ListenBrainz export archives; [httpdate](https://github.com/pyfisch/httpdate) (MIT OR Apache-2.0): `Retry-After` dates; [chrono](https://github.com/chronotope/chrono) (MIT OR Apache-2.0): Spotify's RFC 3339 times; [md-5](https://github.com/RustCrypto/hashes) (MIT OR Apache-2.0): Last.fm signatures.
- LB Radio prompt grammar (troi is GPL-2.0-only, so its code is **not** used).
- **Playlists (A5, session 006; research/11):** [xspf](https://crates.io/crates/xspf) (MIT) reads and writes XSPF behind `chorus_services::playlist_files::xspf`; [fractional_index](https://github.com/jamsocket/fractional_index) (MIT) gives `playlist_entry.sort_key` (`chorus_domain::playlist::SortKey`). M3U8 and JSPF are our own code (the `m3u` crate drops comment lines). Case-folded path matching follows Navidrome's M3U import (GPL-3.0; behaviour only, no code copied).
- **Per-user routes and Subsonic playlists (A6, session 007; design/API-PER-USER.md):** the playlist method shapes (`Playlist`, `PlaylistWithSongs`, `readonly`) come from the OpenSubsonic spec (Apache-2.0); removing by index before adding in `updatePlaylist` follows Navidrome (GPL-3.0; behaviour only, no code copied).
- **Curation API (A6, session 007; design/API-CURATION.md §Prior art), designs only, no code copied:** Subsonic/OpenSubsonic `startScan`/`getScanStatus` as Navidrome serves them (GPL-3.0) for start-now-poll-later scans; Jellyfin scheduled tasks (GPL-2.0-only: inspiration only) for progress over the websocket; MusicBrainz's entity edit history and merge redirects for per-entity history and merged-away ids that keep resolving.
- **client-core (M3):** [sqlx](https://github.com/launchbadge/sqlx) (MIT OR Apache-2.0) also for the client mirror; [uuid](https://github.com/uuid-rs/uuid) (MIT OR Apache-2.0) `v4` for client-minted play ids, and `v7` for the store's public entity ids (A2); [futures-util](https://github.com/rust-lang/futures-rs) (MIT OR Apache-2.0) for bounded concurrent refetches; [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) (MIT) for the Connect client's `/api/events` socket (already a dev-dependency of chorus-api's tests). The audio engine (session 004, research/07 §5, §5a): [symphonia](https://github.com/pdeljanov/Symphonia) (MPL-2.0, unmodified, as a library) for demuxing and decoding; [symphonia-adapter-libopus](https://github.com/aschey/symphonia-adapters) (MIT OR Apache-2.0) for Opus, with [libopus](https://opus-codec.org/) (BSD-3-Clause) built from source through [opusic-sys](https://github.com/DoumanAsh/opusic-sys) (BSD-3-Clause); [rtrb](https://github.com/mgeier/rtrb) (MIT OR Apache-2.0) for the lock-free rings; [rubato](https://github.com/HEnquist/rubato) (MIT OR Apache-2.0) for resampling; [cpal](https://github.com/RustAudio/cpal) (Apache-2.0) for the device (feature `cpal`, on by default); [hound](https://github.com/ruuda/hound) (Apache-2.0) for the WAV output; reqwest's `blocking` client for stream URLs. The TUI (session 010): [ratatui](https://github.com/ratatui/ratatui) 0.30 (MIT) for drawing, its `init`/`restore` panic hook and `TestBackend`; [crossterm](https://github.com/crossterm-rs/crossterm) 0.29 (MIT) with `event-stream` for keys in the `select!` loop; [dirs](https://github.com/dirs-dev/dirs-rs) (MIT OR Apache-2.0) for the XDG paths. tuna (the owner's player) for the look and keys, spotify-player (MIT), ncspot (BSD-2-Clause) and rmpc (BSD-3-Clause) for the action table and status line, as designs only (design/TUI.md §Prior art: what we took). Session 012: [ratatui-image](https://github.com/benjajaja/ratatui-image) 12 (MIT) for terminal graphics (sixel, kitty, iTerm2, half-blocks; protocol detection), without its libchafa feature; [image](https://github.com/image-rs/image) 0.25 (MIT OR Apache-2.0) to decode covers (client-core and the TUI); [souvlaki](https://github.com/Sinono3/souvlaki) 0.9 (MIT) over zbus for MPRIS and media keys (client-core's `media_keys`); [toml](https://github.com/toml-rs/toml) 0.9 (MIT OR Apache-2.0) for `tui.toml`/`keys.toml` (client-core's `prefs`). Planned: tui-input (MIT) for the palette.
- **The catalogue preparation (G-172, session 013; research/17):** `docs/scripts/catalogue-prepare.py` runs outside chorus on [DuckDB](https://github.com/duckdb/duckdb) (MIT) with its httpfs extension for column-range reads of Parquet over HTTP, [pyarrow](https://github.com/apache/arrow) (Apache-2.0) in its tests, and the [regex](https://github.com/mrabarnett/mrab-regex) module (Apache-2.0) for the Unicode properties the name-key port needs. Data: the Hugging Face Parquet mirror of the Anna's Archive Spotify metadata scrape (no licence assigned; used as a local, owner-supplied import only, never redistributed — research/13 §6). No code copied.
- **Library-model reads (A6, session 007; docs/design/API-LIBRARY-MODEL.md):** MusicBrainz's data model (release groups, releases, media, artist credits with join phrases, alias and relationship types) for the shapes and enum values; Jellyfin's per-item media sources (GPL-2.0-only: idea only, no code) for the copy list and `/stream/copies/{id}`.
- **Discovery B1 (session 013; design/DISCOVERY.md §2, §4, §5; REFACTOR-discovery-b1.md):** the `chorus-extract` sidecar runs [yt-dlp](https://github.com/yt-dlp/yt-dlp) and [yt-dlp-ejs](https://github.com/yt-dlp/ejs) (Unlicense) as libraries and [ytmusicapi](https://github.com/sigma67/ytmusicapi) (MIT) without auth, pinned in `extract/uv.lock`; [uv](https://github.com/astral-sh/uv) (MIT OR Apache-2.0) is the tool that locks them and builds the updater's environments; [bubblewrap](https://github.com/containers/bubblewrap) (LGPL-2.0-or-later, run as a separate program) and `systemd-run` sandbox the sidecar; [sha2](https://github.com/RustCrypto/hashes) (MIT OR Apache-2.0) checks every wheel against PyPI's published digest. Designs learned from, no code copied: the `yt-dlp` Rust crate (GPL-3.0-only) for verifying a release before installing it; A/B system updates (Android, ChromeOS) for canary → atomic swap → watch → rollback; the circuit-breaker pattern (Nygard, *Release It!*) for the per-provider breaker.
- **Admin and import routes (A6, session 007; design/API-ADMIN.md):** [multer](https://github.com/rwf2/multer) (MIT) streams `POST /api/imports` uploads to disk under our own size limit (the parser inside axum's `Multipart`, used directly to escape the router-wide body limit); [tempfile](https://github.com/Stebalien/tempfile) (MIT OR Apache-2.0) for the spool directories; reqwest's `multipart` feature for client-core's upload call.
- **The Server page (session 017):** [rustix](https://github.com/bytecodealliance/rustix) 1 (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT) for `statvfs`, the free space per disk, without `unsafe` in chorus (chorus-api `status`). The log on the page is a plain [tracing-subscriber](https://github.com/tokio-rs/tracing) `Layer` (MIT), already a dependency.
- **Live downloads** (session 020, REFACTOR-downloads-live.md, no code copied): Lidarr (GPL-3.0) for telling clients "the queue changed" and letting them read it again; Navidrome (GPL-3.0) for events chosen per user and progress sent whole.

_Updated in session-001 — 2026-12-08._
_Updated in session-004 — 2026-12-08 (M6↔M7)._
_Updated in session-004 — 2026-12-08 (auth crates and designs)._
_Updated in session-004 — 2026-12-08 (device logins)._
_Updated in session-004 — 2026-12-08 (M2 scrobbles)._
_Updated in session-004 — 2026-12-08 (client address walk from fileparty)._
_Updated in session-004 — 2026-12-08 (scrobble sinks and importers)._
_Updated in session-004 — 2026-12-08 (chacha20poly1305; Navidrome and multi-scrobbler sink credentials)._
_Updated in session-004 — 2026-12-08 (likes and deletes)._
_Updated in session-004 — 2026-12-09 (matching prior art, strsim)._
_Updated in session-004 — 2026-12-09 (M3 client-core crates and designs)._
_Updated in session-004 — 2026-12-09 (tokio-tungstenite in client-core)._
_Updated in session-004 — 2026-12-09 (audio engine crates)._
_Updated in session-005 — 2026-12-09 (caseless, splitter)._
_Updated in session-006 — 2026-12-09 (xspf, fractional_index)._
_Updated in session-007 — 2026-12-09 (per-user routes, Subsonic playlists, library-model reads, curation, multer)._
_Updated in session-009 — 2026-12-10 (Atlas CI)._
_Updated in session-010 — 2026-12-10 (TUI crates and designs)._
_Updated in session-012 — 2026-12-10 (TUI redesign: ratatui-image, image, souvlaki, toml; prior art for covers, popups, touch)._
_Updated in session-012 — 2026-12-10 (cover art fixes: Konsole detection, timings, MPRIS art; lyrics/visualiser space)._
_Updated in session-012 — 2026-12-10 (synced lyrics: designs learned from, specifications, lofty for lyrics tags)._
_Updated in session-012 — 2026-12-10 (server cover art: embedded pictures, the art cache, thumbnails)._
_Updated in session-012 — 2026-12-10 (playlist hand-over and config-locked settings: designs learned from)._
_Updated in session-012 — 2026-12-10 (first sync: designs learned from)._
_Updated in session-013 — 2026-12-11 (shuffle design credits)._
_Updated in session-013 — 2026-12-11 (tag writer, renamer and reorganiser: designs learned from)._
_Updated in session-013 — 2026-12-11 (phase B: planned sources and designs learned from)._
_Updated in session-013 — 2026-12-11 (discovery B1: the sidecar's libraries, uv, bubblewrap, the coldstore ytm_helper port)._
- **Discovery speed (session 014; research/19-stream-speed.md):** `stream::innertube` ports ytmusicapi's (MIT) search request (the `WEB_REMIX` context, the filter params, the `SOCS` consent cookie) and its row-parsing rules, rewritten as a shape-based parser; [ytmapi-rs](https://github.com/nick42d/youtui) (MIT), `yt-dlp` (GPL-3.0-only) and `youtube_dl` (MIT) crates measured, not used. The stream matcher (`chorus_domain::stream_match`) reuses chorus's ListenBrainz-derived folding and beets/Picard-style weighting.
_Updated in session-014 — 2026-12-11 (native search, QuickJS-ng, the stream matcher)._
- **Discovery B2 (session 014; REFACTOR-discovery-b2.md):** SoundCloud through [yt-dlp](https://github.com/yt-dlp/yt-dlp)'s SoundCloud extractor (Unlicense; its client-id handling used as a library); the Bandcamp reader learned from yt-dlp's `BandcampIE` (reading the page's `data-tralbum`; re-written, no code copied).
- **SponsorBlock (session 017; design/DISCOVERY.md §6):** [SponsorBlock](https://sponsor.ajay.app)'s API and community data (CC BY-NC-SA 4.0), asked at run time only when the admin turns it on, never bundled; yt-dlp's `SponsorBlockPP` (Unlicense) was the reference for the hash-prefix request and the categories (no code copied).
_Updated in session-014 — 2026-12-11 (B2)._
_Updated in session-015 — 2026-12-11 (cohesion measure: LCOM4, Louvain)._
_Updated in session-016 — 2026-12-11 (metadata design credits)._
_Updated in session-013 — 2026-12-11 (the catalogue preparation's libraries)._
_Updated in session-017 — 2026-12-11 (G-256: SponsorBlock, the server half)._
_Updated after session-017 — 2026-12-12 (genres)._
_Updated after session-017 — 2026-12-12 (artist information and picture sources)._
_Updated after session-017 — 2026-12-12 (Chromaprint, AcoustID)._
- **Web UI (design/WEB.md, design/STYLE.md):** the fonts [Figtree](https://github.com/erikdkennedy/figtree) and [Hanken Grotesk](https://github.com/marcologous/hanken-grotesk) (SIL OFL 1.1), packaged by [Fontsource](https://fontsource.org) and served by chorusd itself; [openapi-fetch](https://github.com/openapi-ts/openapi-typescript) (MIT) as the typed client; [Bits UI](https://bits-ui.com) (MIT) for the keys, focus and placement of menus, dialogs and the command palette. The interaction design (one menu per kind of thing, the same for right click and "…", selection with Ctrl and Shift, songs dragged onto a playlist) follows Spotify, Feishin, Supersonic (GPL-3.0) and foobar2000, studied, not copied (docs/REFACTOR-ui-interactions.md §2).
_Updated after session-017 — 2026-12-12 (the web UI's fonts and client)._
_Updated after session-017 — 2026-12-13 (rustix)._

## Romanised names (session 018)

`kakasi` (GPL-3.0, Theta-Dev; its dictionary from pykakasi) and `any_ascii` (ISC, Hunter WB) are used as
libraries by `crates/chorus-search/src/romanise.rs`.
_Updated in session-023 — 2026-12-14 (web interactions: prior art)._

## The desktop Flatpak (session 025)

`apps/chorus/flatpak/` follows [Tauri's Flatpak guide](https://v2.tauri.app/distribute/flatpak/) (repackaging the
`.deb` into `org.gnome.Platform`) and the owner's Atlas (`packaging/flatpak/`, its `packages.yml` job: flatpak-builder
in [Flathub's image](https://github.com/flathub-infra/actions-images) with `--install-deps-from=flathub
--disable-rofiles-fuse`, then `flatpak build-bundle`). The runtime is the GNOME Platform from Flathub; the tools are
[flatpak-builder](https://github.com/flatpak/flatpak-builder) (LGPL-2.1-or-later) and
[flatpak/flatpak-github-actions](https://github.com/flatpak/flatpak-github-actions) (MIT, studied, not used). No code
copied beyond the manifest shape. Design: [design/APP.md §8](design/APP.md#8-the-desktop-app-as-a-flatpak).

_Updated in [session-025](memory/sessions/session-025-2026-12-14.md) — 2026-12-14 (the desktop Flatpak)._

- **The web UI on a phone and the owner's notes of 2026-12-14** (design/WEB.md §6, REFACTOR-phone-ui.md; no code copied):
  Spotify, YouTube Music and Finamp for the full-screen phone player, bottom-sheet menus and the
  "Playing on" device button; Feishin (GPL-3.0) and Navidrome (GPL-3.0) for names as links in song
  rows and per-list sort menus; Jellyfin web (GPL-2.0-only: behaviour only) the same; Plexamp and
  Symfonium (proprietary: behaviour only) for a per-row source mark and the device in history;
  Last.fm and ListenBrainz for "playing now" over the listens.

_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-14 (the web UI on a phone)._

## The owner's web feedback, backend half (session 020)

Studied, not copied (docs/REFACTOR-backend-feedback.md): Navidrome (GPL-3.0) serves cover art with a
long `Cache-Control` under URLs that change only with the picture, which is what the windowed picture
URLs do; Jellyfin (GPL-2.0-only, inspiration only) keys image URLs by a tag of the picture for the same
reason; Lidarr (GPL-3.0) and Picard (GPL-2.0-or-later) take album art from the Cover Art Archive's
release-group front and artist art from fanart.tv, the order the outside pictures follow. The
circuit-breaker shape (closed, open, half-open probe) was already Hystrix's; what changed is who counts a
failure. The catalogue's image tables are read as CATALOGUE.md §4 lays them out.

For the extractor's liveness and the breakers' probes (2026-12-15, ideas only):
[gunicorn](https://github.com/benoitc/gunicorn) (MIT) kills a worker whose heartbeat goes stale;
[uWSGI](https://uwsgi-docs.readthedocs.io/en/latest/FAQ.html)'s harakiri mode records each request's
deadline where the master sees it; [resilience4j](https://github.com/resilience4j/resilience4j)
(Apache-2.0) gives back a half-open permission that was never used. How each maps to chorus:
REFACTOR-backend-feedback.md §3.
_Updated in session-020 — 2026-12-14 (pictures, caching, the extractor's queue)._

## The library watcher (session 020)

Events from [notify](https://github.com/notify-rs/notify) (CC0-1.0; inotify on Linux), used as a library. The design
(a quiet window before one scan, hidden entries skipped) follows Navidrome's folder watcher (GPL-3.0) and Jellyfin's
real-time monitoring (GPL-2.0-only: behaviour only); no code copied. Design: [design/API-CURATION.md §Scans,
"Watching the files"](design/API-CURATION.md#watching-the-files). Starting over after lost events, and why a
recursive watch needs it, follow the inotify(7) manual page; telling one mount from the next follows
statx(2).

_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-14 (the library watcher)._
_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-15 (liveness, half-open probes, lost inotify events)._
_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-15._

## Connect by turns (session 020)

Studied through their public documentation, no code read or copied: Spotify Connect (one session, `play` in a transfer),
Google Cast (a number per playback session, a reason when one ends), Jellyfin SyncPlay (a server-side state machine whose
members say when they are ready), Music Assistant (moving a queue), the MPRIS specification (clients run the position on
between reports) and Android's media session guide (the cover as a small bitmap). Survey:
[research/22](research/22-connect-sessions.md); design: [design/CONNECT.md](design/CONNECT.md).
_Updated in session-020 — 2026-12-15._

## Identification and matching (session 020)

Weights, thresholds and "when not to ask" compared in [research/21](research/21-identification-and-matching.md), no code
copied: [beets](https://github.com/beetbox/beets) (MIT), [MusicBrainz Picard](https://github.com/metabrainz/picard)
(GPL-2.0-or-later), [Lidarr](https://github.com/Lidarr/Lidarr) (GPL-3.0), [Navidrome](https://github.com/navidrome/navidrome)
(GPL-3.0). Taken from beets: an agreeing track list is an answer, an incomplete album never is.

_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-15 (REFACTOR-identification)._
