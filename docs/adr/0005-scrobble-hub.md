# ADR 0005: chorus is the scrobble hub, with two levels (events and listens)

- **Status:** accepted (2026-12-08, the owner chose "hub + raw play events")
- **Decision:**
  - Every app posts to chorus: our clients send PlayEvents; others use the ListenBrainz `/1/` API, Audioscrobbler or OpenSubsonic `scrobble`.
  - chorus forwards to ListenBrainz and Last.fm through a per-sink outbox.
  - Raw `PlayEvent`s and counted `Listen`s are separate. Heard time excludes seeks and pauses, capped by wall time.
  - Listens are keyed by `MessyKey` and linked to recordings with an explained `Match`.
  - Dedup uses a ±30 s window with a surrogate id (unlike Koito's PK).
- **Rejected:** clients scrobbling to LB/Last.fm directly (double scrobbles, split history).
- **Consequences:** every scrobbling app must be repointed at chorus. Last.fm has no delete API, so edits there are local-only, and the user is told so.
