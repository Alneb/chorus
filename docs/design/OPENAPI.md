# OpenAPI and the generated TypeScript client

The native API (`chorus-api`) describes itself with an **OpenAPI 3.1** document. The web app's
TypeScript types are generated from it, with **branded ids**, so the compile-time separation the
server has (`Id<Track>` ≠ `Id<Release>`) carries over to the browser.

## Where things are

| What | Where |
|---|---|
| The document, served | `GET /api/openapi.json` (public; no credentials) |
| The document, snapshotted | [`docs/api/openapi.json`](api/openapi.json), committed |
| Document root, security schemes, tags | `crates/chorus-api/src/openapi.rs` |
| Route registration (route + doc in one call) | `documented()` in `crates/chorus-api/src/lib.rs` |
| DTO schemas (every body and socket message) | `crates/chorus-wire` (feature `openapi`), shared with client-core |
| Domain schemas (ids, wire enums) | `crates/chorus-domain/src/openapi.rs` (feature `openapi`) |
| Snapshot + shape tests | `crates/chorus-api/tests/openapi.rs` |
| TS generator | `web/scripts/gen-api.mjs` → `web/src/lib/api/schema.ts` (committed) |
| TS client | `web/src/lib/api/client.ts` (`api.GET("/api/…")` via openapi-fetch) |

## Workflow after an API change

```sh
CHORUS_BLESS=1 cargo test -p chorus-api --test it openapi::   # rewrite docs/api/openapi.json
git diff docs/api/openapi.json                            # review it like code: it is the contract
(cd web && npm run gen:api)                               # regenerate schema.ts
bash docs/scripts/gate.sh                                 # both freshness checks + svelte-check
```

The gate fails when either file is stale: `cargo test` compares the snapshot with the code, and
the web stage runs `npm run gen:api -- --check`. The web build therefore never needs a running
server or a Rust toolchain.

## Design decisions and why

- **utoipa 6 + utoipa-axum 0.3.** Code-first: the schemas derive from the same types serde
  serializes, so they can't describe a field the JSON doesn't have. utoipa 6 needs Rust 1.88, so
  the workspace MSRV moved from 1.85 to 1.88. (The code already used let-chains, which need
  1.88, so the old number was wrong anyway.)
- **Routes can't exist without their docs.** Every route is registered through
  `utoipa_axum::routes!(handler)`, which adds the axum route *and* the path item from the
  handler's `#[utoipa::path]`. A plain `.route(...)` is the only way to have an undocumented route,
  and `router()` has exactly one: `/api/openapi.json` itself.
- **Ids are named schemas, enforced by the compiler.** `Id<T>` gets a hand-written schema named
  `{T::NAME}Id` (the new `chorus_domain::entity::Entity` trait). Wire types spell ids with the new
  aliases (`TrackId = Id<Track>`): the derive sees a plain named type and emits
  `$ref: TrackId`. Spelling `Id<Track>` in a `ToSchema` type **doesn't compile**, because the
  derive treats it as a generic and the uninhabited marker `Track` has no schema. The rule can't
  be forgotten.
- **Branding in TS is shape-based.** The generator brands every integer schema whose name ends in
  `Id` (11 today, including `EntryId` and `EndpointId`): `Brand<number, "TrackId">`. A new id kind
  is branded with no script change. `client.ts` holds compile-time assertions (`IdsAreDistinct`,
  `NumbersAreNotIds`). A mutation test confirmed them: un-branding `TrackId` makes svelte-check
  fail.
- **`wire_enum!` enums** (`Repeat`, `Codec`) get their schema from the macro's own `ALL`/`as_str`,
  in chorus-domain's `openapi` module. The macro can't emit the impl itself: it is also expanded
  in crates without the feature, where a `cfg(feature)` would test *their* features.
- **Features keep the core clean.** `chorus-domain` and `chorus-wire` get utoipa only through
  the optional `openapi` feature, which only chorus-api turns on. The TUI, the jobs crate and
  client-core don't compile it. (chorus-services needed the feature only for the Connect
  messages; they now live in chorus-wire, so services has no utoipa at all.)
- **One definition for both ends: `chorus-wire`.** The DTOs moved out of chorus-api (session 005)
  so client-core decodes the very types the document is derived from. Moving them changed no
  byte of `docs/api/openapi.json`: schema names are type names and descriptions are the doc
  comments, both carried over verbatim. Details: [CLIENT-CORE.md §Wire types](CLIENT-CORE.md).
- **Security.** Two schemes: `device_key` (HTTP bearer, `chk_…`) and `session` (the
  `__Host-chorus_session` cookie). Each operation lists the scope a device key needs as the role
  on its `device_key` requirement (`["library"]`, `["playlists"]`); OpenAPI 3.1 allows roles on
  non-OAuth schemes. `/stream`, `/cover` and the OIDC routes declare `security: [{}]`, i.e. none:
  the signed query string is the credential.
- **The WebSocket** is described as its upgrade (`GET /api/events` → 101). Its message types are
  listed as components so they're generated too: `Push` (server → client) and `ClientMsg`
  (client → server).

## Bugs the work found (fixed)

1. **`kind` was written twice on relayed commands.** `Command::Remote(Remote)` was an internally
   tagged newtype variant around another `kind`-tagged enum, so serde wrote
   `{"kind":"remote","kind":"pause"}`. serde_json (and JS `JSON.parse`) keep the last key, which is
   why the tests passed; a strict parser (kotlinx.serialization) rejects duplicate keys. Now
   `Command` is an *untagged* union of `Handoff` (`start`/`stop`) and `Remote`, and a test pins the
   exact bytes (`{"kind":"seek","position_ms":5}`).
2. **utoipa ignores `#[serde(untagged)]` on a single variant.** `Push::Connect` was described as
   if it carried `type: "connect"`, which is never sent. `Push` is now an untagged union of
   `SyncPush` (`hello`/`changed`/`error`) and `ConnectOut`. The bytes are unchanged, and the
   description is now a plain `oneOf`. Test: `untagged_unions_invent_no_tag`.
3. **A dangling `$ref`.** Types used only in query parameters (`AlbumSort`) aren't collected into
   the components, so the reference pointed nowhere. Now `#[param(inline)]`, plus a test that
   walks the whole document and resolves every `$ref`.

## Small API tightenings that came with it

- Album `order` is the `AlbumSort` enum. An unknown value is a 400 from the query extractor
  (before, a hand-written match).
- DTO ids are typed (`ArtistId`…), and `TrackDto.codec` is the `Codec` enum (same strings).
- `Me.via` is an enum (`session`/`device`/`proxy`), with the same strings.
- Error bodies are one `ErrorBody { error }` type. The queue's 409 is `QueueConflict { error,
  queue }` and its 422 is `QueueRejected { error, tracks? }`, all typed instead of `json!`. The
  wire is unchanged.
- Path ids are extracted as typed ids (`Path<TrackId>`), so handlers no longer call
  `Id::from_raw`.

## npm detail

`openapi-typescript` 7 declares `typescript ^5` as a peer, and the web app is on TypeScript 6.
`web/package.json` has an `overrides` entry pointing that peer at our TypeScript. It only uses
the compiler's AST printer, and the strict svelte-check of the output is the proof it works.

## Kotlin

The plan says "TS + Kotlin clients". But PLAN §7 puts all Android logic in the Rust
`client-core`, bound to Kotlin with UniFFI. Kotlin then never calls the HTTP API itself, and a
generated Kotlin client would duplicate client-core. Not generated for now; this is an open
question to the owner. `client-core`'s Rust-side API types are the server's own, through the
`chorus-wire` crate (owner's decision, 2026-12-09).

_Updated in session-002 — 2026-12-08._
_Updated in session-005 — 2026-12-09 (chorus-wire)._
_Updated in session-013 — 2026-12-11 (integration tests are one binary per crate: `--test it <module>::`)._
