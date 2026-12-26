# Credits and licences

This page names the projects, services and publications chorus builds on, with their licences and what chorus takes
from each. It is for anyone who redistributes chorus or wants to know where its parts come from.

chorus is licensed under [AGPL-3.0-or-later](../LICENSE). It includes or links code only under licences that allow this:
AGPL-3.0, GPL-3.0, LGPL, MPL-2.0, MIT, Apache-2.0, BSD, ISC, CC0 and the Unlicense. Code under GPL-2.0-*only* or
non-commercial licences is never copied; such projects are studied for their behaviour alone.

## Code copied or ported

| File in chorus | From | Licence |
|---|---|---|
| `crates/chorus-domain/src/name.rs` | coldstore, `backend/src/music/naming.rs` | by the author of chorus |
| `crates/chorus-api/src/client_addr.rs`: the right-to-left walk of `X-Forwarded-For` | fileparty, `crates/fp-auth/src/client_ip.rs`, by the author of chorus | AGPL-3.0-or-later |
| `extract/src/chorus_extract/items.py`: the normalisation of YouTube Music rows | coldstore, `runtime/music/ytm_helper.py` | by the author of chorus |
| `crates/chorus-readings/data/japanese.bin.gz`: words, readings and costs, repacked by `docs/scripts/japanese-dictionary.py` | [IPA dictionary for MeCab](https://taku910.github.io/mecab/) 2.7.0-20070801, by the Nara Institute of Science and Technology and ICOT | NAIST-2003: free to use, change and pass on with its [notice](../crates/chorus-readings/data/LICENCE-IPADIC.txt), which the container image and the server's releases carry |
| `docs/scripts/ci-annotate.mjs`, adapted to the stages of chorus's gate | Atlas, `scripts/dev/ci-annotate.mjs`, by the author of chorus | AGPL-3.0-or-later |
| `.github/actions/rust-cache`, `.github/actions/system-libs`, the layer cache of the image workflow, the release workflow and the Dependabot policy | Atlas, by the author of chorus | AGPL-3.0-or-later |
| `crates/chorus-providers/src/stream/innertube.rs`: the shape of the search request and the row-parsing rules, rewritten in Rust | [ytmusicapi](https://github.com/sigma67/ytmusicapi) | MIT |

## Libraries and programs

The tables list the components that carry a notable part of chorus. The complete lists, with exact versions, are the lock
files: `Cargo.lock`, `apps/*/Cargo.lock`, `web/package-lock.json` and `extract/uv.lock`.

### Server and shared Rust code

| Project | Licence | Used for |
|---|---|---|
| [axum](https://github.com/tokio-rs/axum), [tokio](https://github.com/tokio-rs/tokio) | MIT | HTTP server, async runtime |
| [sqlx](https://github.com/launchbadge/sqlx) | MIT OR Apache-2.0 | SQLite access in the server and in the client's local copy |
| [reqwest](https://github.com/seanmonstar/reqwest) | MIT OR Apache-2.0 | HTTP client |
| [utoipa](https://github.com/juhaku/utoipa) | MIT OR Apache-2.0 | The OpenAPI document |
| [argon2](https://github.com/RustCrypto/password-hashes) | MIT OR Apache-2.0 | Password hashing |
| [chacha20poly1305](https://github.com/RustCrypto/AEADs) | Apache-2.0 OR MIT | Encryption of stored service credentials |
| [md-5, sha2](https://github.com/RustCrypto/hashes) | MIT OR Apache-2.0 | Last.fm signatures; checking downloaded packages |
| [blake3](https://github.com/BLAKE3-team/BLAKE3) | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | Hashes of API keys and files |
| [openidconnect](https://github.com/ramosbugs/openidconnect-rs) | MIT | OpenID Connect sign-in in the server and in the clients |
| [rpassword](https://github.com/conradkleinespel/rpassword) | Apache-2.0 | Password prompt of `chorusd user passwd` |
| [serde_urlencoded](https://github.com/nox/serde_urlencoded) | MIT OR Apache-2.0 | Last.fm-style requests |
| [multer](https://github.com/rwf2/multer) | MIT | Upload of history imports |
| [tempfile](https://github.com/Stebalien/tempfile) | MIT OR Apache-2.0 | Temporary upload folders |
| [zip](https://github.com/zip-rs/zip2) | MIT | Reading export archives |
| [httpdate](https://github.com/pyfisch/httpdate), [chrono](https://github.com/chronotope/chrono) | MIT OR Apache-2.0 | Dates of outside services |
| [lofty](https://github.com/Serial-ATA/lofty-rs) | MIT OR Apache-2.0 | Reading and writing tags, lyrics and embedded pictures |
| [image](https://github.com/image-rs/image) | MIT OR Apache-2.0 | Covers and thumbnails |
| [notify](https://github.com/notify-rs/notify) | CC0-1.0 | Watching the library folders |
| [xspf](https://crates.io/crates/xspf) | MIT | XSPF playlists |
| [fractional_index](https://github.com/jamsocket/fractional_index) | MIT | The order of playlist entries |
| [strsim](https://github.com/rapidfuzz/strsim-rs) | MIT | Similarity of names when matching |
| [caseless](https://github.com/unicode-rs/rust-caseless) | MIT | Unicode case folding |
| [kakasi](https://crates.io/crates/kakasi) by ThetaDev, with a dictionary from pykakasi | GPL-3.0 | Latin readings of Japanese names in the apps' own lists; the server has the dictionary above |
| [any_ascii](https://github.com/anyascii/anyascii) by Hunter WB | ISC | Latin readings of letters in other scripts |
| [rand_pcg](https://crates.io/crates/rand_pcg) | MIT OR Apache-2.0 | The seeded generator behind shuffle |
| [uuid](https://github.com/uuid-rs/uuid) | Apache-2.0 OR MIT | Public ids |
| [rustix](https://github.com/bytecodealliance/rustix) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Free disk space |
| [tracing-subscriber](https://github.com/tokio-rs/tracing) | MIT | Logs |

### Playback and the terminal app

| Project | Licence | Used for |
|---|---|---|
| [symphonia](https://github.com/pdeljanov/Symphonia), unmodified | MPL-2.0 | Demuxing and decoding |
| [symphonia-adapter-libopus](https://github.com/aschey/symphonia-adapters) | MIT OR Apache-2.0 | Opus in symphonia |
| [libopus](https://opus-codec.org/), built through [opusic-sys](https://github.com/DoumanAsh/opusic-sys) | BSD-3-Clause | Opus decoding |
| [rtrb](https://github.com/mgeier/rtrb) | MIT OR Apache-2.0 | Lock-free audio buffers |
| [rubato](https://github.com/HEnquist/rubato) | MIT OR Apache-2.0 | Resampling |
| [cpal](https://github.com/RustAudio/cpal) | Apache-2.0 | Sound output |
| [hound](https://github.com/ruuda/hound) | Apache-2.0 | WAV output |
| [authenticator](https://github.com/mozilla/authenticator-rs) | MPL-2.0 | Security keys on USB, in `authelia-login` with its feature `usb` |
| [zbus](https://github.com/z-galaxy/zbus) | MIT | MPRIS and media keys, over D-Bus |
| [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) | MIT | The event socket |
| [futures-util](https://github.com/rust-lang/futures-rs) | MIT OR Apache-2.0 | Concurrent requests |
| [toml](https://github.com/toml-rs/toml), [dirs](https://github.com/dirs-dev/dirs-rs) | MIT OR Apache-2.0 | Settings files and their folders |
| [ratatui](https://github.com/ratatui/ratatui), [crossterm](https://github.com/crossterm-rs/crossterm) | MIT | The terminal interface |
| [ratatui-image](https://github.com/benjajaja/ratatui-image) | MIT | Covers in the terminal |

### Web, desktop and Android apps

| Project | Licence | Used for |
|---|---|---|
| [Svelte](https://github.com/sveltejs/svelte) | MIT | The web interface |
| [Bits UI](https://bits-ui.com) | MIT | Menus, dialogs and the command palette |
| [openapi-fetch](https://github.com/openapi-ts/openapi-typescript) | MIT | The typed API client |
| [@internationalized/date](https://github.com/adobe/react-spectrum) | Apache-2.0 | Dates |
| [Figtree](https://github.com/erikdkennedy/figtree), copyright 2022 The Figtree Project Authors | SIL OFL 1.1 | Font, in the web and Android apps |
| [Hanken Grotesk](https://github.com/marcologous/hanken-grotesk) | SIL OFL 1.1 | Font, in the web and Android apps |
| [Fontsource](https://fontsource.org) | OFL-1.1 (these packages) | Packaging of the two fonts for the web |
| [Tauri](https://github.com/tauri-apps/tauri) | Apache-2.0 OR MIT | The desktop app and the older Android app |
| [UniFFI](https://github.com/mozilla/uniffi-rs) | MPL-2.0 | The bridge between Kotlin and Rust |
| [JNA](https://github.com/java-native-access/jna) | LGPL-2.1-or-later OR Apache-2.0 | Native calls from Kotlin |
| Jetpack Compose and AndroidX | Apache-2.0 | The Kotlin app's interface |
| [Coil](https://github.com/coil-kt/coil) | Apache-2.0 | Pictures in the Kotlin app |
| [Reorderable](https://github.com/Calvin-LL/Reorderable) | Apache-2.0 | Dragging rows in the Kotlin app |

The Android app carries the full text of the font licences in `apps/android/app/src/main/assets/font-licences.txt`.

### Separate programs

The server runs these as programs of their own. All but `fpcalc` and `systemd-run` are part of the container image.

| Project | Licence | Used for |
|---|---|---|
| [yt-dlp](https://github.com/yt-dlp/yt-dlp), [yt-dlp-ejs](https://github.com/yt-dlp/ejs) | Unlicense | Resolving streams, SoundCloud search; libraries of the `chorus-extract` helper |
| [ytmusicapi](https://github.com/sigma67/ytmusicapi) | MIT | YouTube Music metadata, without an account; a library of the helper |
| [QuickJS-ng](https://github.com/quickjs-ng/quickjs), [Deno](https://github.com/denoland/deno) | MIT | JavaScript runtimes for yt-dlp |
| [uv](https://github.com/astral-sh/uv) | MIT OR Apache-2.0 | Building the helper's environments |
| [bubblewrap](https://github.com/containers/bubblewrap) | LGPL-2.0-or-later | Sandbox of the helper; `systemd-run` is the alternative |
| [FFmpeg](https://ffmpeg.org) | LGPL-2.1-or-later; the container image has Debian's build, which is GPL | Transcoding |
| [Chromaprint](https://github.com/acoustid/chromaprint) (`fpcalc`) | LGPL-2.1 | Audio fingerprints |

## Data and online services

Each server asks these services itself, for its own use. chorus ships none of their data. Which service is asked for what,
and which ones need a key, is in [SERVICES](design/SERVICES.md).

| Service | Terms of the data | Used for |
|---|---|---|
| [MusicBrainz](https://musicbrainz.org) | Core data CC0; supplementary data, such as genres and votes, CC BY-NC-SA 3.0 | Identification, credits, relations, genres |
| [Cover Art Archive](https://coverartarchive.org) (MetaBrainz and the Internet Archive) | Covers belong to their owners | Album covers |
| [Deezer](https://www.deezer.com), [Apple](https://www.apple.com/itunes/) | Covers belong to their owners | Covers of suggestions that have none elsewhere |
| [ListenBrainz](https://listenbrainz.org), [Last.fm](https://www.last.fm) | Their own terms | Scrobbles, similar artists, playlists, genres |
| [fanart.tv](https://fanart.tv) | Community art, through its API with the server's own key | Artist pictures |
| [Wikidata](https://www.wikidata.org) | CC0 | Links and pictures of artists |
| [Wikipedia](https://www.wikipedia.org) | CC BY-SA 4.0; shown with a link to the page | Descriptions |
| [Wikimedia Commons](https://commons.wikimedia.org) | The licence of each picture; shown with its author | Artist pictures |
| [Discogs](https://www.discogs.com) | Its API terms; credited and linked, pictures shown live only | Release details, on request |
| [AcoustID](https://acoustid.org) by Lukáš Lalinský | Free for non-commercial use | Identification by sound |
| [LRCLIB](https://lrclib.net) | Its own terms | Lyrics |
| [Genius](https://genius.com) | Its own terms; pages read one at a time, on request | Lyrics nobody else has |
| [SponsorBlock](https://sponsor.ajay.app) | CC BY-NC-SA 4.0; asked only when an administrator turns it on | Segments of videos that are not music |
| [Bandcamp Daily](https://daily.bandcamp.com), [Stereogum](https://www.stereogum.com), [The Quietus](https://thequietus.com), [Angry Metal Guy](https://www.angrymetalguy.com), [Heavy Blog Is Heavy](https://heavyblogisheavy.com), [Everything Is Noise](https://everythingisnoise.net), [The Progressive Aspect](https://theprogressiveaspect.net) | The articles belong to them; only the names of the albums are read, and each is shown with a link to its article | Albums to try, for users who choose them |
| Spotify catalogue file, prepared from a public Parquet mirror of a metadata scrape | No licence assigned; a local file supplied by the administrator, never redistributed | Optional lookups ([CATALOGUE](design/CATALOGUE.md)) |
| Song file, made from [ListenBrainz's public dataset](https://metabrainz.org/datasets) by `song-map.py` | CC0. A local file made by the administrator, never redistributed | Optional: songs to try |
| Map of music, made from [ListenBrainz's and MusicBrainz's public datasets](https://metabrainz.org/datasets) and [Discogs' monthly files](https://data.discogs.com) by `music-map.py` | CC0; MusicBrainz's tags CC BY-NC-SA 3.0. A local file made by the administrator, never redistributed | Optional: who is near whom in a radio |

## Protocols and formats

Implemented from their specifications or documentation, without copying code.

| Specification | Source | Where |
|---|---|---|
| OpenSubsonic API and extensions | [OpenSubsonic](https://opensubsonic.netlify.app) (Apache-2.0) | `chorus-subsonic` |
| Jellyfin API, music part | Behaviour of [Jellyfin](https://github.com/jellyfin/jellyfin) (GPL-2.0) and requests of [Finamp](https://github.com/jmshrv/finamp) (MPL-2.0) | `chorus-jellyfin` |
| ListenBrainz API: listens, tokens, feedback, deletes, rate limits | Its documentation (the server is GPL-2.0-or-later) | `chorus-lb`, `chorus-providers` |
| ListenBrainz export format | listenbrainz-server (GPL-2.0-or-later), `background/export.py` | the history importer |
| Last.fm web service 2.0 | Its documentation, through the lastfm-docs mirror | `chorus-lb`, `chorus-providers` |
| Maloja export format | Maloja (GPL-3.0), `export.py` and `sqldb.py` | the history importer |
| MusicBrainz web service | Its documentation; JSON shapes compared with musicbrainz_rs (MIT) | `chorus-metadata-sources` |
| LRC lyrics, LRCLIB API | The format in common use; LRCLIB's documentation | the lyrics parser and client |
| OAuth 2.0 device authorisation (RFC 8628) | IETF | device pairing |
| MPRIS | freedesktop.org | client playback controls |
| Contrast and luminance (WCAG 2.x) | W3C | interface colours |

## Projects studied

Their design or behaviour informed chorus. No code was copied, except where the first table says so.

### Music servers and organisers

| Project | Licence | What chorus learned from it |
|---|---|---|
| [Navidrome](https://github.com/navidrome/navidrome) | GPL-3.0 | Smart playlists (`.nsp`), proxy header sign-in, "now playing" submissions, stars as loves, per-user service credentials, lyrics and cover sources, image caching, playlist imports, scans on demand and folder watching, live events, genre separators |
| [Jellyfin](https://github.com/jellyfin/jellyfin) | GPL-2.0-only (behaviour only) | Quick Connect, scheduled tasks, media sources, locked fields, extracted covers, folder monitoring, SyncPlay's states |
| [Koito](https://github.com/gabehf/Koito) | MIT | Shapes of history imports, the schema of listens, MusicBrainz behind a queue |
| [Maloja](https://github.com/krateng/maloja) | GPL-3.0 | Splitting looped plays, normalisation of artist names |
| [multi-scrobbler](https://github.com/FoxxMD/multi-scrobbler) | MIT | Duplicate windows, Last.fm's web sign-in, scrobble limits |
| [Alistral](https://github.com/RustyNova016/Alistral) | MIT | Reports of unlinked and wrongly linked listens |
| [listenbrainz-server](https://github.com/metabrainz/listenbrainz-server) | GPL-2.0-or-later (behaviour only) | The rules of the MBID mapper, recommendations, similar artists, fresh releases |
| [MusicBrainz server](https://github.com/metabrainz/musicbrainz-server) | GPL-2.0-or-later | The data model, artist credits, edit history, merge redirects |
| [MusicBrainz Picard](https://github.com/metabrainz/picard) | GPL-2.0-or-later | The tag mapping, release scoring, weighted similarity, moving additional files |
| [beets](https://github.com/beetbox/beets) | MIT | Match distance and recommendation levels, path formats, front cover choice, the canonical genre tree |
| [Lidarr](https://github.com/Lidarr/Lidarr) | GPL-3.0 | Naming tokens, edition rules, art sources, queue updates, import lists |
| [OneTagger](https://github.com/Marekkon5/onetagger) | GPL-3.0 | One matcher per platform |
| puddletag | GPL-3.0 | Editing the tags of many files with a preview |
| f2, brename | MIT | Dry runs, kinds of conflict and undo for renames |
| Immich | AGPL-3.0 | Repeating a sync after an upgrade, the retention of the change log |
| Music Assistant | Apache-2.0 | Background tasks, queue rules, moving a queue |
| Tapedeck | as published by its project | Addresses of ListenBrainz-compatible services |
| NaviSync | MIT | Mirroring stars as Last.fm loves |
| pylast | Apache-2.0 | Last.fm's error codes |
| rustfm-scrobble | MIT | Last.fm's signature rules |
| AudioMuse-AI, Essentia | AGPL-3.0 (Essentia's models CC BY-NC-SA) | Similarity by sound on a self-hosted server |

### Players and interfaces

| Project | Licence | What chorus learned from it |
|---|---|---|
| [spotify-player](https://github.com/aome510/spotify-player) | MIT | One table of actions and keys, pop-ups, seeking on the progress bar |
| [ncspot](https://github.com/hrkfdn/ncspot) | BSD-2-Clause | The status bar, the mouse in lists |
| [rmpc](https://github.com/mierak/rmpc) | BSD-3-Clause | The cover pane, the action table |
| jellyfin-tui | GPL-3.0 | Key bindings |
| termusic | GPL-3.0 | Choosing the image protocol |
| yazi | MIT | Recognising terminals |
| [mpv-mpris](https://github.com/hoyon/mpv-mpris) | MIT | Publishing covers over MPRIS |
| [Feishin](https://github.com/jeffvli/feishin), Supersonic | GPL-3.0 | Menus, selection, links in rows, sort menus |
| [Finamp](https://github.com/jmshrv/finamp) | MPL-2.0 | The full-screen phone player, reconnecting, offline listens |
| [Metrolist](https://github.com/MetrolistGroup/Metrolist), [InnerTune](https://github.com/z-huang/InnerTune) | GPL-3.0 | The layout of an Android music app; what YouTube expects of a client |
| Web Scrobbler | MIT | Which answers count as success |
| graphql/dataloader | MIT | Loading related rows once per page |
| Spotify, YouTube Music, Plexamp, Symfonium, Roon, Plex, Mp3tag, foobar2000, Winamp, iTunes | proprietary (behaviour only) | Interface, queue, shuffle, field preferences, path formats |
| [MPD](https://github.com/MusicPlayerDaemon/MPD), [mpv](https://github.com/mpv-player/mpv) | GPL-2.0-or-later | Behaviour of shuffle at repeat and skip |
| Google Cast, Spotify Connect, Android media sessions, plex.tv/link, GitHub's device flow, Tailscale login links | public documentation | Remote playback and device sign-in |
| Google Drive, Nextcloud, GitLab, Grafana | public documentation | Transfer of ownership; settings locked by the administrator |

### Discovery and streaming

| Project | Licence | What chorus learned from it |
|---|---|---|
| [troi](https://github.com/metabrainz/troi-recommendation-playground) | GPL-2.0-only (behaviour only) | Personalised playlists, the grammar of LB Radio prompts |
| [Explo](https://github.com/LumePart/Explo) | MIT | ListenBrainz recommendations in a self-hosted player |
| muspy | AGPL-3.0 | Following releases |
| bandcamp-fetch | MIT | The shapes of Bandcamp's pages |
| `yt-dlp` crate | GPL-3.0-only | Verifying a release before installing it |
| [ytmapi-rs](https://github.com/nick42d/youtui), `youtube_dl` crate | MIT | Compared by measurement, not used |
| [NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor), [rustypipe](https://codeberg.org/ThetaDev/rustypipe) | GPL-3.0 | What YouTube expects of a client |
| [YouTube.js](https://github.com/LuanRT/YouTube.js) | MIT | The same |
| ytdown | Apache-2.0/MIT | The same |
| [spotify_to_ytmusic](https://github.com/sigma67/spotify_to_ytmusic) | MIT | Matching by name and length |
| [gunicorn](https://github.com/benoitc/gunicorn) | MIT | Replacing a worker whose heartbeat is stale |
| [uWSGI](https://uwsgi-docs.readthedocs.io/) | public documentation | Request deadlines the supervisor can see |
| [resilience4j](https://github.com/resilience4j/resilience4j), Hystrix | Apache-2.0 | Circuit breakers |
| Android and ChromeOS A/B updates | public documentation | Testing, swapping and rolling back an update |
| Every Noise at Once | public website | Genre neighbourhoods |

Earlier projects by the author of chorus (coldstore, tuna, ferrowarden, nitro-saga, Atlas) also contributed designs.

## Publications

| Work | Used for |
|---|---|
| M. Fiedler, "The Art of Shuffling Music" (Balanced Shuffle), 2007; Spotify engineering, "How to shuffle songs?" (2014) and "Fewer Repeats" (2025) | Spread shuffle |
| R. Fisher and F. Yates; R. Durstenfeld | Random shuffle |
| P. Efraimidis and P. Spirakis, weighted random sampling | Weighted shuffle |
| Y. Hu, Y. Koren and C. Volinsky, collaborative filtering for implicit feedback; J. Carbonell and J. Goldstein, maximal marginal relevance | Design of suggestions |
| TruthFinder; A. Dawid and A. Skene | Reliability of metadata sources |
| W3C PROV | The shape of a metadata claim |
| M. Nygard, *Release It!* | Circuit breakers |
| adam-p, "The perils of the 'real' client IP"; nginx's `ngx_http_realip_module` | Client addresses behind proxies |
| M. Hitz and B. Montazeri, "Measuring Coupling and Cohesion in Object-Oriented Systems", 1995 | `docs/scripts/cohesion.py` |
| V. Blondel, J.-L. Guillaume, R. Lambiotte and E. Lefebvre, "Fast unfolding of communities in large networks", 2008 | `docs/scripts/cohesion.py` |
| M. Newman, "Modularity and community structure in networks", 2006 | `docs/scripts/cohesion.py` |
| T. McCabe, "A Complexity Measure", 1976 | `docs/scripts/complexity.py` |
| A. Tornhill, *Your Code as a Crime Scene*, 2015 | `docs/scripts/coupling.py` |

## Development tools

Not part of the released packages.

| Project | Licence | Used for |
|---|---|---|
| [jscpd](https://github.com/kucherenko/jscpd) | MIT | Finding copied code |
| [lizard](https://github.com/terryyin/lizard) | MIT | Its counting rules, reimplemented in `complexity.py` |
| [code-maat](https://github.com/adamtornhill/code-maat) | GPL-3.0 | Its analyses, reimplemented in `coupling.py` |
| [DuckDB](https://github.com/duckdb/duckdb) with httpfs | MIT | `catalogue-prepare.py` |
| [Apache Arrow (pyarrow)](https://github.com/apache/arrow) | Apache-2.0 | Tests of `catalogue-prepare.py` |
| [NumPy](https://github.com/numpy/numpy), [SciPy](https://github.com/scipy/scipy), pyarrow | BSD-3-Clause, BSD-3-Clause, Apache-2.0 | `music-map.py`, `song-map.py` |
| [regex](https://github.com/mrabarnett/mrab-regex) | Apache-2.0 | Unicode properties in the Python scripts |
| [flatpak-builder](https://github.com/flatpak/flatpak-builder) | LGPL-2.1-or-later | Building the Flatpak on the GNOME Platform, in [Flathub's image](https://github.com/flathub-infra/actions-images) |
| [Tauri's Flatpak guide](https://v2.tauri.app/distribute/flatpak/), [flatpak-github-actions](https://github.com/flatpak/flatpak-github-actions) (MIT) | public documentation, MIT | The shape of the Flatpak manifest; the action was studied, not used |

## Projects under consideration

Reviewed for possible later use. chorus contains nothing from them.

| Project | Licence | Subject |
|---|---|---|
| [nghe](https://github.com/vnghia/nghe) | AGPL-3.0 | Subsonic types |
| [gonic](https://github.com/sentriz/gonic) | GPL-3.0 | Subsonic types |
| [Polaris](https://github.com/agersant/polaris) | MIT | Streaming and indexing |
| [listendeck](https://github.com/snw-mint/listendeck) | GPL-3.0 | Yearly recaps |
| [bliss-rs](https://github.com/Polochon-street/bliss-rs) | GPL-3.0-only | Audio analysis |
| LAION CLAP weights | CC0 / Apache-2.0 | Text-to-music search |
| spotDL | MIT | Matching |
| slskd | AGPL-3.0 | Soulseek |
| soularr | GPL-3.0 | Soulseek |
| cdtoc | WTFPL | Audio CDs |
| discid | LGPL | Audio CDs |
| cyanrip | LGPL-2.1-or-later | Audio CDs |
| [Subtracks](https://github.com/austinried/subtracks) | GPL-3.0 | An Android player |
| tui-input | MIT | Text input in the terminal |

## Adding code from elsewhere

Check the project's licence file when you copy. Keep the original copyright and licence notice at the top of the file, mark
the file as modified, and add a row to the first table in the same change. The rules for contributions are in
[CONTRIBUTING](CONTRIBUTING.md).
