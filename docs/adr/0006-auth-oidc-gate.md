# ADR 0006: OpenID Connect for people, chorus's own credentials for devices

- **Status:** accepted
- **Context:** many home servers already have an identity provider or a login gate in front of their services. Subsonic
  players, Chromecast and Android Auto cannot sign in at such a gate.
- **Decision:**
  - People sign in according to one of four deployment modes, `--auth-mode local | oidc | oidc-gated | proxy-header`.
    `local`, with passwords in chorus, is a full mode and the default.
  - An identity from OpenID Connect is linked by issuer and subject. E-mail addresses are never used to match accounts.
  - Tokens of the identity provider are used only to sign in. Browsers then have a session cookie, and every app or device
    has its own API key, which lasts until it is revoked.
  - Stream and cover addresses are signed and expire.
  - `Remote-User` is read only in `proxy-header` mode, and only from the configured proxy.
- **Alternatives:** short-lived access tokens with refresh tokens for apps; rejected because a revocable key per device is
  simpler and works in every player.
- **Consequences:** behind a gate, every path of chorus is protected, so players that cannot pass it need a trusted network or
  an exception in the proxy. chorus still requires their own credentials. See [AUTH](../design/AUTH.md).
