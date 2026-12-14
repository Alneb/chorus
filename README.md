# chorus

**Your own music service.** One self-hosted server that plays the music you own and the music you
don't yet, side by side: your files, streams from YouTube Music, YouTube, SoundCloud and Bandcamp,
your whole listening history, and your playlists, in one catalogue. It has its own apps (web,
desktop, Android, terminal), and any OpenSubsonic player works with it too.

[![CI](https://github.com/Alneb/chorus/actions/workflows/ci.yml/badge.svg)](https://github.com/Alneb/chorus/actions/workflows/ci.yml)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue.svg)](LICENSE)

> **Status: pre-release.** chorus runs every day on its author's home server, with the web app as
> the main client. It has no tagged release yet, so expect rough edges and breaking changes. The
> plan is in [docs/ROADMAP.md](docs/ROADMAP.md).

## What it does

- **One catalogue.** An album, artist or song has one page, whether its files are on your disk,
  it streams, or both. A playlist line, a listen or a like that names a song you don't own is
  looked up at the providers and plays like any other song. "Owned only" is a filter, not a
  different kind of page.
- **Every version of a song.** A song's page lists your copies (FLAC rip, Opus download…) and its
  streams on every provider, each with its codec and bitrate. You choose which copy plays.
- **Discovery.** A home built from related artists and what you play, ListenBrainz's weekly
  playlists, and suggestions to try. A like can download the song for you, and an album you only
  half own can be completed in one step.
- **Your history, kept.** ListenBrainz and Last.fm compatible endpoints, so existing scrobblers
  can send to chorus. Listens are matched to the catalogue and forwarded to ListenBrainz and
  Last.fm; History shows which ones a service hasn't taken yet. Imports from ListenBrainz,
  Last.fm, Maloja and Spotify. Statistics with covers and artist pictures.
- **Metadata that holds together.** Grouping by ISRC, MusicBrainz ids, audio checksums and careful
  text rules. Clear-cut matches are made for you; only real doubt reaches a review inbox. Every
  change is journaled and can be undone. Covers, artist pictures and biographies, genres, synced
  lyrics (LRCLIB), and a Latin reading of names and lyrics in other scripts, which search also
  finds.
- **Playlists as files too.** Every playlist is mirrored as M3U8 and XSPF, so other players
  (Jellyfin, VLC, foobar2000…) see them, and edits made there come back. Imports keep each song's
  "added" date.
- **Several people, several devices.** Per-person libraries, likes, ratings and settings;
  "Chorus Connect" moves playback between devices.
- **APIs.** OpenSubsonic (`/rest`) and a native, documented API (`/api`,
  [OpenAPI 3.1](docs/api/openapi.json)) with sync and live events.
- **Sign-in.** Local passwords, OIDC (Authelia, Authentik, Keycloak…, with an administrators'
  group), or a trusted reverse proxy. Each device gets its own key with scopes; Subsonic apps get
  app passwords; stream URLs are signed.

## The apps

| App | What it is | Get it |
|---|---|---|
| **Web** | The main client, served by chorusd at its own address | Open `http://<host>:4533` |
| **Desktop** (Linux) | The web app in a window, with the player built in (Tauri) | `.deb`, `.rpm`, `.AppImage` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Android** | The same app for phones; it shows a code you approve in the web app (or your IdP's) | The signed `.apk` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Terminal** | `chorus`, a keyboard-driven player with synced lyrics and a visualiser | The `chorus-*.tar.gz` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Any OpenSubsonic player** | Symfonium, Feishin, Tempus… | Point it at `http://<host>:4533` with an app password |

## Quick start (Docker)

```sh
docker run -d --name chorus -p 4533:4533 \
  -v chorus-data:/data \
  -v /path/to/music:/music:ro \
  ghcr.io/alneb/chorus:edge

# an administrator who signs in with a password
docker exec -it chorus chorusd user add me --admin
docker exec -it chorus chorusd user passwd me
```

Then open `http://<host>:4533` and sign in. Settings → Scrobbling connects ListenBrainz and Last.fm.
For a Subsonic app: `docker exec -it chorus chorusd device add --user me --name "Phone" --kind
subsonic_app` prints its app password.

`:edge` follows the main branch. A release will also publish `:X.Y.Z` and `:latest`. Deployment
options (OIDC, reverse proxy, the playlist folder, the Last.fm API account, MusicBrainz) are in
[docs/DEPLOY.md](docs/DEPLOY.md).

## Without Docker

Each release carries `chorusd` for Linux (x86_64, and aarch64 when its build succeeded) with a
`SHA256SUMS` file. It needs `ffmpeg` installed (transcoding and audio checks).

```sh
tar xzf chorusd-*-x86_64-linux.tar.gz && cd chorusd-*/
./chorusd --db chorus.db user add me --admin
./chorusd --db chorus.db user passwd me
./chorusd --db chorus.db serve --root /path/to/music --scan
```

## Building from source

Requirements: stable Rust (edition 2024), Node 24 for the web app, `ffmpeg` at run time, and on
Linux the ALSA headers (`libasound2-dev`) for the clients' audio.

```sh
npm ci --prefix web && npm --prefix web run build     # the web app chorusd serves
cargo build --release -p chorus-server -p chorus-tui   # target/release/chorusd and chorus
```

The desktop and Android apps are one Tauri crate, `apps/chorus`; how to build them is in
[docs/design/APP.md](docs/design/APP.md).

## Repository layout

| Path | What |
|---|---|
| `crates/chorus-domain` | Domain types: identity, credits, paths, settings; invariants as types |
| `crates/chorus-store` | The SQLite store (one writer), the journal and the sync log |
| `crates/chorus-services` | Scanning, identification, scrobble matching, playlist files, suggestions |
| `crates/chorus-metadata` | The metadata brain: normal forms, claims from every source, their consensus (pure) |
| `crates/chorus-metadata-sources` | Its sources: MusicBrainz, the Cover Art Archive, fanart.tv, Wikidata… |
| `crates/chorus-providers` | Stream providers, ListenBrainz, Last.fm, lyrics, the extractor |
| `crates/chorus-search` | The search index, in memory |
| `crates/chorus-jobs` | The durable job queue |
| `crates/chorus-api` | The native HTTP API (axum, utoipa) |
| `crates/chorus-lb` | The ListenBrainz and Last.fm (Audioscrobbler) endpoints scrobblers send to |
| `crates/chorus-subsonic` | The OpenSubsonic adapter |
| `crates/chorus-auth` | Passwords, device keys, OIDC, signed URLs, sealed secrets |
| `crates/chorus-wire` | The types the server and the clients exchange |
| `crates/chorus-client-core` | The library every chorus client is built on: API, offline mirror, player |
| `crates/chorus-tui` | The terminal client |
| `crates/chorus-server` | `chorusd`: the server and its admin commands |
| `web/` | The web app (Svelte 5, strict TypeScript) |
| `apps/chorus` | The desktop and Android app (Tauri 2) |
| `docs/` | Plan, architecture, design notes, decisions, research ([index](docs/INDEX.md)) |

## Development

The quality gate runs formatting, clippy (pedantic, warnings as errors), every test, the sqlx
offline-data check, and the web and docs checks. CI runs the same gate:

```sh
bash docs/scripts/gate.sh
```

See [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) for the workflow (sqlx offline data, the OpenAPI
snapshot, the generated web client). Releases: bump `[workspace.package] version` in
`Cargo.toml`, then push an annotated tag `vX.Y.Z`. Its message becomes the release text, and
`.github/workflows/release.yml` builds and publishes everything.

## Documentation

Start at [docs/INDEX.md](docs/INDEX.md): the [plan](docs/PLAN.md),
[architecture](docs/ARCHITECTURE.md), [roadmap](docs/ROADMAP.md), the design notes and the
architecture decision records.

## License

[AGPL-3.0-or-later](LICENSE). Code and ideas borrowed from other projects are credited in
[docs/CREDITS.md](docs/CREDITS.md).
