# Authentication

How people and apps sign in to chorus, what each credential may do, and how access ends. The first part is for
administrators who choose a sign-in mode; the rest is for developers. Installation is in [Deployment](../DEPLOY.md), the
threat model in [Security](../SECURITY.md), and the reasons for the design in
[ADR 0006](../adr/0006-auth-oidc-gate.md).

## Deployment modes

`--auth-mode` (`CHORUS_AUTH_MODE`) decides how people sign in:

| Mode | How people sign in | In front of chorus |
|---|---|---|
| `local` (default) | Name and password, kept by chorus | Nothing needed |
| `oidc` | An OpenID Connect provider | Nothing needed |
| `oidc-gated` | An OpenID Connect provider | A login gate on every path |
| `proxy-header` | The proxy says who it is, in `Remote-User` | A login gate that sets the header |

Apps use device keys, app passwords and signed URLs in every mode. Behind a gate, apps that cannot pass its login page
need a way through it; chorus still asks them for their own credential.

- The server refuses to start when a mode lacks an option it needs, and also when an option is given that the mode would
  ignore. Nobody then relies on a protection that is not there.
- `GET /api/auth/methods` tells a client which ways the server offers. A route that a mode does not offer answers `404`
  and names the mode.

### Options

| Option | Default | Meaning |
|---|---|---|
| `--public-url` | `http://127.0.0.1:4533` | The address people use: the callback is `<url>/auth/oidc/callback`, and only its origin may open the event socket with a cookie |
| `--oidc-issuer` | | The provider. Needed in both OIDC modes |
| `--oidc-client-id`, `--oidc-client-secret-file` | `chorus` | chorus's client at the provider |
| `--oidc-device-client-id` | `chorus-tui` | The public client for the device flow |
| `--oidc-allowed-group` | | Only members may sign in |
| `--oidc-admin-group`, `--oidc-guest-group`, `--oidc-member-group` | | See [Groups](#groups) |
| `--oidc-sign-in-again-days` | `7` | See [Groups](#groups) |
| `--oidc-link-existing` | off | A first login may take over an existing account of the same name |
| `--trusted-proxy` | | The proxy's addresses. Needed in `proxy-header` |
| `--proxy-admin-group`, `--proxy-guest-group`, `--proxy-member-group` | | The same groups, read from `Remote-Groups` |
| `--forwarded-for-from` | | See [Client address](#client-address) |
| `--insecure-cookies` | off | Cookies without `Secure`, for development. Refused unless the server listens on loopback only |

Each except `--insecure-cookies` has an environment variable of the same words, such as `CHORUS_OIDC_ISSUER`. Only that of
`--trusted-proxy` differs: `CHORUS_TRUSTED_PROXIES`.

## Credentials

Every app is a **device** of a person, with a kind, a set of scopes and credentials of its own.

| Credential | Kept as | Used by |
|---|---|---|
| Session cookie | A hash | Browsers |
| API key, `chk_` and 64 hex digits | A hash; shown once | chorus's apps, OpenSubsonic `apiKey`, Jellyfin apps, scrobblers |
| App password, 32 hex digits | Not kept: derived from the server key, the device and its generation | Subsonic apps that sign in with a name and password |
| Signed URL | Not kept: signed with the server key | Players and cast receivers ([API](API.md#signed-urls)) |

**Why the app password is derived:** Subsonic apps send `md5(password + salt)`, which can only be checked by someone who
can produce the password. A stored hash cannot do that. A derived password works, and the database alone reveals nothing.

**The server key** is 32 random bytes in `server.key` next to the database (`--server-key`), made at the first start and
readable only by the server's user. Back it up together with the database. If it is lost, app passwords and signed URLs
change and the credentials of scrobble accounts must be entered again; API keys keep working.

**Revoking a device** raises its generation and deletes its key hashes. Its key, its app password and every URL signed for
it stop working at once.

### Scopes

| Kind of device | Scopes |
|---|---|
| `chorus_app` | `library`, `stream`, `playlists`, `scrobble`, `capture`, `curate` |
| `subsonic_app`, `jellyfin_app` | `library`, `stream`, `playlists`, `scrobble` |
| `scrobbler` | `scrobble` |
| `capture` | `capture` |

A scope is only half of a right; the person must hold the other half:

- `curate` works only while the person is a curator or an administrator.
- `admin` is in no kind's scopes. A device gets it only when an administrator asks for it at sign-in, or turns it on for
  their own device in a browser. No device key can give it to itself or to another.
- A guest is refused every operation that is not explicitly open to guests ([Guests](GUESTS.md)).

Rights are read with every request, so a change counts at once in every session and app.

## Password login

In `local` mode, `POST /auth/login` takes `{"username", "password"}` and sets the session cookie. `POST /api/auth/token`
takes the same with `device_name` and `kind`, and answers a new device with its API key. Both accept JSON only, so a form
on another site cannot use them.

| Rule | Value |
|---|---|
| Length | 8 characters to 1,024 bytes |
| Storage | argon2id |
| Failed attempts | 10 in 10 minutes per name and client address, then `429` with `Retry-After`, also for the right password |

A wrong password and an unknown name get the same answer and take the same time. The counters are in memory, so a restart
clears them.

## Sessions

A browser session is a random cookie, `__Host-chorus_session`, of which only the hash is stored.

- It ends after 30 days without use, and after 90 days in any case.
- `POST /auth/logout` ends one session. "Log out everywhere" (`POST /api/me/logout`, `chorusd user logout <name>`) ends all
  of a person's sessions and the URLs signed for them, but no device.
- An open event socket is checked again at once after a logout in the server, and within 60 seconds after one from the
  command line.
- Where a session can make or change credentials, a request that a browser marks as coming from another site is refused.

## OpenID Connect

chorus uses the authorisation code flow with PKCE, state and nonce, and asks for `openid profile groups`. The login is
bound to the browser that began it, by a cookie that lives 10 minutes.

`GET /auth/oidc/login?return_to=<path>` begins it. `return_to` must be a path on the same server; anything else leads to
the start page.

**Which account a login becomes:**

1. the account linked to this identity (issuer and subject);
2. if the person is not in the allowed group, none: the login is refused;
3. with `--oidc-link-existing`, an account that has the `preferred_username` as its name and no identity from this issuer;
4. otherwise a new account named `preferred_username`, or `name` where the provider sends no username. If that name is
   taken, the login is refused and the log says why.

E-mail addresses are never used. The allowed group is checked at every login.

### When the provider is away

The server starts and runs without its provider. It looks for it in the background, first after 5 seconds and then at
growing intervals of up to 5 minutes.

- Everyone who is signed in stays signed in: sessions, device keys, app passwords and signed URLs do not ask the provider.
- A new login answers `503`: the sign-in service cannot be reached right now.
- Nobody is asked to sign in again during the outage, also when their days have passed ([Groups](#groups)).

## Groups

Groups at the sign-in service, or in `Remote-Groups`, can decide who is an administrator, a guest or a member.

| Groups configured | Effect at each login that names groups |
|---|---|
| Admin group | Members of it are administrators, everyone else is not |
| Guest group | Members of it are [guests](GUESTS.md) |
| Member group, only beside a guest group | Members of it are ordinary members |

- Administrator wins over guest, and guest over member. A guest cannot be a curator.
- A person in none of them keeps what they are. If a guest group is set, a new person in none of them starts as a guest.
- A role an administrator sets by hand lasts until the person's next login, when their groups decide it.
- When the groups are not named, because the provider did not send them, nothing changes. If the ID token leaves them
  out, chorus asks the provider's userinfo endpoint.

**Signing in again.** chorus learns of a change only at a login. With a guest group set, everyone who signs in at the
provider therefore does so again every `--oidc-sign-in-again-days` days (`0` for never). Until they do, their sessions,
keys, app passwords and signed URLs are refused; nothing is revoked or deleted, and the next login makes everything work
again. Before it asks anyone, the server checks that the provider answers. While it does not, nobody has to sign in.

## Proxy header

In `proxy-header` mode, `Remote-User` is believed only when:

- the connection comes from an address in `--trusted-proxy`;
- the browser does not mark the request as coming from another site;
- the account exists. The proxy cannot create one: use `chorusd user add` first.

A device key or a session cookie in the request goes before the header. The proxy must remove `Remote-*` headers that a
client sends.

## Device pairing

Pairing signs in an app without typing a password into it, in every mode. It follows RFC 8628.

1. The app calls `POST /api/auth/device/start` and shows an 8-letter code and the address `<public-url>/pair`. The web app opens
   the same page from Settings → Apps & passwords.
2. A signed-in person opens the page, enters the code and sees the app's name, kind, address and age.
3. They approve or refuse. Approving is always a deliberate action in a browser, never a link or a device key.
4. The app, which polls `POST /api/auth/device/token`, receives its API key once.

| Limit | Value |
|---|---|
| A code is valid for | 10 minutes |
| Polling | every 5 s. A faster client is told to `slow_down`, by 5 s more each time |
| Codes begun | 10 a minute per address, 1,000 open in all |
| Wrong codes entered | 10 in 10 minutes per person, then `429` |

The page shows where a request comes from because a stranger could send you their own code to approve. Requests are kept in
memory; after a restart, the app begins again. If a device of the same name exists, the new one gets a number.

An app that asks to manage the server says so on the page, and gets the right only if the person is an administrator.

## IdP device flow

In the OIDC modes, an app can also use the provider's own device flow. It signs in at the provider as the public client
`--oidc-device-client-id`, then trades the ID token at `POST /api/auth/oidc/device-exchange` for an API key.

- The token must be signed by the issuer, name that client as audience, and be at most 5 minutes old. Each works once.
- The account is found by the same rules as in a browser.
- `device_login.idp_device` in `GET /api/auth/methods` says whether the server offers this, and with which client.

`chorus login <server-url>` in the [terminal app](TUI.md) uses this flow when it is offered, and pairing otherwise.

## Disabling and deleting an account

| | Disable | Delete |
|---|---|---|
| Signing in, sessions, devices, scrobbling | Off at once | Off at once |
| The person's data | Kept | Erased after 30 days |
| Back again | `chorusd user enable` | `chorusd user restore`, within the 30 days |

Administrators can do both on the Server page or [over the API](API-ADMIN.md#users). The last enabled administrator can be
neither disabled nor deleted.

**What a restore brings back:** the account as it was, with all its data and the deliveries that waited. One that was
disabled before it was deleted stays disabled. Devices were revoked, so apps have to be paired again.

**What is erased after 30 days:** playlists, listens, likes and other marks, settings, the queue, devices and scrobble
accounts with their keys. A daily job does it.

- A shared playlist goes to the member who joined it first, editors before viewers. It never goes to a guest or to a
  disabled account.
- Changes the person made to the library stay in its history, without a name.
- Nothing is deleted at ListenBrainz or Last.fm.

## Client address

The limits on logins and pairing, and the pairing page, need the address of the client and not of the proxy.

`X-Forwarded-For` is read only when the connection comes from an address in `--forwarded-for-from`, or from the
`--trusted-proxy` in `proxy-header` mode. The list is read from the right, trusted proxies are skipped, and the first other
address is the client. **Why from the right:** the left end is whatever the client sent.

Without the option behind a proxy, everyone shares the proxy's address and its limits.

## Command line

```sh
chorusd user add alice --admin
chorusd user passwd alice                                  # local mode; or --password-stdin
chorusd device add --user alice --name "Phone"             # prints the API key once, and the app password
chorusd device add --user alice --name "Scrobbler" --kind scrobbler
chorusd device list
chorusd device revoke 0190c1d2                             # an id, or the start of one
chorusd user logout alice
```

## Troubleshooting

| Problem | Cause and remedy |
|---|---|
| `403` after the provider's page, and "an account named … already exists" in the log | The name is taken. If it is the same person, start once with `--oidc-link-existing`; otherwise rename one of the two |
| `429` when signing in | Too many failures. Wait for `Retry-After` |
| The web app gets no live updates; the socket answers `403` | The page is not at `--public-url`. Set it to the address in the browser |
| Someone left the allowed group but is still signed in | Their session goes on until it ends. Log them out, or disable the account |

## Rules for contributors

- Every handler takes `Authed<Scope>`, `Open<Scope>` (also for guests) or `Person` (a browser session only). There is no
  handler without a decision.
- Each OpenSubsonic method states its access in an exhaustive `match`.
- Secrets are wrapped in `Secret<T>`, which cannot be printed. Request logs hold the path without the query string,
  because Subsonic apps put credentials there.
- After a change to the OIDC code, run `docs/scripts/oidc-e2e.sh` and `docs/scripts/oidc-device-e2e.sh`. They need podman
  and are not part of the gate.

## Limitations

- The device flow of Authelia has not been tested [G-008]. Pairing works with every provider.
