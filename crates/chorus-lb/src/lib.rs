//! chorus-lb: the scrobble hub ingress.
//!
//! ListenBrainz `/1/submit-listens` (single, playing_now, import), `/1/validate-token`, and the
//! Audioscrobbler 2.0 / 1.2 paths, so Pano Scrobbler, Web Scrobbler and friends post to chorus,
//! which then forwards to ListenBrainz and Last.fm through the outbox. Built in milestone M2.
