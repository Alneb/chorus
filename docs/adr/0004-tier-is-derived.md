# ADR 0004: separate recordings from assets; the tier is derived

- **Status:** accepted (2026-12-08)
- **Context:** library files, discovery trial files, streams, captures and CDs looked like separate
  features. They are one question: where can this recording be played from?
- **Decision:** `Recording` (identity) is separate from `Asset` (`LocalFile | Remote | CdTrack`).
  `Tier` is computed by `tier_of(&[Asset])` and never stored. Promoting a track means acquiring a better asset.
- **Consequences:** discovery, radio, the stream tier and CDs share one model and one UI badge. The store
  keeps an `asset` table, and a cached tier column is allowed only as an index that the change log invalidates.
- **Update (2026-12-14):** the `copy` table became the asset model (`kind` local, cached, remote or cd), and the
  `Asset`, `Tier` and `tier_of` types, which nothing outside their own test used (docs/UNUSED.md), were removed
  with `PlayableRef` and `DiscId`. The decision stands: no tier is stored; when a screen needs one it is derived
  from the copies (`copy.kind`, `copy.status`, the library tree being gone since the owner's reorganisation).

_Updated in [session-020](../memory/sessions/session-020-2026-12-14.md) — 2026-12-14 (Asset, Tier and tier_of removed as dead code)._
