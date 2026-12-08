# ADR 0006: OIDC with chorus-issued tokens; Authelia gate modes

- **Status:** accepted (2026-12-08)
- **Decision:**
  - Identity comes from generic OIDC (Authelia first), linked by `(iss, sub)`, with local accounts as fallback.
  - IdP tokens are used only at login. chorus then issues its own: a BFF session cookie (web), per-device rotating refresh token + 15-minute JWT (apps), and scoped OpenSubsonic apiKeys and LB tokens (third-party).
  - Stream URLs are HMAC-signed and expire.
  - Gate modes: `none | authelia | authelia-strict`. The app paths bypass the gate but always require chorus tokens.
- **Why:** third-party Subsonic apps, Chromecast and Android Auto cannot carry gate credentials (research/05).
