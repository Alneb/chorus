# Contributing to chorus

This page is for developers: how to build chorus from source, which checks a change must pass, the conventions of the code,
and how a release is made. chorus is pre-release, so open an issue before you write anything larger than a fix.

## Building from source

| You need | For |
|---|---|
| Stable Rust, 1.88 or later (edition 2024) | the server and all clients |
| Node 24 | the web app |
| `ffmpeg` | transcoding, and the tests |
| ALSA headers (`libasound2-dev`) on Linux | sound in the clients |

```sh
npm ci --prefix web && npm --prefix web run build       # the web app
cargo build --release -p chorus-server -p chorus-tui    # target/release/chorusd and target/release/chorus
target/release/chorusd serve --library /path/to/music --web web/dist --scan
```

The code is laid out as follows; [ARCHITECTURE](ARCHITECTURE.md) describes every crate.

| Folder | Content |
|---|---|
| `crates/` | the server, the shared client library and the terminal app |
| `web/` | the web app (Svelte, TypeScript) |
| `apps/chorus` | the desktop app and the older Android app (Tauri): [APP](design/APP.md) |
| `apps/android` | the Kotlin Android app, built with `apps/android/build.sh`: [ANDROID](design/ANDROID.md) |
| `extract/` | the Python helper around yt-dlp: [DISCOVERY](design/DISCOVERY.md) |
| `docs/scripts/` | checks, reports and tools |

## Checks

Every change must pass the gate. It stops at the first stage that fails and names it.

```sh
bash docs/scripts/gate.sh          # everything
bash docs/scripts/gate.sh docs     # documentation, reports and code-quality limits
bash docs/scripts/gate.sh rust     # formatting, lints, tests, SQL data
bash docs/scripts/gate.sh web      # API client, types, lints, tests, contrast of the themes
```

| Part | Checks |
|---|---|
| `docs` | open items in the design pages have an id in [GAPS](GAPS.md); the schema, API, web app and pages agree; no code-quality number rises above its limit; no query reads a growing table whole |
| `rust` | `rustfmt`; `clippy` (pedantic, warnings are errors); `cargo test --workspace`; `.sqlx/` is current |
| `web` | the generated API client is current; `svelte-check`; `eslint`; unit tests; every theme is readable |

The `docs` part needs Node and the Python package `regex`. CI (`.github/workflows/ci.yml`) runs them side by
side, `rust` as five jobs, and shows failures as annotations.

## Generated files

Commit these together with the change that affects them.

| File | After changing | Command |
|---|---|---|
| `.sqlx/` | a query or a migration | `bash docs/scripts/sqlx-prepare.sh` |
| `docs/api/openapi.json` | a route or a wire type | `CHORUS_BLESS=1 cargo test -p chorus-api --test it openapi::` |
| `web/src/lib/api/schema.ts` | `openapi.json` | `npm --prefix web run gen:api` |
| `docs/reports/STATUS.md` | the schema, the API, or what uses them | `python3 docs/scripts/drift.py --write` |
| `docs/reports/ANDROID-PARITY.md` | the tables in `design/ANDROID.md` | `python3 docs/scripts/android_parity.py --write` |

`sqlx-prepare.sh` needs `sqlx-cli` 0.9:
`cargo install sqlx-cli --no-default-features --features sqlite`.

A migration that has been released is never edited, not even its comments: its checksum would change and existing databases
would refuse to open. Add a new one in `crates/chorus-store/migrations`.

## Conventions

- **Turn mistakes into compile errors:** enums instead of strings, newtypes for ids, exhaustive `match`.
- **Ship a feature through every layer:** the route with its scope in `chorus-api`, its types in `chorus-wire`, its method in
  `chorus-client-core`, and tests, in one change. Tests fail when a layer is missing;
  [CAPABILITIES](design/CAPABILITIES.md) lists the features per layer.
- **Keep the adapters thin.** They call `chorus-services` and never the store.
- **New features go into the web, desktop and Android apps.** The terminal app receives fixes only.
- **Comments say why,** briefly. Longer reasoning belongs in `docs/design/`, and decisions with wide effect in `docs/adr/`.
- **Pages describe the present.** All documentation is in `docs/`, listed in [INDEX](INDEX.md). Mark something that is not
  built with its id from [GAPS](GAPS.md).
- **Look for existing work first.** Credit projects and libraries in [CREDITS](CREDITS.md). Code under licences that do not
  fit AGPL-3.0-or-later (GPL-2.0-only, CDDL, EPL-1.0, SSPL, non-commercial, proprietary) is never copied or translated.

## Releases

1. Set `version` under `[workspace.package]` in `Cargo.toml`.
2. If the look has changed, renew the pictures of the README: [scripts/pictures](scripts/pictures/README.md).
3. Push an annotated tag `vX.Y.Z` with the same version. The tag's message, without its first line, becomes the text of the
   release.

`.github/workflows/release.yml` builds and publishes the packages, and `image.yml` publishes the container image. The release
fails when the tag and `Cargo.toml` disagree. To try the packaging without publishing, start the release workflow by hand.

## Licence

By contributing you agree that your contribution is licensed under [AGPL-3.0-or-later](../LICENSE).
