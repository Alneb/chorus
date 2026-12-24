# Security policy

This page explains how to report a vulnerability in chorus, which versions receive fixes, and how chorus protects accounts,
credentials and listening histories.

## Reporting a vulnerability

Do not open a public issue. Report the problem privately through GitHub's
[security advisories](https://github.com/Alneb/chorus/security/advisories/new) for this repository, and include:

- what you found and what an attacker could do with it;
- how to reproduce it;
- the version or commit, and the deployment mode (`--auth-mode`).

You can expect an acknowledgement within a week.

## Supported versions

chorus is pre-release software. Fixes go to `main` and into the next release; older versions are not updated.

| Version | Supported |
|---|---|
| The latest release and `main` | yes |
| Earlier releases | no |

## Security model

| Part | How it is protected |
|---|---|
| Sign-in of people | One of four deployment modes: `local` (passwords), `oidc`, `oidc-gated` or `proxy-header` |
| Passwords | Stored as argon2id hashes. Ten failures for one name and address within ten minutes lock that pair until the window ends |
| Browser sessions | A host-only, `HttpOnly`, `SameSite=Lax` cookie; a session ends after 30 days without use and after 90 days in any case |
| Pages of other sites | A change asked with a session's cookie is refused unless it comes from chorus's own pages, another app on a sibling subdomain included |
| Apps and players | Each device has its own API key, which can be revoked by itself. The server stores only a hash of it |
| Older Subsonic apps | An app password derived from the server key and never stored |
| Permissions | Every API operation requires a scope; a scrobbler's key, for example, can only submit listens |
| Audio and cover addresses | Signed, limited in time, and invalid once the device is revoked |
| Accounts at other services | Encrypted in the database with the server key |
| Uploaded YouTube cookies | In a file that only chorus's own account and the stream extractor can read, not encrypted; never shown again, and used only when YouTube refuses the server |
| Reverse proxies | `Remote-User` and `X-Forwarded-For` are read only from the addresses you configure |
| Web app | Served with a strict content security policy; browsers are told to take every answer as the type it names |
| The database | A new one is readable by the account chorus runs as, and by nobody else |
| Links to Bandcamp | An artist's own domain can be anybody's, so its page is read from public addresses only and its sound only from Bandcamp's servers |
| Stream extractor | Runs as a separate process without access to the library or the database, in a sandbox where the system provides one |

What you need to take care of:

- **Use HTTPS** for any access from outside your own machine. `--insecure-cookies` is for development.
- **Protect the server key** (`server.key`, beside the database by default) and back it up with the database. Whoever has
  both can derive the app passwords and read the stored credentials.
- **Check the database's permissions** if it was made before version 0.0.18: `chmod 600 chorus.db*`, unless a backup reads
  it as another user.
- **Give accounts to people you trust with your network.** Members may name the address of their own ListenBrainz-style
  server, and chorus sends their listens there, also when it is inside your network.
- **In `proxy-header` mode**, make sure that chorus can be reached only through the proxy you trust.

The details are in [AUTH](design/AUTH.md), access for guests is in [GUESTS](design/GUESTS.md), and the set-up is in
[DEPLOY](DEPLOY.md).
