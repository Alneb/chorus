# ADR 0006: OIDC with chorus-issued tokens; Authelia gate modes

- **Status:** accepted (2026-12-08)
- **Decision:**
  - Identity comes from generic OIDC (Authelia first), linked by `(iss, sub)`, with local accounts as fallback.
  - IdP tokens are used only at login. chorus then issues its own: a BFF session cookie (web), per-device rotating refresh token + 15-minute JWT (apps), and scoped OpenSubsonic apiKeys and LB tokens (third-party).
  - Stream URLs are HMAC-signed and expire.
  - Gate modes: `none | authelia | authelia-strict`. The app paths bypass the gate but always require chorus tokens.
- **Amended (session 004, the owner):**
  - The gate modes are replaced by four **deployment modes**, `--auth-mode local | oidc | oidc-gated | proxy-header` (design/AUTH.md §Deployment modes).
  - With a gate, **every** path is behind it (no app bypass locations); third-party apps come in over WireGuard or homeserver's `apiBypass`.
  - `Remote-User` is read only in `proxy-header`.
  - Local accounts are a full mode (`local`, argon2id passwords), not just a fallback.
  - Apps keep long-lived, revocable device API keys; there are no access/refresh tokens.
- **Why:** third-party Subsonic apps, Chromecast and Android Auto cannot carry gate credentials (research/05).

_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (deployment modes)._
