# Refactor: several scrobble accounts per person

**Status:** built (session 009, `5dcac28`). Stage 2 of applying the schema audit
([design/SCHEMA-AUDIT.md](design/SCHEMA-AUDIT.md), question 2).

## Why
Until now a person had at most **one account per service**: one ListenBrainz account, one Last.fm
account. Five tables were keyed `(user, sink)` with `sink IN ('listenbrainz','lastfm')`:
`scrobble_sink` (the switch), `sink_account` (the credential), `outbox` and `sink_ack` (per listen
and sink), `sink_job` (likes and deletes). That left out:
- a self-hosted scrobble server next to listenbrainz.org (Koito, Maloja, a self-hosted LB),
- Libre.fm next to Last.fm,
- two ListenBrainz-compatible servers at once.

The owner chose (session 009) **several accounts per person**, each with its service and an
address. Adding a service later would have rebuilt five tables, `outbox` among them, the
largest table after `listen`. So the reshape happens now, before the first deploy.

## The owner's decisions
1. **An account is a protocol + an address.** Two protocols: `listenbrainz` (listenbrainz.org,
   Koito, Maloja, a self-hosted LB all accept ListenBrainz's API) and `lastfm` (last.fm, Libre.fm).
   Each account has a base URL. Named services ("Koito", "Libre.fm") are presets in the UI that
   fill in the URL; the schema never lists them, so a new compatible service needs no change.
2. **Loves, hates and deletes go to every account that can take them.** Each account gets its own
   outbox row and retries on its own. Last.fm-protocol accounts can't delete a scrobble (no API),
   as before.
3. **Adding an account offers an optional backfill from a date** (default: none). "Turning
   forwarding on later does not replay history" stays the default.

## Prior art
- **multi-scrobbler** (MIT): any number of "clients" per kind, each with its own URL and
  credentials (ListenBrainz, Last.fm, Maloja, Koito…). We take the idea that a destination is
  *a protocol at a URL*, not a fixed service.
- **Pano Scrobbler** (GPL-3): custom ListenBrainz-compatible and Last.fm-compatible endpoints
  next to the official ones. The same split by protocol.
- **Navidrome** (GPL-3): one ListenBrainz and one Last.fm per user; what we are moving away from.

## The shape
One table replaces `scrobble_sink` and `sink_account`:

```
scrobble_account(
  id PK AUTOINCREMENT, uuid UNIQUE,
  user_id → user ON DELETE CASCADE,
  protocol  CHECK IN ('listenbrainz','lastfm'),
  base_url  CHECK (http:// or https://, no trailing slash),
  enabled, account_name, sealed, generation, state, last_error…, last_ok_at,
  created_at, updated_at,
  UNIQUE (user_id, protocol, base_url))
```

- **One account per (person, protocol, server).** Two accounts of one person on the same server
  make no sense, and the natural key binds the sealed credential (below).
- `outbox(listen_id, account_id)`, `sink_ack(listen_id, account_id)` and `sink_job(account_id, …)`
  reference the account with `ON DELETE CASCADE`.
- **Removing an account drops its queue.** Before, removing the account kept its pending
  deliveries for a later re-add; with account ids a re-added account is a new row. Disabling
  keeps the queue (as before); removing is "forget this destination".
- The credential is sealed with the AAD `(user, protocol, base_url)`: a sealed value copied onto
  another row does not open, and the AAD exists before the row does (it is sealed first).
- `AUTOINCREMENT`: account ids are written into nothing textual today, but a reused id would hand
  a dead account's late answers to a new one.

`Sink` (chorus-domain) stays as the **protocol** enum: it already decides the batch limit, which
jobs are possible and which client is built. What was keyed by `(user, sink)` is keyed by an
account id (`ScrobbleAccountId`); the API names accounts by `ScrobbleAccountUid`.

## How delivery changes
- A listen is queued for **every enabled account** of its user when it is stored (and for the
  backfill range when an account is added with a backfill).
- A pass claims due deliveries **per protocol** (one `ScrobbleSink` per protocol, as before) and
  batches them **per account** (was: per user). `ScrobbleSink::submit(account, listens)`.
- The forwarding adapter (`AccountSink`) caches one client per account, built from the account's
  base URL. Last.fm-protocol accounts use the installation's API key; a non-default base URL gets
  its web-auth page at `<origin>/api/auth/` (Libre.fm's layout).
- A like is queued for every enabled account (whose protocol supports feedback); a delete for
  every account that acknowledged the listen and can delete.

## API (as built)
- `GET /api/sinks`: each account with `id` (uuid), `protocol`, `base_url`.
- `PUT /api/sinks/listenbrainz/token {token, url?, backfill_since?}`: sets (or replaces) the
  account at that server (default: `--lb-url`, listenbrainz.org). A bad `url` is a 422.
- `POST /api/sinks/lastfm/start {url?, backfill_since?}` (the body is required, `{}` for the
  defaults), then `POST /api/sinks/lastfm/finish {token}`: the address and backfill asked for at
  `start` are remembered with the request token (in memory, 60 minutes, for that user only), so
  `finish` can't be pointed at another server.
- `POST /api/sinks/{account}/enable|disable|retry`, `DELETE /api/sinks/{account}`: by uuid;
  someone else's uuid answers 404 like an unknown one.
- `DELETE /api/listens/{id}` answers `deleting_at` / `kept_at` as accounts (`{id, protocol,
  base_url}`), no longer as protocols.
- `GET /api/admin/jobs` outbox counts carry `account` and `base_url`.
- CLI: `chorusd sink lb set|lastfm link <user> [--url U] [--backfill-since YYYY-MM-DD]`;
  `chorusd sink enable|disable|remove|retry <user> <protocol> [--url U]`.

## Decisions made while building
- **Backfill never sends a listen home.** A listen imported from ListenBrainz, backfilled to an
  account at listenbrainz.org, would go back where it came from. Backfill leaves out listens whose
  `import_source` is the account's protocol *when the account is at that protocol's home address*
  (`Sink::default_url()`). A Koito account gets them (that is the point of backfilling it).
  Not covered: Libre.fm imports to a Libre.fm account (`librefm` is not a protocol name); both
  services de-duplicate identical (time, track) scrobbles anyway.
- **The Last.fm endpoint keeps its slash.** `BaseUrl` drops trailing slashes so one address has one
  spelling (and the unique key holds), but Last.fm answers on `/2.0/` and a redirect from `/2.0`
  turns a POST into a GET. `sinks::lastfm_endpoint` adds the slash back for every Last.fm client
  (forwarding, the CLI and the API's link port).
- **Removing an account deletes its queue** (`ON DELETE CASCADE`): the listens stay in chorus;
  only the pending deliveries to that destination go. Disabling keeps the queue.
- **"Now playing" goes to every enabled account** of the protocol; a failure at one doesn't stop
  the others (the last failure is what the caller sees).
- **Test helpers ship in the store** (`chorus_store::sink_test_support::{add_account,
  account_of}`): eight test files in five crates need "this user has an account", and a shared
  helper beats eight copies.

## Tests added
- store `sink.rs`: two servers of one protocol each get every listen, and removing one leaves the
  other's queue; backfill sends the past but not back home; the same address with a trailing
  slash replaces the credential instead of making a second account.
- server `tests/sinks.rs`: two mock ListenBrainz servers each receive the listen with their own
  token, and one being down doesn't hold the other.
- api `tests/accounts.rs`: a second ListenBrainz-protocol account at another address, by uuid
  routes, a bad URL refused, someone else's uuid a 404.
- auth `seal.rs`: a credential sealed for one server does not open for another.

## Failure modes kept
- A late answer about an old credential never changes the account (generation check).
- `needs_auth` holds the account's deliveries without contacting the service.
- An acknowledged listen is never sent again **to that account** (`sink_ack` per account).

_Written in session-009 — 2026-12-10. Updated in session-009 — 2026-12-10 (as built)._

_Updated in session-010 — 2026-12-10 (status: built)._
