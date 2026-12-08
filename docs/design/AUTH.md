# Auth, part 1: devices, API keys, derived app passwords, signed URLs

_M1, session 001 (2026-12-08). It replaces the temporary single-password login. Background: [ADR 0006](../adr/0006-auth-oidc-gate.md), [research/05](../research/05-oidc-authelia-gate.md)._

## The model
- **Every client is a device of a user,** with a kind (`chorus_app | subsonic_app | scrobbler | capture`, the `DeviceKind` wire enum) and a set of scopes (`Scope` wire enum).
  The kind picks the default scopes: a Subsonic app gets `library, stream, playlists, scrobble`; a scrobbler only `scrobble`.
- **Credentials per device, never shared:**

  | Credential | Stored as | Used by |
  |---|---|---|
  | API key `chk_` + 64 hex (256 random bits) | **blake3 hash only.** Shown once at creation | OpenSubsonic `apiKey`; later the LB token and the Atlas plugin |
  | App password (32 hex) | **not stored at all:** `HMAC-SHA256(server key, "app-password", device id, generation)` | legacy Subsonic `u+t+s` / `u+p`, only for devices with `legacy_login` (on by default for `subsonic_app` only) |
  | Signed URL `sig` | not stored: HMAC over (resource, device, generation, expiry) | stream/cover URLs for Cast, Android Auto, players that can't send headers (the native API hands them out) |
- **The server key** is 32 random bytes in `server.key` next to the DB (or `--server-key`), created on first use with mode 0600 (written to a temp file, then renamed).
  A wrong-length file is refused, never "fixed". **Back it up with the database.** Losing it changes every app password and signed URL; API keys survive, because they are stored as hashes.
- **Revoking a device** bumps its `generation` and deletes its key hashes. Its keys, app password and every URL signed for it then stop working at once, with no revocation list.

## Why app passwords are derived, not hashed (the owner asked)
- Subsonic token auth sends `md5(password + salt)` with a fresh salt on every request. To check it, the server must compute the same md5, so it must be able to *produce* the password.
  A stored hash can't do that (`md5(hash + salt)` is something else). The only legacy mode a hash could check, `p=`, puts the password itself in every URL.
- Deriving it with an HMAC means **the database alone reveals nothing**. Someone with both the database and the key file can recompute the passwords, which is the same exposure as encrypting them would have.
  It also needs no extra cipher and no stored ciphertext.

## OpenSubsonic authorisation
- **Each `Method` has an `access()`, an exhaustive match**, so a new method can't be added without deciding its access:
  - `Public`: `getOpenSubsonicExtensions` (the spec);
  - `AnyDevice`: `ping`, `getLicense`;
  - `Scope(library)` for browsing and search, `Scope(stream)` for stream/download/cover, `Scope(scrobble)` for scrobble.
- **Errors:**
  - 40 wrong username or app password;
  - 44 invalid API key;
  - 43 more than one mechanism or a missing piece;
  - **50** valid device without the needed scope.
- **The login search:** `u+t+s` and `u+p` are checked against each live legacy-login device of that user (a handful), in constant time, which also identifies *which* device is calling.

## Logging hygiene
- Subsonic puts credentials in the query string. The HTTP trace span records the method and **path only**.
- Verified: with `RUST_LOG=trace`, a request carrying a marker password left no trace of it in the log.
- `Secret<T>` (no Display/Serialize, Debug prints `***`) wraps keys and passwords. `ServerKey`'s Debug prints `ServerKey(***)`.

## Commands (on the server's shell; the web "Devices & keys" page comes with M7)
```
chorusd --db chorus.db user add owner --admin
chorusd --db chorus.db device add --name "Symfonium on the phone"            # kind subsonic_app
chorusd --db chorus.db device add --name "Pano Scrobbler" --kind scrobbler
chorusd --db chorus.db device list
chorusd --db chorus.db device password 3    # print the derived app password again
chorusd --db chorus.db device revoke 3
```
`device add` prints the API key **once**, and the app password if the device has legacy login. In Symfonium: username `owner`, password = the app password (or the API key, where supported).

## Verified on the real database (2026-12-08)
- One user and two devices:
  - the API key → `getArtists` OK;
  - md5 token+salt → OK; app password → OK; wrong → 40.
- Revoked device 1: its key → 44, its password → 40.
- `server.key` is `-rw-------`. Neither secret appeared in the server log.

## Next (rest of M1 auth)
- OIDC login (code + PKCE with discovery, linked by `(iss, sub)`), first against a local test identity provider (owner's choice), Authelia at deploy time.
- The web BFF session cookie; short-lived access tokens + rotating refresh tokens for chorus apps; the device-code flow for the TUI.
- Gate modes (`none | authelia | authelia-strict`), trusting `Remote-User` only from the proxy.
- `last_seen_at` updates (rate-limited, so reads don't turn into writes).

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
