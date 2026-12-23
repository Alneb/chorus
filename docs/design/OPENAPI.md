# OpenAPI and the generated TypeScript types

How the native API describes itself as an OpenAPI 3.1 document, and how the web app's types are made from it. It is for
contributors who change a route or a body.

## Where things are

| What | Where |
|---|---|
| The document, served | `GET /api/openapi.json`, without credentials |
| The document, committed | [`docs/api/openapi.json`](../api/openapi.json) |
| Its root, security schemes and tags | `crates/chorus-api/src/openapi.rs` |
| Route registration | `documented()` in `crates/chorus-api/src/lib.rs` |
| Bodies and socket messages | `crates/chorus-wire`, feature `openapi` |
| Ids and enums | `crates/chorus-domain/src/openapi.rs`, feature `openapi` |
| Tests | `crates/chorus-api/tests/it/openapi.rs` |
| TypeScript generator | `web/scripts/gen-api.mjs`, which writes `web/src/lib/api/schema.ts` |
| TypeScript client | `web/src/lib/api/client.ts`, on openapi-fetch |

## After a change to the API

```sh
CHORUS_BLESS=1 cargo test -p chorus-api --test it openapi::   # rewrite docs/api/openapi.json
git diff docs/api/openapi.json                                # review it: it is the contract
(cd web && npm run gen:api)                                   # rewrite schema.ts
bash docs/scripts/gate.sh                                     # checks both, and the web app's types
```

The gate fails when either file is stale. Both are committed, so building the web app needs neither a running server nor
a Rust toolchain.

## How it is kept true

- **The schemas are the types.** [utoipa](https://github.com/juhaku/utoipa) derives each schema from the same Rust type
  that is serialised, so the document cannot name a field the JSON lacks.
- **A route cannot exist without its description.** `utoipa_axum::routes!` registers a handler and its description in one
  call. The one route added in another way is `/api/openapi.json` itself.
- **Both ends share the bodies.** `chorus-wire` is used by the server and by `chorus-client-core`, so the Rust clients
  decode the very types the document is made from. Kotlin reaches the API through `chorus-client-core`, and no Kotlin
  client is generated.
- **The feature stays off elsewhere.** Only `chorus-api` turns on `openapi`, so the clients do not compile utoipa.

The tests check that the snapshot is current, that every `$ref` resolves and that operation ids are unique.

## Ids

The server keeps ids apart by type: a `Uid<Track>` is not a `Uid<Release>`. The generated types keep that. Each kind has a
named schema (`TrackUid`, `ReleaseUid`), which the generator turns into a branded type:

```ts
export type Brand<T, B extends string> = T & { readonly __brand: B };
// TrackUid is Brand<string, "TrackUid">
```

Passing an album's id where a track's belongs is then an error in TypeScript too. Integers whose schema name ends in `Id`,
such as paging cursors, are branded in the same way. A new kind of id needs no change to the generator, and `client.ts`
holds assertions that fail to compile if the branding is lost.

## Security

| Scheme | Credential |
|---|---|
| `device_key` | `Authorization: Bearer chk_…` |
| `session` | The cookie `__Host-chorus_session` |

Each operation lists the scope a device key needs as the role of its `device_key` requirement, for instance
`["library"]`. Operations with only `session` refuse device keys. Streams, pictures and the sign-in routes declare
`security: [{}]`: their credential is the signed URL or the request itself.

## The WebSocket

OpenAPI cannot describe a socket beyond its upgrade (`GET /api/events`, `101`). Its messages are listed as components, so
that they are generated too: `Push` from the server and `ClientMsg` from the client. [Sync](SYNC.md) and
[Connect](CONNECT.md) explain them.

## Rules for new types

- Spell an id by its alias (`TrackUid`), not as a generic; the derive needs a plain name.
- List an enum that is used only in a path or a query in `openapi.rs`, or inline it. The derive collects components from
  bodies only.
- Model a message that is one of several as a plain enum of tagged enums. An `untagged` attribute on a single variant is
  ignored by the derive, which then describes a tag that is never sent.
- Give every operation an explicit `operation_id`.
- `openapi-typescript` asks for TypeScript 5; `web/package.json` overrides that to the version the web app uses.
