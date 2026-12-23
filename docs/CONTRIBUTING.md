# Contributing to chorus

Thanks for your interest. chorus is pre-release and its schema is still being finalised, so open
an issue to discuss anything larger than a fix before writing it.

## Building from source

Stable Rust (edition 2024), Node 24 for the web app, `ffmpeg` at run time, and on Linux the ALSA
headers (`libasound2-dev`) for the clients' audio.

```sh
npm ci --prefix web && npm --prefix web run build     # the web app chorusd serves
cargo build --release -p chorus-server -p chorus-tui   # target/release/chorusd and chorus
```

What each crate holds is in [ARCHITECTURE.md](ARCHITECTURE.md). The desktop app (and the older Android app)
is a Tauri crate, `apps/chorus` ([design/APP.md](design/APP.md)); the Kotlin Android app is `apps/android`
([design/ANDROID.md](design/ANDROID.md)); the helper around yt-dlp is `extract/`.

## The gate

Every change must pass the quality gate, which CI runs on each push and pull request:

```sh
bash docs/scripts/gate.sh          # everything
bash docs/scripts/gate.sh rust     # Rust stages only
bash docs/scripts/gate.sh web      # web stages only
```

CI (`.github/workflows/ci.yml`) runs `gate.sh rust` and `gate.sh web` as two jobs; a failure shows
as annotations naming the stage, the compile error or the failing test. The gate checks `rustfmt`, `clippy` (pedantic, warnings are errors), `cargo test --workspace`, that the
sqlx offline data is current, and for `web/` the generated API client, `svelte-check` and `eslint`.
Tests need `ffmpeg`; on Linux the client crates need the ALSA headers (`libasound2-dev`).

## Generated files you commit

- **`.sqlx/`**: compile-time-checked SQL. After changing a query or the migration, run
  `bash docs/scripts/sqlx-prepare.sh` (needs `sqlx-cli` 0.9:
  `cargo install sqlx-cli --no-default-features --features sqlite`).
- **`docs/api/openapi.json`**: the API contract. After changing a route or a DTO, run
  `CHORUS_BLESS=1 cargo test -p chorus-api --test it openapi::` and review the diff.
- **`web/src/lib/api/schema.ts`**: `cd web && npm run gen:api` after the OpenAPI snapshot changes.

## Conventions

- **Make bugs compile errors:** enums over strings, newtypes for ids, exhaustive `match`.
- **A feature ships with its API, its client method and its tests** in the same change: a route
  in `chorus-api` (scope and OpenAPI entry), the DTO in `chorus-wire`, a method in
  `chorus-client-core`. Parity tests fail the build when one is missing.
- **Comments say why**, briefly; longer reasoning goes in `docs/design/` or an ADR (`docs/adr/`).
- **Prior art first:** before building something new, survey existing projects and libraries
  and note what is taken and why in the design note. Credit any reused code in
  [CREDITS.md](CREDITS.md). chorus is AGPL-3.0-or-later; code under incompatible licences
  (GPL-2.0-only, CDDL, EPL-1.0, SSPL, non-commercial, proprietary) may inspire a design but is
  never copied or translated.
- Documentation lives in `docs/` (only `README.md` at the root) and is indexed in
  [INDEX.md](INDEX.md).

## Releases

Bump `[workspace.package] version` in `Cargo.toml`, then push an annotated tag `vX.Y.Z`. Its message
becomes the release text, and `.github/workflows/release.yml` builds and publishes everything. When the look has changed, take
the README's pictures again: [scripts/pictures](scripts/pictures/README.md).

## Licence

By contributing you agree that your contribution is licensed under AGPL-3.0-or-later.
