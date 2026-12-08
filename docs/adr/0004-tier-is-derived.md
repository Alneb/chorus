# ADR 0004: separate recordings from assets; the tier is derived

- **Status:** accepted (2026-12-08)
- **Context:** library files, discovery trial files, streams, captures and CDs looked like separate
  features. They are one question: where can this recording be played from?
- **Decision:** `Recording` (identity) is separate from `Asset` (`LocalFile | Remote | CdTrack`).
  `Tier` is computed by `tier_of(&[Asset])` and never stored. Promoting a track means acquiring a better asset.
- **Consequences:** discovery, radio, the stream tier and CDs share one model and one UI badge. The store
  keeps an `asset` table, and a cached tier column is allowed only as an index that the change log invalidates.
