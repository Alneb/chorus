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

## Commands (on the server's shell; the web "Devices & keys" page comes with M6)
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

## OIDC login (part 2, same session)
- **`chorus-auth::oidc`:**
  - provider-agnostic: discovery, authorization code + **PKCE (S256)** + nonce + state;
  - the ID token is verified (signature via JWKS, issuer, audience, expiry, nonce);
  - scopes `openid profile groups`;
  - the back-channel HTTP client never follows redirects, with a 15 s timeout;
  - pending logins live in memory (TTL 10 min, at most 1,000; one-shot: the state is removed on use, so a replayed callback is refused).
- **Which chorus user a login becomes** (`resolve_user`):
  1. a linked `(iss, sub)`;
  2. else refused if not in `--oidc-allowed-group`;
  3. else a same-named user **with no identity from that issuer yet** is linked (your existing `owner` account on first login). A user already linked to another subject is never taken over;
  4. else a new user.

  Allowed-group membership is re-checked on every login. `--oidc-admin-group` sets or clears admin on every login (the IdP owns roles). E-mail is never used.
- **Username claim:** `preferred_username`, else `name`. Dex sends only `name`, which the end-to-end test found.
- **Sessions** (migration 0004):
  - a 256-bit random cookie token; only its blake3 hash is stored, with a 30-day sliding expiry (slid at most once a minute, so reads don't all become writes);
  - cookie `__Host-chorus_session; Secure; HttpOnly; SameSite=Lax; Path=/`. `--insecure-cookies` gives plain `chorus_session` for HTTP development on loopback only;
  - `POST /auth/logout` deletes it.
- **`chorus-api` (first routes):**
  - `/auth/oidc/login` → IdP → `/auth/oidc/callback` → cookie → `/`;
  - `/auth/logout`;
  - `GET /api/me`.
- **`Authed<S: RequiredScope>`:** the extractor every `/api` handler takes.
  - A principal is a session (first-party scopes, plus `admin` for admins) or a device (`Authorization: Bearer chk_…`, its own scopes).
  - 401 without credentials, 403 with a missing scope; neither ever echoes a credential.
- **Options** (`chorusd serve`): `--oidc-issuer`, `--oidc-client-id` (default `chorus`), `--oidc-client-secret-file`, `--public-url` (callback = `<url>/auth/oidc/callback`), `--oidc-allowed-group`, `--oidc-admin-group`, `--insecure-cookies`.
- **End-to-end test against a real IdP:** `bash docs/scripts/oidc-e2e.sh`. It runs Dex v2.44 in podman on loopback and scripts the browser with curl.
  It checks: redirect with PKCE → Dex login form → callback → code exchange + ID-token verification → linked to the existing `owner` (admin kept) → cookie → `/api/me` = `{"user":"owner","via":"session"}` → a replayed callback gets 401 → logout → 401 → no secret or code in the log.
  **PASS** (2026-12-08). Not in `gate.sh` (it needs podman and an image pull); run it after touching OIDC code.
  - Lesson: a bcrypt "example hash" recalled from memory did not match its password. The script now embeds one generated and checked with `bcrypt.checkpw`.

## Gate modes (part 3, same session)
- `chorusd serve --gate none|authelia|authelia-strict --trusted-proxy <ip>[,<ip>…] [--gate-admin-group <g>]`.
  A gate without `--trusted-proxy` **refuses to start**: it would trust nobody, and the tempting "fix" would be to trust everybody.
- **`Remote-User` is believed only when all of these hold:**
  - the TCP peer is a trusted proxy (axum connect info);
  - the request is not `Sec-Fetch-Site: cross-site` (the Navidrome 0.65 lesson);
  - the user already exists (the proxy can't create accounts: `chorusd user add` first).
- **Order of trust:** a bearer device key, then a session cookie, then the proxy identity. Explicit credentials win.
- **Admin rights:** `Remote-Groups` with `--gate-admin-group` sets admin per request.
- **`authelia-strict`** is identical on chorus's side; the extra bearer requirement for first-party apps is enforced by the proxy.
- **Tests:**
  - unit (`gate.rs`): trusted vs untrusted peer, unknown peer, cross-site, blank user, gate off;
  - integration (`tests/auth.rs`): the proxy's user → 200 "via proxy" + admin from groups; a direct client forging `Remote-User` → 401; an unknown user → 401.
- **Live:**
  - `--trusted-proxy 127.0.0.1` → `{"user":"owner","admin":true,"via":"proxy"}`; cross-site → 401;
  - `--trusted-proxy 10.9.9.9` → 401, plus a warning "ignored a Remote-User header from an untrusted peer".
- `chorusd serve`'s options moved into a `ServeArgs` struct with its own `serve()` function (main stays a dispatcher).

## Deployment modes (decided in session 004, not built yet)
They replace `--gate none|authelia|authelia-strict`. One wire enum, and every behaviour below is an exhaustive `match` on it.

| Mode | Human login | `Remote-User` read? | In front of chorus | `/` without a session |
|---|---|---|---|---|
| `local` | chorus username/password | no | nothing | chorus login page |
| `oidc` | OIDC (any IdP) | no | nothing | redirect to the IdP |
| `oidc-gated` (**homeserver**) | OIDC only | **no** | Authelia forward-auth on **every** path | redirect to the IdP |
| `proxy-header` | none: the proxy vouches | yes (trusted peer only) | Authelia forward-auth on every path | served |

- **Gate modes protect everything:** `/`, `/api`, `/rest`, `/stream`, `/auth`, with no chorus-specific bypass locations. Clients pass Authelia first, then present chorus credentials.
- **Third-party apps** (Symfonium, scrobblers, Cast) can't log in to Authelia. They get in from trusted networks (WireGuard, which Authelia skips) or with homeserver's existing `apiBypass` shared key. chorus still requires their device API key or derived app password.
- **In the gate modes, OIDC is the only login for people.** Device API keys, app passwords and pairing stay on (the person approving a pairing is already signed in through OIDC).
- **The homeserver mode doesn't use the header,** even though nginx sets it. The owner wants real OIDC sessions. nginx already clears client-sent `Remote-*` headers (server-config `modules/service.nix`), so the session-004 review's "forged header" finding doesn't apply on homeserver.

## Next (rest of M1 auth)
- Short-lived access tokens + rotating refresh tokens for chorus apps (or keep device API keys + signed URLs if that proves enough); the OAuth device-code flow for the TUI.
- Registering chorus as a client in Authelia on homeserver: the deploy session, with your yes.
- `last_seen_at` for devices (rate-limited like sessions).

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (deployment modes)._
