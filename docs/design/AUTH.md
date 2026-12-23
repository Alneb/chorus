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
- **Users have a generation too** (`user.generation`): URLs signed for a browser session carry `u<id>` and are checked against the user's current generation, which `chorusd user logout <name>` bumps.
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
- **The IdP is found at first use, not at startup** (`chorus-auth::at_idp`, session-017). The owner, 2026-12-13: "chorus should open even if authelia is down". Discovery used to run before the server listened, so an IdP that was down, or a boot where chorus starts first, stopped chorus with `OIDC discovery … failed`. Now:
  - the browser login (`Oidc`) and the device flow's keys (`DeviceTokens`) are each an `AtIdp`, fetched by the first use that needs them;
  - a background task keeps trying (5 s, doubling to 5 min). It logs the first failure once, and logs again when the IdP answers;
  - while the IdP is down, chorus answers everything else, and device keys and Subsonic passwords work. `/auth/oidc/login`, its callback and the device-flow exchange answer **503**: "the sign-in service can't be reached right now";
  - only bad settings stop startup: no issuer, or an unreadable client secret file;
  - `GET /api/auth/methods` names the issuer and device client without asking the IdP;
  - tested by `modes::chorus_serves_while_the_identity_provider_is_down_and_finds_it_later` (503, then 303 once the IdP is up) and by running chorusd with `--oidc-issuer http://127.0.0.1:1`.
- **Which chorus user a login becomes** (`resolve_user`; rewritten after review finding 3):
  1. a linked `(iss, sub)`;
  2. else refused if not in `--oidc-allowed-group`;
  3. else, **only with `--oidc-link-existing`**, a user named exactly like the `preferred_username` claim **with no identity from that issuer yet** is linked (your existing `owner` account on first login). The editable `name` claim never links. A user already linked to another subject is never taken over, and a `UNIQUE (user_id, issuer)` index backs this;
  4. else a new user named `preferred_username`, else `name`. If that name is taken, the login is refused with 403 and the reason goes to the log.

  Steps 1, 3 and 4 run in **one write transaction** (`WriteTx::link_oidc_identity`), so two racing first logins can't both link.

  Allowed-group membership is re-checked on every login. `--oidc-admin-group` sets or clears admin on every login (the IdP owns roles). E-mail is never used.

  **The admin group, as checked in session 021 (2026-12-14):** with `--oidc-admin-group` (`CHORUS_OIDC_ADMIN_GROUP`, `chorus-admin` on the owner's server), every login sets the role from the groups the IdP names: a member becomes admin (also one an admin or the CLI made admin before), a non-member stops being one (the IdP owns roles; a role given by the CLI or the admin page lasts only until that person's next login). Authelia 4.39+ keeps `groups` (and the username) out of the ID token, so when a group rule is set and the token names no groups, chorus asks the IdP's userinfo endpoint with the login's access token and takes its `groups`. **When nobody names the groups** (userinfo down, or silent about groups; a device-flow login from an app older than 0.0.14, which brings only an ID token) the role is **left as it is** and the login says so in the log: before session 021 such a login counted as "in no group" and demoted the admin, which is how a CLI-made admin could lose the role at the next IdP login. An empty `groups` list that the IdP did send is a non-member. With `--oidc-allowed-group`, unnamed groups still refuse the login (fail closed). Tests: `chorus-auth` `the_admin_role_changes_only_on_groups_the_idp_named`, `chorus-api` `modes::the_admin_group_from_userinfo_sets_the_role_at_every_login` (fake IdP whose userinfo is the only source of groups: member, removed, back, userinfo down, userinfo silent). The TUI's device-flow login sends its access token with the ID token, and chorus asks userinfo with it the same way [G-379]; an answer about anybody but the ID token's subject is dropped (`pairing::an_idp_device_login_learns_its_groups_from_userinfo`).

  <a id="groups"></a>**Groups (2026-12-23, `chorus-auth::roles`, `chorus-store::following`; written, its tests unrun):** beside the admin group there is a guest group (`CHORUS_OIDC_GUEST_GROUP`) and a member group (`CHORUS_OIDC_MEMBER_GROUP`, only beside it). All are applied in one place at every login that names groups, for the browser, the device flow and `Remote-Groups`:
  - admin wins over guest, guest over member (the safe side); a guest loses `curate`; a member who becomes a guest starts with an empty queue, as when an admin does it by hand;
  - in none of them, or nobody named them: an account that exists stays what it is, a **new** one is a guest from its first moment (the same transaction that makes it);
  - without a guest group nothing of this happens. A member group rather than the allowed group says who is a member, because the allowed group refuses everybody else at the door, guests included;
  - `user.said_admin` and `user.said_guest` keep what the groups decided last, so the People page can say that a switch there lasts until the next sign-in. They are forgotten at start when the setting is gone.

  **How soon a change counts:** rights are read from the user's row with every request, so one login changes every session and token of that person at once. chorus hears nothing between logins, so with a guest group each person must sign in anew every 7 days (`CHORUS_OIDC_SIGN_IN_AGAIN_DAYS`): a job every 5 minutes sets `user.paused_at` for whoever's `confirmed_at` is older, and their sessions, device keys, app passwords and signed addresses are refused until the next login clears it. Nothing is deleted or revoked. **While the IdP can't be reached nobody waits** (owner, 2026-12-13): before it stops anybody, the job reads the IdP's discovery document and keys itself, over chorus's own connection, so no client can pretend an outage; if that fails, it lets everybody who waits go on. A disabled account is another column and stays out. The days count from the first start with the setting, never backwards. **Refresh tokens were looked at and left out:** Authelia 4.39 answers a refresh for a person who is gone as it does when its directory can't be reached (its userinfo then just names no groups), so chorus couldn't tell a removed friend from an outage; they also need a consent screen and a stored secret for each person.
- **Username claim:** `preferred_username`, else `name` (Dex sends only `name`, which the end-to-end test found), but only `preferred_username` may link an existing account (see above).
- **The login is bound to the browser** (review finding 2): `/auth/oidc/login` sets `__Host-chorus_oidc` (`chorus_oidc` with `--insecure-cookies`) to the OIDC `state`, for 10 minutes, HttpOnly, SameSite=Lax. The callback compares it in constant time *before* consuming the pending login, then clears it. Without it, an attacker could finish their own login in a victim's browser.
- **Error bodies are generic** (finding 8). The callback never reflects `error_description`, and a refused identity gets "this identity may not use chorus"; the details go to the log only.
- **Sessions** (table `session`):
  - a 256-bit random cookie token; only its blake3 hash is stored, with a 30-day sliding expiry (slid at most once a minute, so reads don't all become writes);
  - **an absolute lifetime of 90 days** (`SESSION_MAX_AGE_MS`, checked in the session query), however often it is used: someone removed from the allowed group is out within that bound at the latest (finding 4). For "now", use `chorusd user logout <name>`;
  - cookie `__Host-chorus_session; Secure; HttpOnly; SameSite=Lax; Path=/`. `--insecure-cookies` gives plain `chorus_session` and is **refused unless chorusd listens on loopback**;
  - `POST /auth/logout` deletes it, and wakes every open event socket to re-check at once (finding 7).
- **`chorus-api` (first routes):**
  - `/auth/oidc/login[?return_to=<path>]` → IdP → `/auth/oidc/callback` → cookie → `return_to` or `/` (§"Return after login" below);
  - `/auth/logout`;
  - `GET /api/me`.
- **`Authed<S: RequiredScope>`:** the extractor every `/api` handler takes.
  - A principal is a session (first-party scopes, plus `admin` for admins) or a device (`Authorization: Bearer chk_…`, its own scopes).
  - **A device may manage the server** (session-017). The owner, 2026-12-13, chose "admin in apps too" over the earlier rule (session 007: admin is browser-only). A device carries `admin` only when it was granted. Every route still requires its user to be an admin, so taking a user's admin role away also stops their devices. There are two ways to grant it:
    - **At sign-in:** `admin: true` in `DeviceStart`, `TokenRequest` or `DeviceExchange`. It is granted only when the user is an admin. A pairing shows the approver "it also asks to manage the server".
    - **From a browser:** `POST /api/devices/{id}/admin`, for one's own device. Only an admin may turn it on; anyone may turn it off. A device key is refused here, so no key can raise itself or another.
    - `/api/me` answers `manage`: whether *this credential* may manage the server. The web shows the Server page by it.
    - Revoking takes effect at once: the device's generation is bumped, as on revoke.
  - 401 without credentials, 403 with a missing scope; neither ever echoes a credential.
- **Options** (`chorusd serve --auth-mode oidc|oidc-gated`): `--oidc-issuer`, `--oidc-client-id` (default `chorus`), `--oidc-client-secret-file`, `--public-url` (callback = `<url>/auth/oidc/callback`; also the only origin allowed to open the event socket with a cookie), `--oidc-allowed-group`, `--oidc-admin-group`, `--oidc-member-group`, `--oidc-guest-group`, `--oidc-sign-in-again-days`, `--oidc-link-existing`, `--insecure-cookies`.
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
- **Guests:** `--proxy-guest-group` and `--proxy-member-group` work as with OIDC, but are stored when they change something, since the person's apps don't come through the proxy.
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
- **Storage:** `user.password_hash`, an argon2id PHC string (`$argon2id$v=19$m=19456,t=2,p=1$…`, the crate defaults = the OWASP baseline). A CHECK accepts only that prefix. The parameters travel with the hash, so raising them later needs no migration. NULL means no password (OIDC, proxy or keys only).
- **`chorusd user passwd <name>`**: two prompts without echo (rpassword), or the first line of stdin with `--password-stdin`. 8 characters minimum, 1024 bytes maximum.
- **`POST /auth/login`** `{"username","password"}` → 204 + session cookie (session method `local`).
- **`POST /api/auth/token`** `{"username","password","device_name","kind"}` → 201 with a new device: `api_key` (**shown once**), its scopes, and the app password for `subsonic_app`. A duplicate name gets 409, a blank one 400. This is how the TUI logs in without an IdP; the key then works in every mode.
- Both take **JSON only**. A cross-site HTML form can't send `application/json` without a CORS preflight, which chorus never answers, so login CSRF is closed without a token.
- **Unknown users cost the same:** with no user (or no password) the attempt is verified against a dummy argon2id hash with the same parameters. Wrong password, unknown user and password-less user all give the same 401 body ("wrong username or password"); a test checks this.
- **Rate limit** (in memory): 10 failures per (username, client address) in 10 minutes lock that pair until the window ends → **429 + `Retry-After`**, even with the right password. A success clears the pair; at most 10,000 pairs are tracked.
  - The client address is the TCP peer, or what a `--forwarded-for-from` proxy reports (§"Client address"). Behind a proxy that isn't configured, every peer is the proxy, so the limit is per username.
  - A restart forgets the counters, which is acceptable for one home server.
- **At most 2 argon2 verifications at once** (a semaphore, on blocking threads): each takes 19 MiB, and the server's budget is 256 MiB PSS.
- In any other mode both routes answer 404 naming the mode.
- **Web:** `web/src/lib/PasswordLogin.svelte`, bare HTML (the owner: no styling until M6).

## Security review fixes (session 004)
The read-only review found nine issues (session-004 log); #1 was a false positive on homeserver. Fixed:

| # | Finding | Fix |
|---|---|---|
| 2 | OIDC `state` not bound to the browser (login CSRF) | `__Host-chorus_oidc` state cookie, checked before the pending login is consumed |
| 3 | First login could take over an account by the editable `name`; the check raced outside the write | Link only by `preferred_username`, only with `--oidc-link-existing`, inside one write tx; `UNIQUE (user_id, issuer)` |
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

## Device logins (part 4, session 004): every path ends in a device API key
The owner decided: "a login flow can give it an api key as well", with no access/refresh tokens. So both flows below end with a device (kind and scopes as in "The model") and its `chk_` key, returned **once** in the final response. Revoking works as for every device.

### Prior art surveyed (owner's rule: look before building)
| System | What it does | What we take | What we avoid |
|---|---|---|---|
| RFC 8628 (device authorization grant) | device code + user code, poll with `authorization_pending` / `slow_down` / `access_denied` / `expired_token` | the whole wire shape, so one client poll loop serves chorusd and any IdP | — |
| GitHub (`gh auth login`) | 8 chars `XXXX-XXXX`, 15 min, poll every 5 s | the code format; a one-click URL beside the typed code | 15 min: 10 min is enough on a LAN, and shortens the phishing window |
| Jellyfin Quick Connect | 6-char code shown on the new client, approved from any signed-in client | approval from an existing session, which works in every deployment mode | short codes with no visible limit. The owner's homeserver WAF kill-switches `/QuickConnect/*` (server-config SECURITY-REVIEW S10: pre-auth surface no native client needs). Our start endpoint is rate-limited, and our codes are 2^34.6 |
| plex.tv/link | 4-char code typed on a web page | — | 4 characters: guessable without a strict entry limit |
| Spotify / YouTube on TVs | QR code or short code; the phone shows which device asks | show the requesting device's name, kind, address and age before approving | auto-approving from a link: the person must press Approve |
| Tailscale login links | one URL to click, approve in the browser | `verification_uri_complete` (`/pair?code=…`) prefills the code | the link alone never approves |
| Authelia ≥ 4.39 | implements RFC 8628 (`urn:ietf:params:oauth:grant-type:device_code`, release v4.39.0, PR #8082); endpoint in discovery as `device_authorization_endpoint` | the IdP device flow below | — |
| `openidconnect` crate (already used for the browser login) | an RFC 8628 client with polling and `slow_down` | the TUI's IdP device flow uses it, not hand-written OAuth | — |

Lessons applied to the design:
1. The approve page shows **where and when** the request came from. That is RFC 8628 §5.4's remote-phishing defence: an attacker starts a pairing and sends you the code.
2. **Entering a wrong code has a budget:** 10 wrong codes per person per 10 minutes, then 429. Approving a stranger's code would put *their* device on *your* account.
3. **Starting a pairing is rate-limited** to 10 per minute per peer address, and live requests are capped at 1,000.
4. An approval is always a deliberate POST from a signed-in person. It is never a GET, and never comes from a device key.

### Native pairing (all deployment modes)
```
device                                   chorusd                        person (signed in)
POST /api/auth/device/start  ─────────▶  device_code (secret), user_code, /pair?code=…
                                                                ◀──── opens /pair, POST …/pending (sees name, kind, address, age)
POST /api/auth/device/token  ─────────▶  400 authorization_pending
                                                                ◀──── POST …/approve (or …/deny)
POST /api/auth/device/token  ─────────▶  200 {device_id, device_name, kind, scopes, api_key, app_password}   (once)
```
- **Codes** (`chorus-auth::pairing`):
  - **Device code:** `chd_` + 64 hex (256 random bits). Only its blake3 hash is kept, so a heap dump yields nothing redeemable.
  - **User code:** 8 letters from RFC 8628 §6.1's 20 consonants (`BCDFGHJKLMNPQRSTVWXZ`), shown `XXXX-XXXX`. The alphabet has no vowels, so no words, and no 0/O or 1/I/L. Typing is lenient: case, dashes and spaces are ignored.
- **Timing:** a request lives 10 minutes and may be polled every 5 s. A faster poll gets `slow_down`, and the interval grows by 5 s each time and never shrinks. An expired request still answers `expired_token` for 10 more minutes, then `invalid_grant`.
- **State:** pending requests live in memory only, as the OIDC pending logins do. They are bounded (1,000; a flood drops the oldest) and one-shot: a delivered approval or denial is removed, so a second poll gets `invalid_grant`. A restart forgets pending pairings, and the device simply starts again.
- **Who may approve:** a browser session (password login in `local`, OIDC otherwise) or the trusted proxy's user (`proxy-header`).
  - **A device key is refused (403).** A stolen key must not mint more keys.
  - `Sec-Fetch-Site: cross-site` is refused too. The session cookie is `SameSite=Lax`, so a cross-site POST carries no cookie anyway.
- **Rate limits:** `start` allows 10 per minute per TCP peer. Wrong user codes allow 10 per person per 10 minutes (on `pending`, `approve`, `deny`).
- **The approval page:** `<public_url>/pair`. It is bare semantic HTML with no styling (owner decision; design waits for M6): a code field prefilled from `?code=`, Look up, then Approve / Deny with the device's name, kind, address and age.
- **The key response** is the same body as `POST /api/auth/token` (`NewDeviceKey`). Device names are unique per user. A pairing or IdP-flow login whose name is taken gets a suffix (`laptop TUI (2)`, up to 9) instead of failing after the person approved. `chorus login` then calls `/api/me` with the new key, which proves the key works and gives the user name to store.
- **The approval is logged** as `pairing decided` (user, device, kind, address, approve).

### IdP device flow (oidc modes)
```
TUI ── RFC 8628 at the IdP, as public client `chorus-tui` (scopes openid profile groups) ──▶ ID token
TUI ── POST /api/auth/oidc/device-exchange {id_token, access_token?, device_name, kind} ──▶ chorusd ──▶ {api_key …} (once)
```
- `GET /api/auth/methods` says whether it's on, in `device_login`: `{pairing: true, idp_device: {issuer, client_id, scopes} | null}` (from `DeviceLogin::methods()`).
- **Verification** (`chorus-auth::device_flow`):
  - the signature against the IdP's JWKS, the issuer and the expiry, as for the browser login;
  - the **audience is `--oidc-device-client-id`** (default `chorus-tui`), not chorus's own client;
  - **no nonce.** The device grant's authorization request carries only `client_id` and `scope` (RFC 8628 §3.1), so nothing could bind a nonce. Replay is bounded instead by the next two rules;
  - `iat` at most **5 minutes** old (60 s of clock skew tolerated into the future);
  - **one-shot:** a token's hash is remembered until it could no longer pass the age check.
- **The user** comes from the browser login's `resolve_user` (allowed group, linking, groups), so both logins map a person identically.
- **The client** (`chorus-client-core::login::Idp`) uses `openidconnect`'s device grant. The server only needs the issuer to discover the JWKS; the TUI discovers `device_authorization_endpoint` itself and says so clearly if the IdP has none.

### The TUI: `chorus login <server-url> [--method pair|idp] [--name …]`
- By default it uses the IdP flow when the server offers one, otherwise pairing.
- It prints the code and the page, polls, and stores the key in `<config dir>/chorus/credentials.json` (Linux: `~/.config/chorus/`), keyed by server URL. The file is written mode 0600 to a temp file and renamed into place.

### Authelia client for the device grant (deploy-time snippet, not yet tested against Authelia) [G-008]
```yaml
identity_providers:
  oidc:
    clients:
      - client_id: chorus-tui
        client_name: chorus TUI
        public: true                      # no secret; Authelia requires client_secret to be empty
        token_endpoint_auth_method: none
        authorization_policy: two_factor
        grant_types: [urn:ietf:params:oauth:grant-type:device_code]
        scopes: [openid, profile, groups]
```
Check the key names against Authelia's client reference for the deployed version (≥ 4.39) before using it; the snippet is from its documentation, not from a run. Registering it on homeserver is the deploy session's job, with the owner's yes. server-config is not touched here.

### Dex (the end-to-end test's IdP)
The public client needs `redirectURIs: ['/device/callback']`, the **relative** path. Dex sends its device flow through `/auth` with that literal `redirect_uri`, and answers "Unregistered redirect_uri" otherwise (found by the test).

### Tests
- **Unit:** codes and alphabet; lenient parsing; one-shot delivery; denial; `slow_down` growth; expiry and the grace period; the flood cap; the limiters; ID-token audience, age, future `iat`, forged signature and replay (tokens minted with a test RSA key, `chorus-auth` feature `test-util`); the client poll loop (paused clock: 5 s, +5 s, the server's 30 s; deadline); credentials 0600.
- **Integration** (`crates/chorus-api/tests/pairing.rs`):
  - the happy path's key works as a bearer on `/api/me`, and a second poll gets `invalid_grant`;
  - deny; expiry; a device key, no credentials and a cross-site request can't approve;
  - `requested_from`; the wrong-code budget; `slow_down`; the start rate limit;
  - ID-token exchange: OK and linked, replay, wrong audience, 6 minutes old, not in the allowed group, not configured.
- **End to end:** `bash docs/scripts/oidc-device-e2e.sh` runs Dex v2.44 in podman with the real `chorus` binary.
  - **A:** `chorus login --method idp`, the code entered at Dex, the key works.
  - **B:** an OIDC browser session approves `chorus login --method pair`, and the key works.
  - It also checks the credentials file is 0600 and that no `chk_`/`chd_` value reached the server log.
  - **PASS** (2026-12-08). Not in `gate.sh` (it needs podman).

### Failure modes and limits
- **Behind a reverse proxy,** the TCP peer is the proxy (the owner's homeserver review S9 saw the same with Jellyfin). With `--forwarded-for-from <proxy>` the start limit and the approve page use the real client's address (§"Client address" below); without it, the start limit is one shared budget and the page shows the proxy's address.
- **The web UI isn't served by chorusd yet** (M6). Until then `/pair` needs the web build served at the same origin, or the API (`/api/auth/device/pending|approve`) can be called with a session, as the e2e test does.
- **The IdP device flow is only as strong as the IdP's own approval page.** Device-code phishing at the IdP is outside chorus's control. Authelia's `two_factor` policy and explicit consent help.
- **A restart drops pending pairings** (in memory by design). The TUI then reports `invalid_grant`, and the person starts again.

## Client address behind reverse proxies (session 004, follow-up)
- **The problem:** the pairing start limit, the address on the `/pair` approval page and the password-login limiter all keyed on the TCP peer. Behind nginx that is nginx, so everyone shared one budget, and the approval page (RFC 8628 §5.4's remote-phishing defence) showed nginx's address.
- **One extractor, `chorus_api::client_addr::ClientAddr`,** built on `Peer` (which canonicalises `::ffff:a.b.c.d`). Every "the client's address" use takes it: `device/start` (limit + `requested_from`), `/auth/login` and `/api/auth/token` (the limiter key). **Header trust (`Remote-User`) still keys on the TCP peer**: the proxy that vouches for a person is the one that connected, not an address it reports.
- **The rule:** `X-Forwarded-For` is read **only when the TCP peer is a configured forwarding proxy**; otherwise it is ignored and the peer is the client. The chain (several header lines are one list, in order) is walked **from the right**: hops that are themselves trusted proxies are skipped, and the first untrusted hop is the client. The left-most entry is whatever the client sent, so it is never taken as such. A malformed entry (not an IP, a bad port, non-text bytes) stops the walk at the last hop we trust; at most 32 hops are walked. Entries may be `1.2.3.4`, `1.2.3.4:5678`, `2001:db8::1` or `[2001:db8::1]:443`; all are canonicalised.
- **Configuration:** `chorusd serve --forwarded-for-from <ip>[,<ip>…]` (env `CHORUS_FORWARDED_FOR_FROM`), **in every mode**. `--trusted-proxy` stays `proxy-header`-only (it means "may assert `Remote-User`"); in `proxy-header` its addresses are forwarding proxies too, because a proxy trusted with identity is trusted with addresses. A separate option, rather than allowing `--trusted-proxy` in every mode, keeps the earlier rule that an option never suggests a header trust the mode doesn't have.
  - **Refused at start-up:** `0.0.0.0`/`::`, multicast and broadcast addresses in either option (a listen address or a typo, never a peer). Plain IPs only, like `--trusted-proxy` (CIDR ranges can come when a deployment needs them).
- **Prior art:** nginx `ngx_http_realip_module` (`set_real_ip_from` + `real_ip_header X-Forwarded-For` + `real_ip_recursive on` is exactly this walk); the owner's fileparty (`fp-auth/src/client_ip.rs`, AGPL-3.0-or-later, the code ported here, with its security note "the client IP cannot be chosen by the client": its upstream took the left-most entry); adam-p's "The perils of the 'real' client IP" (rightmost-trusted). The crate `axum-client-ip` (MIT, 1.3.1, checked on docs.rs) offers one fixed source per deployment (`RightmostXForwardedFor` takes the rightmost entry only) and documents neither a trusted-peer check nor a walk over several trusted hops, which are the parts that matter here; so we keep the small ported function instead of a dependency.
- **Tests:** unit (`client_addr.rs`): trusted peer + XFF, untrusted peer + forged XFF ignored, forged left entries, chains of trusted proxies and several header lines, garbage (text, empty, bad port, non-UTF-8), ports/brackets/mapped addresses, the hop limit, refused proxy addresses. Integration: `pairing.rs` (`requested_from` through a trusted proxy, forged by a direct client, garbage; the start limit is per forwarded client), `password.rs` (failures count per forwarded client).

## Return after login (session 004, follow-up)
- **The problem:** in the OIDC modes, signing in from `/pair?code=…` landed on `/`, losing the code.
- **`GET /auth/oidc/login?return_to=<path>`.** `chorus_auth::return_to::ReturnTo` can only be built by `ReturnTo::parse`, which accepts **only a same-origin relative path**: it must start with exactly one `/` (not `//`, which is another host), be printable ASCII without `\` (browsers read it as `/`; tabs and newlines are stripped by URL parsers, so `/\t/evil` would become `//evil`; raw non-ASCII can't go in a `Location` header), not be under `/auth` (no loops into the login), be at most 1,024 bytes, and, belt and braces, resolve against a dummy origin to that same origin. Anything else is ignored (logged by length, not echoed) and the login ends on `/`. That is the OWASP advice for redirects: allow-list the shape instead of deny-listing tricks.
- **Bound like the state cookie:** the `ReturnTo` is stored server-side **with the pending login**, keyed by the OIDC `state` that the `__Host-chorus_oidc` cookie must match. The callback carries no redirect target of its own, so nobody can swap it in between.
- **The web `/pair` page** (still bare HTML) now resolves the session first: signed out in an OIDC mode it goes to `/auth/oidc/login?return_to=/pair?code=…`; in `local` it shows the password form in place.
- **Tests:** unit (`return_to.rs`): kept paths; refused `//evil`, `/\evil`, `\\evil`, tab/newline/space tricks, absolute URLs, `javascript:`/`data:`, NUL, raw non-ASCII, `/auth/…`, too long. Integration (`tests/modes.rs`): a full OIDC round trip against an in-process fake IdP (its token endpoint returns an ID token minted with the test key and the login's nonce) ends on `/pair?code=…`, and on `/` for each open-redirect attempt. End to end: `oidc-e2e.sh` step 3b now logs in at Dex with `return_to=/pair?code=BCDF-GHJK` and checks the callback's `Location` (**PASS**, 2026-12-08).

## Next (rest of M1 auth)
- Short-lived access tokens + rotating refresh tokens: **dropped** (owner, session 004: device API keys for every login).
- Pairing by QR code from the phone app (the `verification_uri_complete` is already there).
- Registering chorus as a client in Authelia on homeserver: the deploy session, with your yes.
