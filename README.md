# chorus

**Your own music service.** One self-hosted server that plays the music you own and the music you
don't yet, side by side: your files, streams from YouTube Music, YouTube, SoundCloud and Bandcamp,
your whole listening history, and your playlists, in one catalogue. It has its own apps (web,
desktop, Android, terminal), and any OpenSubsonic or Jellyfin music player works with it too.

[![CI](https://github.com/Alneb/chorus/actions/workflows/ci.yml/badge.svg)](https://github.com/Alneb/chorus/actions/workflows/ci.yml)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue.svg)](LICENSE)

> **Early days.** It runs every day on its author's home server, and small releases come often. Expect
> rough edges, most of all in the Android app. What is missing is in the [roadmap](docs/ROADMAP.md).

## What it does

- **One catalogue.** An album, artist or song has one page, whether the files are on your disk, it streams,
  or both. A song's page lists every copy and stream with its quality, and you choose which plays.
- **Discovery.** Suggestions from what you play, related artists and ListenBrainz's weekly playlists.
  The heart can download a song, and one button completes an album you half own.
- **Your history, kept.** Scrobblers can send to chorus as if it were ListenBrainz or Last.fm, and it
  forwards to both. It imports from ListenBrainz, Last.fm, Spotify, YouTube Music and Maloja, and shows statistics.
- **Tidy metadata.** Songs are matched by ISRC, MusicBrainz ids, audio checksums and careful text rules.
  Only real doubt asks you, and corrections can be undone. Covers, biographies, genres and synced lyrics.
- **Playlists as files too**, in M3U8 and XSPF, so other players see them and their edits come back.
- **Several people, several devices.** Everybody has their own likes, playlists and history over the
  server's library. Chorus Connect moves the music between devices.
- **Open.** [OpenSubsonic](docs/design/SUBSONIC.md) and a documented [native API](docs/design/API.md).
  Sign-in with passwords, OIDC, or a trusted reverse proxy.

## The apps

| App | What it is | Get it |
|---|---|---|
| **Web** | The main client, served by chorusd at its own address | Open `http://<host>:4533` |
| **Desktop** (Linux) | The web app in a window, with the player built in (Tauri) | `.flatpak`, `.deb`, `.rpm`, `.AppImage` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Android** | The same app for phones; it shows a code you approve in the web app (or your IdP's) | The signed `.apk` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Terminal** | `chorus`, a keyboard-driven player with synced lyrics and a visualiser | The `chorus-*.tar.gz` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Finamp and other Jellyfin apps** | Android, iOS, desktop | Server address `http://<host>:4533/jellyfin`, then Quick Connect ([how](docs/design/JELLYFIN.md)) |
| **Any OpenSubsonic player** | Symfonium, Feishin, Tempus… | Point it at `http://<host>:4533` with an app password |

## Quick start (Docker)

```sh
docker run -d --name chorus -p 4533:4533 \
  -v chorus-data:/data \
  -v /path/to/music:/music:ro \
  ghcr.io/alneb/chorus:latest

# an administrator who signs in with a password
docker exec -it chorus chorusd user add me --admin
docker exec -it chorus chorusd user passwd me
```

Then open `http://<host>:4533` and sign in. Settings → Scrobbling connects ListenBrainz and Last.fm.
For a Subsonic app: `docker exec -it chorus chorusd device add --user me --name "Phone" --kind
subsonic_app` prints its app password.

`:latest` is the last release, `:X.Y.Z` a given one, and `:edge` follows the main branch. Deployment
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
| `crates/chorus-api` | The native HTTP API (axum, utoipa) |
| `crates/chorus-lb` | The ListenBrainz and Last.fm (Audioscrobbler) endpoints scrobblers send to |
| `crates/chorus-subsonic` | The OpenSubsonic adapter |
| `crates/chorus-jellyfin` | The Jellyfin adapter (its music part) |
| `crates/chorus-auth` | Passwords, device keys, OIDC, signed URLs, sealed secrets |
| `crates/chorus-wire` | The types the server and the clients exchange |
| `crates/chorus-client-core` | The library every chorus client is built on: API, offline mirror, player |
| `crates/chorus-tui` | The terminal client |
| `crates/chorus-server` | `chorusd`: the server and its admin commands |
| `web/` | The web app (Svelte 5, strict TypeScript) |
| `apps/chorus` | The desktop and Android app (Tauri 2) |
| `extract/` | The Python helper around yt-dlp |
| `docs/` | Everything written about it ([index](docs/INDEX.md)) |

## Development

The quality gate runs formatting, clippy (pedantic, warnings as errors), every test, the sqlx
offline-data check, and the web and docs checks. CI runs the same gate:

```sh
bash docs/scripts/gate.sh
```

Start at the [docs index](docs/INDEX.md). [CONTRIBUTING](docs/CONTRIBUTING.md) has the workflow (sqlx offline data, the OpenAPI
snapshot, the generated web client). Releases: bump `[workspace.package] version` in
`Cargo.toml`, then push an annotated tag `vX.Y.Z`. Its message becomes the release text, and
`.github/workflows/release.yml` builds and publishes everything.

## License

[AGPL-3.0-or-later](LICENSE). Code and ideas borrowed from other projects are credited in
[docs/CREDITS.md](docs/CREDITS.md).
