//! chorus-auth: identity and tokens.
//!
//! Generic OIDC (Authelia first; linked by `(iss, sub)`), local argon2id accounts as fallback,
//! chorus-issued tokens (BFF session cookie, per-device rotating refresh token + short JWT,
//! per-device scoped OpenSubsonic apiKey and ListenBrainz tokens), HMAC-signed expiring stream
//! URLs, and the gate modes `none | authelia | authelia-strict`. See docs/research/05. M1.
