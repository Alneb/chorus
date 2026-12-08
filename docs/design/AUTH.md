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
- **Users have a generation too** (migration 0010): URLs signed for a browser session carry `u<id>` and are checked against the user's current generation, which `chorusd user logout <name>` bumps.
- **`last_seen_at`** (session 004): every device auth path records it: API bearer keys, Subsonic `apiKey` and `u+t+s`/`u+p`, and URLs signed for a device (a Cast receiver *is* that device in use). It goes through one helper, `Store::note_device_seen`. It writes at most once a minute per device: the loaded row is checked first, and the UPDATE re-checks, so concurrent requests write once. A failed write is logged and never fails the request. `chorusd device list` shows it ("seen 5 min ago").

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
- **The login search:** `u+t+s` and `u+p` are checked against each live legacy-login device of that user, in constant time, which also identifies *which* device is calling.
  The loop never returns early, and it is padded to 8 candidates with throwaway passwords. The time therefore doesn't reveal whether the username exists or how many devices it has (review finding 9). A user with more than 8 legacy devices costs a few µs more.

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
chorusd --db chorus.db user passwd owner          # --auth-mode local only; or --password-stdin
chorusd --db chorus.db user logout owner          # every browser session + session-signed URL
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
- **Which chorus user a login becomes** (`resolve_user`; rewritten after review finding 3):
  1. a linked `(iss, sub)`;
  2. else refused if not in `--oidc-allowed-group`;
  3. else, **only with `--oidc-link-existing`**, a user named exactly like the `preferred_username` claim **with no identity from that issuer yet** is linked (your existing `owner` account on first login). The editable `name` claim never links. A user already linked to another subject is never taken over, and a `UNIQUE (user_id, issuer)` index backs this;
  4. else a new user named `preferred_username`, else `name`. If that name is taken, the login is refused with 403 and the reason goes to the log.

  Steps 1, 3 and 4 run in **one write transaction** (`WriteTx::link_oidc_identity`), so two racing first logins can't both link.

  Allowed-group membership is re-checked on every login. `--oidc-admin-group` sets or clears admin on every login (the IdP owns roles). E-mail is never used.
- **Username claim:** `preferred_username`, else `name` (Dex sends only `name`, which the end-to-end test found), but only `preferred_username` may link an existing account (see above).
- **The login is bound to the browser** (review finding 2): `/auth/oidc/login` sets `__Host-chorus_oidc` (`chorus_oidc` with `--insecure-cookies`) to the OIDC `state`, for 10 minutes, HttpOnly, SameSite=Lax. The callback compares it in constant time *before* consuming the pending login, then clears it. Without it, an attacker could finish their own login in a victim's browser.
- **Error bodies are generic** (finding 8). The callback never reflects `error_description`, and a refused identity gets "this identity may not use chorus"; the details go to the log only.
- **Sessions** (migration 0004):
  - a 256-bit random cookie token; only its blake3 hash is stored, with a 30-day sliding expiry (slid at most once a minute, so reads don't all become writes);
  - **an absolute lifetime of 90 days** (`SESSION_MAX_AGE_MS`, checked in the session query), however often it is used: someone removed from the allowed group is out within that bound at the latest (finding 4). For "now", use `chorusd user logout <name>`;
  - cookie `__Host-chorus_session; Secure; HttpOnly; SameSite=Lax; Path=/`. `--insecure-cookies` gives plain `chorus_session` and is **refused unless chorusd listens on loopback**;
  - `POST /auth/logout` deletes it, and wakes every open event socket to re-check at once (finding 7).
- **`chorus-api` (first routes):**
  - `/auth/oidc/login` → IdP → `/auth/oidc/callback` → cookie → `/`;
  - `/auth/logout`;
  - `GET /api/me`.
- **`Authed<S: RequiredScope>`:** the extractor every `/api` handler takes.
  - A principal is a session (first-party scopes, plus `admin` for admins) or a device (`Authorization: Bearer chk_…`, its own scopes).
  - 401 without credentials, 403 with a missing scope; neither ever echoes a credential.
- **Options** (`chorusd serve --auth-mode oidc|oidc-gated`): `--oidc-issuer`, `--oidc-client-id` (default `chorus`), `--oidc-client-secret-file`, `--public-url` (callback = `<url>/auth/oidc/callback`; also the only origin allowed to open the event socket with a cookie), `--oidc-allowed-group`, `--oidc-admin-group`, `--oidc-link-existing`, `--insecure-cookies`.
- **End-to-end test against a real IdP:** `bash docs/scripts/oidc-e2e.sh`. It runs Dex v2.44 in podman on loopback and scripts the browser with curl.
  It checks: redirect with PKCE and the binding cookie → Dex login form → callback → code exchange + ID-token verification → cookie → `/api/me` = `{"user":"owner","via":"session"}` → a replayed callback gets 401 (with and without the cookie) → logout → 401 → no secret or code in the log.
  Since session 004 it also checks that an existing `owner` is **not** taken over through Dex's `name` claim (403, even with `--oidc-link-existing`); then it deletes that account and lets the login create it.
  **PASS** (2026-12-08, again after the session-004 fixes). Not in `gate.sh` (it needs podman and an image pull); run it after touching OIDC code.
  - Lesson: a bcrypt "example hash" recalled from memory did not match its password. The script now embeds one generated and checked with `bcrypt.checkpw`.

## Proxy header trust (part 3, same session; now mode `proxy-header`)
- _Originally `--gate none|authelia|authelia-strict`. Session 004 replaced it with `--auth-mode` (below); the header rules are unchanged and now run **only** in `proxy-header`._
- `chorusd serve --auth-mode proxy-header --trusted-proxy <ip>[,<ip>…] [--proxy-admin-group <g>]`.
  Without `--trusted-proxy` it **refuses to start**: it would trust nobody, and the tempting "fix" would be to trust everybody.
  Peers and the configured addresses are compared in canonical form (`::ffff:10.0.0.2` = `10.0.0.2`), so a dual-stack listener still matches.
- **`Remote-User` is believed only when all of these hold:**
  - the TCP peer is a trusted proxy (axum connect info);
  - the request is not `Sec-Fetch-Site: cross-site` (the Navidrome 0.65 lesson);
  - the user already exists (the proxy can't create accounts: `chorusd user add` first).
- **Order of trust:** a bearer device key, then a session cookie, then the proxy identity. Explicit credentials win.
- **Admin rights:** `Remote-Groups` with `--proxy-admin-group` sets admin per request.
- (The old `authelia-strict` was identical on chorus's side; it is gone.)
- **Tests:**
  - unit (`mode.rs`): trusted vs untrusted peer, unknown peer, cross-site, blank user;
  - integration (`tests/auth.rs`): the proxy's user → 200 "via proxy" + admin from groups; a direct client forging `Remote-User` → 401; an unknown user → 401.
- **Live:**
  - `--trusted-proxy 127.0.0.1` → `{"user":"owner","admin":true,"via":"proxy"}`; cross-site → 401;
  - `--trusted-proxy 10.9.9.9` → 401, plus a warning "ignored a Remote-User header from an untrusted peer".
- `chorusd serve`'s options moved into a `ServeArgs` struct with its own `serve()` function (main stays a dispatcher).

## Deployment modes (decided and built in session 004)
`chorusd serve --auth-mode local|oidc|oidc-gated|proxy-header` (env `CHORUS_AUTH_MODE`, default `local`) replaces `--gate`.
- **One wire enum, `chorus_domain::login::AuthMode`.** Every behaviour below is an exhaustive `match` on it: `login_methods`, `reads_remote_user`, `redirects_to_idp`, `needs_oidc`, `needs_trusted_proxy`.
- **`chorus_api::mode::Deployment` carries what its mode needs:** `Local(PasswordLogins)`, `Oidc(Oidc)`, `OidcGated(Oidc)`, `ProxyHeader(ProxyTrust)`. So header trust can't exist outside `proxy-header`, and an OIDC mode can't lack a provider.
- **Start-up validation** (`mode::validate`): the OIDC modes need `--oidc-issuer`, and `proxy-header` needs `--trusted-proxy`. Options a mode would *ignore* are refused too (an issuer in `local`, a trusted proxy in an OIDC mode), so nobody believes in a protection that isn't there. `--public-url` must be an http(s) URL.
- **`GET /api/auth/methods`** (public) → `{"mode":"oidc-gated","methods":["oidc"],"redirect_to_idp":true}`.
  - The web UI (`web/src/lib/session.ts`) asks `/api/me`; on 401 it asks this, then goes to `/auth/oidc/login`, shows the password form, or explains that the proxy didn't vouch.
  - The TUI and apps use it to pick a login. Routes a mode doesn't offer answer **404 with the mode named**.
- Device API keys, derived Subsonic app passwords and signed URLs work in **every** mode.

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

## Password login (mode `local` only; session 004)
- **Storage** (migration 0009): `user.password_hash`, an argon2id PHC string (`$argon2id$v=19$m=19456,t=2,p=1$…`, the crate defaults = the OWASP baseline). A CHECK accepts only that prefix. The parameters travel with the hash, so raising them later needs no migration. NULL means no password (OIDC, proxy or keys only).
- **`chorusd user passwd <name>`**: two prompts without echo (rpassword), or the first line of stdin with `--password-stdin`. 8 characters minimum, 1024 bytes maximum.
- **`POST /auth/login`** `{"username","password"}` → 204 + session cookie (session method `local`).
- **`POST /api/auth/token`** `{"username","password","device_name","kind"}` → 201 with a new device: `api_key` (**shown once**), its scopes, and the app password for `subsonic_app`. A duplicate name gets 409, a blank one 400. This is how the TUI logs in without an IdP; the key then works in every mode.
- Both take **JSON only**. A cross-site HTML form can't send `application/json` without a CORS preflight, which chorus never answers, so login CSRF is closed without a token.
- **Unknown users cost the same:** with no user (or no password) the attempt is verified against a dummy argon2id hash with the same parameters. Wrong password, unknown user and password-less user all give the same 401 body ("wrong username or password"); a test checks this.
- **Rate limit** (in memory): 10 failures per (username, TCP peer) in 10 minutes lock that pair until the window ends → **429 + `Retry-After`**, even with the right password. A success clears the pair; at most 10,000 pairs are tracked.
  - Behind a reverse proxy every peer is the proxy, so the limit is per username. That is why `local` is meant for setups with nothing in front.
  - A restart forgets the counters, which is acceptable for one home server.
- **At most 2 argon2 verifications at once** (a semaphore, on blocking threads): each takes 19 MiB, and the server's budget is 256 MiB PSS.
- In any other mode both routes answer 404 naming the mode.
- **Web:** `web/src/lib/PasswordLogin.svelte`, bare HTML (the owner: no styling until M7).

## Security review fixes (session 004)
The read-only review found nine issues (session-004 log); #1 was a false positive on homeserver. Fixed:

| # | Finding | Fix |
|---|---|---|
| 2 | OIDC `state` not bound to the browser (login CSRF) | `__Host-chorus_oidc` state cookie, checked before the pending login is consumed |
| 3 | First login could take over an account by the editable `name`; the check raced outside the write | Link only by `preferred_username`, only with `--oidc-link-existing`, inside one write tx; `UNIQUE (user_id, issuer)` (migration 0010) |
| 4 | Sessions survive removal from the allowed group | 90-day absolute lifetime; `chorusd user logout <name>` |
| 5 | `/api/events` had no Origin check (sibling subdomains could ride the cookie) | Cookie-borne principals (session, proxy) must come from `--public-url`'s origin, else 403; device keys are explicit and exempt |
| 6 | URLs signed for a user (`u<id>`) couldn't be revoked | `user.generation` is in the signature; logout-everywhere bumps it; a deleted user's URLs fail |
| 7 | Sockets lived ~90 s after logout, using the stale principal | `/auth/logout` wakes every socket via a `watch`; each re-check replaces the principal (fresh scopes for Connect) |
| 8 | The callback reflected `error_description`; resolve errors named users | Generic bodies, details in the log only |
| 9 | `/rest` timing revealed which usernames exist | Constant work: no early return, padded to 8 candidates |
| — | Hardening | `--insecure-cookies` only on loopback; IPv4-mapped peers and `--trusted-proxy` canonicalised (`Peer` extractor) |

## Failure modes (what happens, and what to do)
- **"an account named X already exists" in the log, 403 at the callback:** the first OIDC login's name is taken.
  - If X is really you, start once with `--oidc-link-existing` (your IdP must send `preferred_username`; Dex v2.44's static users don't, so the e2e test checks the 403).
  - Otherwise rename one of the accounts.
- **429 on login:** wait for `Retry-After`, or restart chorusd (the counters are in memory).
- **A browser session's socket gets 403:** the page isn't at `--public-url`'s origin (a dev server on another port, say). Set `--public-url` to where the browser really is.
- **`chorusd user logout` while the server runs:** sessions and session-signed URLs fail at once, because the database is the source of truth. Open sockets notice at their next re-check (≤ 60 s): the CLI is another process and can't wake them.
- **Removed from the allowed group:** the next OIDC login is refused. An existing session lasts until its sliding (30 d idle) or absolute (90 d) expiry, or until `user logout`.
- **Start-up refusals:** a missing or extra option for the mode; `--insecure-cookies` off loopback; `--public-url` that isn't http(s). Each says what to change.
- **`last_seen_at` write fails** (a long scan holding the writer past the 5 s busy timeout): a warning, and the request goes on.

## Prior art (surveyed in session 004, as the owner asked; from the projects' docs and code as remembered, not re-checked online in this session)
- **Navidrome:** `ReverseProxyUserHeader` (default `Remote-User`) + `ReverseProxyWhitelist` (CIDRs), and it auto-creates users from the header. Its 0.65 advisory (a cross-site request riding the proxy login) is why chorus refuses `Sec-Fetch-Site: cross-site` and never creates users from the header. Login throttling: `AuthRequestLimit` per IP over `AuthWindowLength` on `/auth/login`.
- **Jellyfin:** pluggable authentication providers (default: local passwords, PBKDF2-SHA512) plus plugins (LDAP, SSO-Auth for OIDC). Lockout: per-user `LoginAttemptsBeforeLockout` *disables the account*, which lets anyone lock a user out. chorus locks the (username, peer) pair for a window instead.
- **gonic:** stores Subsonic passwords in clear so token auth can be checked. chorus derives per-device app passwords instead (above).
- **Crates used:** `argon2` (RustCrypto, MIT/Apache-2.0) and `rpassword` (Apache-2.0); credited in docs/CREDITS.md.
- **Considered, not used:** `governor` (GCRA, keyed limiters). It counts every request, while chorus must count **failures** and clear them on success, and the hand-written limiter is ~60 lines with tests.

## Next (rest of M1 auth)
- Native pairing (`/api/auth/device/*`) and the IdP device flow (`/api/auth/oidc/*`): another agent, in a worktree, to merge.
- Registering chorus as a client in Authelia on homeserver: the deploy session, with your yes.

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (deployment modes)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (modes built, password login, review fixes)._
