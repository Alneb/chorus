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
| Apps and players | Each device has its own API key, which can be revoked by itself. The server stores only a hash of it |
| Older Subsonic apps | An app password derived from the server key and never stored |
| Permissions | Every API operation requires a scope; a scrobbler's key, for example, can only submit listens |
| Audio and cover addresses | Signed, limited in time, and invalid once the device is revoked |
| Accounts at other services | Encrypted in the database with the server key |
| Reverse proxies | `Remote-User` and `X-Forwarded-For` are read only from the addresses you configure |
| Web app | Served with a strict content security policy |
| Stream extractor | Runs as a separate process without access to the library or the database, in a sandbox where the system provides one |

What you need to take care of:

- **Use HTTPS** for any access from outside your own machine. `--insecure-cookies` is for development.
- **Protect the server key** (`server.key`, beside the database by default) and back it up with the database. Whoever has
  both can derive the app passwords and read the stored credentials.
- **In `proxy-header` mode**, make sure that chorus can be reached only through the proxy you trust.

The details are in [AUTH](design/AUTH.md), access for guests is in [GUESTS](design/GUESTS.md), and the set-up is in
[DEPLOY](DEPLOY.md).
