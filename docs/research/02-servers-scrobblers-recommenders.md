# Research 02: servers, scrobble stores, recommenders, release radar (2026-12-08)

_A web research pass made in session 001 from GitHub repo data and web searches. Licences come from repo metadata.
Unverified items are marked._

## Licence matrix
| Project | SPDX | Lang | Latest | Copy code? |
|---|---|---|---|---|
| [nghe](https://github.com/vnghia/nghe) | AGPL-3.0 | Rust | v0.16.2 (2026-10-30) | Yes. The best fit. |
| [Navidrome](https://github.com/navidrome/navidrome) | GPL-3.0 | Go | v0.65.0 (2026-11-29) | Yes |
| [gonic](https://github.com/sentriz/gonic) | GPL-3.0 | Go | v0.23.0 | Yes |
| [Polaris](https://github.com/agersant/polaris) | MIT | Rust | 0.16.1 | Yes |
| [LMS](https://github.com/epoupon/lms) | GPL-3.0 | C++ | v3.83.1 | Yes |
| Ampache | AGPL-3.0 | PHP | 8.5.0 | Yes |
| Koel | MIT | PHP | v10.0.0 | Yes |
| mStream | GPL-3.0 | JS | v6.35.1 | Yes |
| Funkwhale | AGPL-3.0 (unverified) | Python | | Yes |
| [ListenBrainz server](https://github.com/metabrainz/listenbrainz-server) | GPL-2.0-or-later (README notice) | Python | rolling | Yes ("or later") |
| troi | GPL-2.0 (no "or later" seen) | Python | v2026.09.01.0 | **No, reimplement from docs** |
| [Koito](https://github.com/gabehf/Koito) | MIT | Go | v0.3.2 | Yes |
| [Maloja](https://github.com/krateng/maloja) | GPL-3.0 | Python | | Yes |
| multi-scrobbler | MIT | TS | 0.21.6 | Yes |
| Rocksky | MPL-2.0 | TS | | Yes (file-level) |
| Pano Scrobbler | GPL-3.0 | Kotlin | | Yes |
| AudioMuse-AI | AGPL-3.0 + separate model terms | Python | v3.8.0 | Yes, but check the model licence (revised 2026-01-20) |
| bliss-audio | GPL-3.0-only | Rust | 0.14.1 | Yes (GPLv3 §13 permits combining with AGPL) |
| blissify-rs | GPL-3.0-only | Rust | | Yes |
| Essentia | AGPL-3.0 (code); **models CC BY-NC-SA/ND** | C++ | | Code yes; models only as optional user downloads |
| LAION CLAP | CC0 code, Apache-2.0 weights | Python | | Yes |
| Explo | MIT | Go | v1.2.0 | Yes |
| soularr / Lidarr | GPL-3.0 | Python / C# | | Yes |
| muspy | AGPL | Django | | Yes |

## 1. Servers to borrow from
- **nghe**: axum 0.8, lofty, in-memory ffmpeg transcoding, diesel on **Postgres** (porting to SQLite needed).
  - Take: the `nghe-api` typed OpenSubsonic structs and proc-macro, the multi-valued tag model and identity rules, the permission model, quick/full/force scan modes, the test suite.
  - Caveat: small, one author.
- **Polaris**: axum-extra, axum-range (Range streaming, reusable), `native_db`; its own API. Take the indexing and the axum-test tests.
- Other Rust Subsonic servers ([smolsonic](https://docs.rs/crate/smolsonic/0.3.0), suboxide, SoundSonic, Deaftone): ideas only.
- **Navidrome** (the reference implementation):
  - [`.nsp` smart-playlist JSON](https://navidrome.org/docs/usage/features/smart-playlists/): copy the format.
  - The scanner rewrite; [LB/Last.fm agents with a retry queue](https://www.navidrome.org/docs/usage/scrobbling).
  - The WASM plugin system (0.60); Instant Mix; `sonicSimilarity` (0.62); an experimental Jellyfin API (0.64); API keys (0.65).
- **gonic**: compact spec structs (`server/ctrlsubsonic/spec`), `getSonicSimilarTracks`.
- **LMS**: a recommendation engine and radio using **MusiCNN embeddings** (~1k tracks/h on a Pi 4, ~25k/h on an i5-13500), LB sync, a [SUBSONIC.md](https://raw.githubusercontent.com/epoupon/lms/master/SUBSONIC.md) compatibility list.
- **Ampache**: `SubsonicSpecConformanceTest.php` validates responses against an OpenSubsonic schema; also an AudioMuse plugin.
- **Conformance:** no official suite exists ([spec repo](https://opensubsonic.netlify.app/docs/opensubsonic-api), Apache-2.0).
  Build our own from the schemas, plus black-box tests with go-subsonic and [opensubsonic-rs](https://awesome.ecosyste.ms/projects/github.com%2Fm0rf30%2Fopensubsonic-rs).

## 2. Scrobble stores and LB-compatible servers
- **The ListenBrainz server** is too heavy to embed (Spark, RabbitMQ, TimescaleDB). Reuse its **API contract**:
  `POST /1/submit-listens` (`single`, `playing_now`, `import`), `validate-token` ([core API](https://listenbrainz.readthedocs.io/en/latest/users/api/core.html)),
  and the [Audioscrobbler compat](https://listenbrainz.readthedocs.io/en/latest/users/api-compat.html).
- **Koito**: accepts listens from any LB-compatible scrobbler, relays to another LB server, and has [importers](https://koito.io/guides/importing/) for Maloja, LB, Last.fm and Spotify. MIT, so port them.
- **Maloja**: `/apis/listenbrainz`, `/apis/audioscrobbler_legacy`, `/api/newscrobble` ([API.md](https://github.com/krateng/maloja/blob/master/API.md)); normalisation rules (feat. splitting).
- **multi-scrobbler**: acts as both an LB and a Last.fm endpoint, and forwards. Its dedup and "real scrobble" heuristics and its retry logic are the gems.
- **Adopted:** LB `/1/` + Audioscrobbler 2.0 ingress; Koito's and multi-scrobbler's import and dedup logic; an LB-shaped listen table.

## 3. Recommendation and discovery
- **LB Radio / troi** ([prompt reference](https://troi.readthedocs.io/en/latest/lb_radio.html)): `artist:(…)`, `tag:(a,b)::or`, `#tag`, `collection:`, `playlist:`, `stats:user`, `recs:user`, weights, easy/medium/hard. **Reimplement the grammar** (troi looks GPL-2.0-only).
- **The OpenSubsonic `sonicSimilarity` extension**: [`getSonicSimilarTracks`](https://opensubsonic.netlify.app/docs/endpoints/getSonicSimilarTracks), `findSonicPath`. Symfonium 15's "Smart Flow" uses it, so **implement it**.
- **AudioMuse-AI**: sonic analysis, clustering, text search, song paths, a [Navidrome plugin](https://github.com/NeptuneHub/AudioMuse-AI-NV-plugin). Use as an optional sidecar.
- **bliss-audio**: a native Rust 20-dimension vector, with a symphonia or ffmpeg decoder. **Drop-in for chorus.**
- **Essentia models**: non-commercial, so not bundled.
- **CLAP**: through ONNX (`ort`) for text-to-music search. The cleanest licence path.
- **Explo**: LB discovery → download (MIT).
- **External signals:**
  - Last.fm `getSimilar`: non-commercial [ToS](https://www.last.fm/api/tos);
  - Deezer `/artist/{id}/related`, `/radio`: unauthenticated;
  - MusicBrainz tags: CC BY-NC-SA supplementary data; fetching at runtime is OK, redistributing dumps is not;
  - **Spotify recommendations, related artists and audio features were removed on 2024-11-27** ([blog](https://developer.spotify.com/blog/2024-11-27-changes-to-the-web-api));
  - Plexamp Sonic is proprietary.
- **Blended design** (adopted in PLAN §5):
  - candidates from co-listen, sonic kNN (sqlite-vec / HNSW), the external graph and tags;
  - a weighted score with mode-dependent weights and penalties (recently played, skips, artist over-representation);
  - constraints (artist spacing, continuity, discovery ratio);
  - outputs: Instant Mix, `getSimilarSongs2`, `getSonicSimilarTracks`, daily mixes, Weekly Exploration, prompt radio.

## 4. Release radar sources
- LB `GET /1/explore/fresh-releases/` and `GET /1/user/{name}/fresh_releases` ([misc API](https://listenbrainz.readthedocs.io/en/latest/users/api/misc.html)): the easiest source.
- MusicBrainz release-group browse per artist MBID, or a `firstreleasedate:` search (1 req/s; core data CC0).
  MusicBrainz subscriptions are editor emails, so not useful.
- [Muspy](https://muspy.com/about) (AGPL): follow-and-poll design. Lidarr: REST integration. Deezer `/artist/{id}/albums` gives faster digital detection.
- **Design:** the followed set (library + top listened artists) → poll LB daily → diff MusicBrainz weekly → dedup by release-group MBID → a playlist, the inbox, optional RSS.

**Not verified:** the troi and Funkwhale LICENSE files, the AudioMuse model licence text, muspy's activity, Deezer's own docs.

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
