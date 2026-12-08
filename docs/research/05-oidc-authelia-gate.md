# Research 05: OIDC, Authelia, and native clients behind a gate (2026-12-08)

_A web research pass made in session 001. Authelia details come from its docs and source at specific versions._

## 1. Authelia as the OpenID Provider
- **Version:** latest is **v4.39.28** (2026-09-17). The OIDC provider is OpenID Certified, though still called "open beta" ([intro](https://authelia.com/integration/openid-connect/introduction/)).
- **Grants:**
  - authorization code with **PKCE** (`require_pkce`, S256);
  - `refresh_token` (needs the `offline_access` scope);
  - `client_credentials`;
  - the **device code grant, RFC 8628** (since 4.39, at `/api/oidc/device-authorization`; [4.39 notes](https://www.authelia.com/blog/4.39-release-notes/)).
- **Supported RFCs:** introspection (RFC 7662/9701), revocation (7009), PAR (9126), resource indicators (8707), native apps (8252).
- **Tokens and claims:**
  - JWT access tokens (RFC 9068) via `access_token_signed_response_alg`; opaque tokens by default;
  - `claims_policies` for custom claims; `groups` is a standard scope;
  - per-client `authorization_policy`, `consent_mode` and `audience`.
- **Not supported:** DPoP, mTLS-bound tokens, token exchange, dynamic client registration, logout channels.
- **Native redirect URIs:**
  - 4.39 docs say http/https only, but Authelia's own [Immich guide](https://www.authelia.com/integration/openid-connect/clients/immich/) registers `app.immich:///oauth-callback`;
  - there is **no variable loopback port in 4.39**, so register an exact port;
  - Authelia's master branch adds `application_type: native`: any loopback port, private-use schemes, PKCE required, and a warning for schemes that aren't reverse-domain.
  - So use `ovh.homeserver.chorus:/oauth`, not `chorus://`.

**Minimal public client config:**
```yaml
- client_id: chorus-android
  public: true
  token_endpoint_auth_method: none
  redirect_uris: ['ovh.homeserver.chorus:/oauth']
  grant_types: [authorization_code, refresh_token]
  scopes: [openid, profile, email, groups, offline_access]
  require_pkce: true
  pkce_challenge_method: S256
  audience: ['https://music.example']
  consent_mode: pre-configured
```

## 2. Getting native apps through a forward-auth gate
| Option | Authelia | Notes |
|---|---|---|
| Bypass `/api`, `/rest`, stream paths; the app does its own auth | yes (`policy: bypass`) | What everyone does (Jellyfin, [Home Assistant](https://community.home-assistant.io/t/authelia-2fa-with-android-companion-app/326746)). |
| Bearer token on forward-auth | **yes, since 4.38** ([guide](https://authelia.com/integration/openid-connect/oauth-2.0-bearer-token-usage)) | Needs `HeaderAuthorization` in the authz strategies. The client is limited to the `authelia.bearer.authz` scope and must use PAR + PKCE, explicit consent and `form_post`. Third-party Subsonic apps can't do it. |
| mTLS at the proxy | in nginx/Caddy, not Authelia | **Symfonium doesn't support client certificates** ([thread](https://support.symfonium.app/t/mtls-connectivity-for-music-providers/8144)). |
| Custom header secret | proxy map | Symfonium leaves custom headers off cover/transcode/cast requests. |
| Service tokens | `client_credentials` | Not usable by third-party apps. |

**Media players:** Chromecast, Android Auto and `<audio>` can't send headers, so stream URLs must either bypass the gate or carry a signed token.

## 3. OIDC per client type
- **Web:** a **BFF** that runs the confidential code+PKCE flow on the server and gives the browser an httpOnly SameSite=Lax cookie.
  Crates: `openidconnect` and `oauth2` (ramosbugs), `axum-oidc`. Note that axum-oidc-layer has audience checks off by default.
- **Tauri:** system browser + loopback + PKCE (`tauri-plugin-oauth` only runs the listener; `tauri-plugin-auth-session` is a deep-link alternative). Store tokens in the keychain with the `keyring` crate.
- **TUI:** **device code flow**, with loopback as fallback (the `loopauth` crate).
- **Android:** [AppAuth-Android](https://openid.github.io/AppAuth-Android/) + Custom Tabs/Auth Tab (Chrome 132+), PKCE, a private-use scheme or App Link.
- **Server validation:** JWKS cache; check `iss`, `aud`, `exp`, `typ=at+jwt`; fall back to introspection for opaque tokens (Authelia's default).

## 4. What other servers do
- **Navidrome:** no native OIDC. It uses `ReverseProxyUserHeader`; v0.65 ignores that header on cross-site requests and JSONP, and adds revocable per-player API keys.
- **Jellyfin:** the SSO plugin is web-only (archived); apps use Quick Connect. Copied stream URLs leak the full token.
- **Immich:** `app.immich:///oauth-callback`, plus `/api/oauth/mobile-redirect`, an HTTPS relay for IdPs that reject custom schemes.
- **Audiobookshelf:** an allowed-mobile-redirect list and a relay. It shipped CVE-2025-57800 (tokens in URLs, callback not validated).
- **Lessons:**
  - issue our own tokens after OIDC;
  - keep a strictly allow-listed HTTPS relay;
  - keep tokens out of URLs, except tightly scoped stream URLs;
  - third-party Subsonic apps will always need a bypass plus API keys.

## 5. Tokens in stream URLs
- **OpenSubsonic [`apiKeyAuthentication`](https://opensubsonic.netlify.app/docs/extensions/apikeyauth):** `?apiKey=` with no `u`; mixing it with other credentials is error 43; keys must be listable and revocable.
- **First-party apps:** **HMAC-signed, expiring stream URLs** (`exp`, device, scope). Verification is stateless; revoke by rotating the device salt; strip query strings from logs.

## Recommendation (adopted in PLAN §6)
- Generic OIDC: Authelia first, users linked by `(iss, sub)`, `groups` → roles, local argon2id accounts as fallback.
- chorus's own tokens: BFF cookie for the web; per-device rotating refresh token + 15-minute JWT for apps; per-device scoped apiKey and LB tokens for third-party apps.
- Flows: BFF / loopback / device code / AppAuth, plus device pairing by QR.
- Gate modes: `none`, `authelia`, `authelia-strict`.
- Signed stream URLs.

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
