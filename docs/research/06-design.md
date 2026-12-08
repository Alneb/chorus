# Research 06: design of music apps (2026-12-08)

_A web research pass made in session 001 for chorus's design study. **[unverified]** marks items taken from general knowledge, not from a confirmed source._

## Material 3 Expressive (M3E)
- **The research behind it** ([design.google](https://design.google/library/expressive-material-design-google-research)): 46 studies, 18k+ participants.
  - Levers: colour, shape, size, motion, containment.
  - Results: key elements found up to 4× faster; 18–24-year-olds preferred the expressive versions by up to 87 %.
- **The caveats matter more for us:**
  - a strong minority prefers calm designs;
  - unfamiliar patterns hurt both preference and usability;
  - removing text labels hurts;
  - **a playlist laid out as a loose scatter of album art failed**: "no amount of expressive design will beat basic functionality".
- **Motion:** spring tokens (spatial springs may overshoot; effects springs don't) ([Android Dev Blog](https://android-developers.googleblog.com/2025/05/androidify-building-delightful-ui-with-compose.html)).
- **Shape:** 35 shapes with morphing.
- **Type:** 15 baseline roles plus 15 emphasized ones; variable fonts (Roboto Flex, Google Sans Flex).
- **Media:** Android 16 QPR1 controls (play is a non-circle shape, pause a rounded rectangle, a squiggly seek bar) ([9to5Google](https://9to5google.com/2025/09/03/every-single-new-feature-in-android-16-qpr1-video/)); Android Auto's wavy progress bar.
- **Dynamic colour** ([material-color-utilities](https://github.com/material-foundation/material-color-utilities/)):
  1. Celebi quantiser (Wu → WSMeans);
  2. score the colours;
  3. take the seed;
  4. build tonal palettes in **HCT**.
  - Ports exist for TS, Kotlin, Rust (with `theme_from_image`) and Dart, so all chorus clients can share one algorithm.

## Apple HIG / Apple Music (iOS 26)
- **HIG, Playing audio** ([link](https://developer.apple.com/design/human-interface-guidelines/playing-audio)): a Now Playing view; custom controls only for unsupported commands; accurate metadata.
- **HIG, Materials** ([link](https://developer.apple.com/design/human-interface-guidelines/materials)): Liquid Glass belongs on controls and navigation, never on content; no glass on glass; it adapts to reduce-transparency and contrast settings.
- **Apple Music** ([9to5Mac](https://9to5mac.com/2025/06/11/apple-music-brings-your-lock-screen-to-life-with-new-ios-26-look/), [MacRumors](https://www.macrumors.com/guide/ios-26-music/)): full-screen animated art, glass controls over it, a mini player that shrinks into the tab bar.
- **Lyrics** (Sing, [TechCrunch](https://techcrunch.com/2022/12/06/apple-music-is-getting-a-new-karaoke-like-feature-apple-sing/)): syllable-level highlight, a swell on held notes, smaller background vocals, duet sides.

## What reviewers praise, and complain about
- **Plexamp UltraBlur:** a colour field per album or artist ([Plexamp v3](https://medium.com/@elanf/plexamp-v3-9af3b10063b4)).
  - Complaints: illegible text on light fields, and art blurred beyond recognition ([forum](https://forums.plex.tv/t/sometimes-the-backgrounds-color-of-the-menus-are-really-difficult-to-read/874424)).
  - Sonic analysis presented as navigation [unverified].
- **Symfonium:** everything is configurable, and v12 "Styles" bundle settings into presets ([v12](https://symfonium.app/news/version-1200)). Users want a live preview.
- **Marvis Pro:** customisable sections. **Doppler:** album-centred, with backgrounds matching each album.
- **Albums app:** a CD/LP-style tracklist with per-album themes. **Vinyls:** neglected albums "gather cobwebs".
- **Spotify, what to avoid:**
  - it hid repeat and queue in a ⋯ menu, then restored them after backlash ([PhoneArena](https://www.phonearena.com/news/spotify-repeat-button-now-playing-screen-app-update_id114354));
  - clutter; controls found only by accident;
  - the good part: resizable panes.

## Accessibility when colours come from artwork
- In HCT, a tone gap of ~40 gives 3:1, ~50 gives 4.5:1, ~70 gives 7:1 ([Material blog](https://material.io/blog/science-of-color-design)).
- This is a target, not a guarantee ([scheme_generation.md](https://chromium.googlesource.com/external/github.com/material-foundation/material-color-utilities/+/91da30d89e70c3dc9575ec71a1ebe8874d881f29/concepts/scheme_generation.md)). Use only the paired tokens.
- **chorus:** never put text on the art-derived field; fixed tones per theme; capped chroma; a runtime WCAG check with a neutral fallback.

## Type and stats
- `font-variant-numeric: tabular-nums` (Inter has it), plus `zero` for a slashed zero; Inter's variable weight for the one emphasised step.
- **Spotify Wrapped:** a custom typeface (2024); trading-card packs and a "**receipt**" explaining how the lists were computed (2026, [Fast Company](https://fastcompany.com/91650768/spotify-wrapped-2026-inside-the-design)). One physical metaphor per stat, with the method shown.

## Terminal players
- **rmpc:** ranger-style columns, image-protocol art, configurable columns, LRC lyrics, Cava ([GitHub](https://github.com/mierak/rmpc)).
- **kew:** F-key views, a cover-colour toggle (`i`) ([It's FOSS](https://itsfoss.com/kew-terminal-player/)).
- **spotify-player:** paging and popups; the visualiser hides when idle ([GitHub](https://github.com/aome510/spotify-player)).
- **ncspot:** a lean list plus a status bar.
- **The lesson:** a persistent status line, numbered views, columns, one accent colour, optional art, and panels that hide when they don't apply.

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
