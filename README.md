# chorus

**A self-hosted music system in one Rust server.** It owns your library, your listening history
(scrobbles) and, later, discovery, radio and a release radar, with its own clients (terminal, web,
desktop, Android). Every OpenSubsonic player (Symfonium, Feishin, Tempus…) works with it today.

[![CI](https://github.com/Alneb/chorus/actions/workflows/ci.yml/badge.svg)](https://github.com/Alneb/chorus/actions/workflows/ci.yml)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue.svg)](LICENSE)

> **Status: pre-release, under active development.** The server core, scrobbling and the native
> API work and are tested; the clients are being built. The database schema is being finalised,
> so expect breaking changes until the first release. See [docs/ROADMAP.md](docs/ROADMAP.md).

## What it does

- **One library, many copies.** A song can exist as a FLAC rip, an Opus download and a stream;
  chorus groups them as one recording, groups album editions, and lets each person choose which
  copy plays (pins per song or per edition, rules by format or source, per network).
- **Identity you can trust.** Grouping by ISRC, MusicBrainz ids and careful text rules, with a
  review inbox for doubtful merges, a journal of every change and undo.
- **Scrobble hub.** ListenBrainz and Last.fm compatible endpoints, so existing scrobblers point at
  chorus; listens are matched to the library and forwarded to ListenBrainz / Last.fm. Imports of
  ListenBrainz, Last.fm, Maloja and Spotify histories.
- **Playlists as files too.** Two-way M3U8 / XSPF mirror of every playlist, so other players see
  them and edits made outside come back.
- **Several library folders**, per-user settings, likes, ratings, stars, hidden songs.
- **APIs:** OpenSubsonic (`/rest`) and a native, documented API (`/api`,
  [OpenAPI 3.1](docs/api/openapi.json)) with sync and live events; "Chorus Connect" moves playback
  between devices.
- **Auth:** local passwords, OIDC (with group-based access), or a trusted reverse proxy; per-device
  keys with scopes, Subsonic app passwords, signed stream URLs.

## Quick start (Docker)

```sh
docker run -d --name chorus -p 4533:4533 \
  -v chorus-data:/data \
  -v /path/to/music:/music:ro \
  ghcr.io/alneb/chorus:edge

# create an admin and a device for a Subsonic app (prints its app password)
docker exec -it chorus chorusd user add me --admin
docker exec -it chorus chorusd user passwd me
docker exec -it chorus chorusd device add --user me --name "Phone" --kind subsonic_app
```

Then point an OpenSubsonic app at `http://<host>:4533`. Deployment options (OIDC, reverse proxy,
playlist folder, Last.fm) are in [docs/DEPLOY.md](docs/DEPLOY.md).

## Building from source

Requirements: a recent stable Rust (edition 2024), `ffmpeg` at run time (transcoding), and for the
client crates on Linux the ALSA headers (`libasound2-dev`).

```sh
cargo build --release -p chorus-server        # target/release/chorusd
./target/release/chorusd --db chorus.db user add me --admin
./target/release/chorusd --db chorus.db serve --root /path/to/music --scan
```

## Repository layout

| Path | What |
|---|---|
| `crates/chorus-domain` | Domain types: identity, credits, paths, settings; invariants as types |
| `crates/chorus-store` | SQLite store (sqlx, one writer), the scanner's writes, journal and sync log |
| `crates/chorus-services` | Scanning, identification, scrobble resolution, playlist files |
| `crates/chorus-api` | The native HTTP API (axum, utoipa) |
| `crates/chorus-subsonic` | The OpenSubsonic adapter |
| `crates/chorus-auth` | Passwords, device keys, OIDC, signed URLs |
| `crates/chorus-providers`, `chorus-lb` | ListenBrainz / Last.fm clients and history importers |
| `crates/chorus-wire` | DTOs shared by the server and the clients |
| `crates/chorus-client-core` | The client library every chorus client is built on (API, offline mirror, player) |
| `crates/chorus-tui` | The terminal client (early) |
| `crates/chorus-server` | `chorusd`, the server binary and its admin CLI |
| `web/` | The web client (Svelte 5, strict TypeScript; early) |
| `docs/` | Plan, architecture, design notes, ADRs, research ([index](docs/INDEX.md)) |

## Development

The quality gate runs formatting, clippy (pedantic, warnings as errors), all tests, the sqlx
offline-data check and the web checks; CI runs the same:

```sh
bash docs/scripts/gate.sh
```

See [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) for the workflow (sqlx offline data, the OpenAPI
snapshot, the generated web client).

## Documentation

Start at [docs/INDEX.md](docs/INDEX.md): the [plan](docs/PLAN.md),
[architecture](docs/ARCHITECTURE.md), [roadmap](docs/ROADMAP.md), the design notes and the
architecture decision records.

## License

[AGPL-3.0-or-later](LICENSE). Code and ideas borrowed from other projects are credited in
[docs/CREDITS.md](docs/CREDITS.md).
