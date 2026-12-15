# chorus design direction (draft for the owner to react to)

> **Partly replaced (owner, 2026-12-12):** Material and Atlas's styles are out, and the look is being chosen on mockups. See [WEB](WEB.md). The wireframes and the list of ideas still stand.

_M0 design study. Sources:
- Atlas's `docs/guides/UI-STYLE.md` (itself distilled from the artifact-design skill, Vercel's interface guidelines, Practical Typography, and the GNOME and KDE HIGs);
- fileparty's adaptation of it (`fileparty/docs/REFACTOR-atlas-ui.md`);
- the artifact-design guide read in session c25864f3;
- [research/06-design.md](../research/06-design.md).

**Nothing here is final until the owner reacts.** The mock screens below are wireframes, not visuals._

## 1. The idea

**A record sleeve.** Your music is a shelf of objects, each with its own colour, its liner notes, its history with you.
The interface itself is a calm, quiet workspace (Atlas's discipline). The *music* brings the colour.
- Each album has a colour field, taken from its cover and stored once on the server.
- That field appears only where you are looking at that record (Now Playing, the album page).
- Everything you scan (lists, the queue, settings) stays neutral, labelled and vertical.

That is the innovation, held in check by what Google's own studies found: expressiveness helps where people *look*,
and hurts where they *scan* (a playlist drawn as a scatter of covers failed their test).

## 2. What we inherit (non-negotiable, from Atlas and fileparty)
- **Tokens only:** no literal colours in components; a new need becomes a token.
- **Themes:** light, dim and dark; high contrast; follow the system.
- **Surfaces:** fills before borders; 1 px hairlines for separators (the owner's "sharper borders like in atlas"); nested radii concentric; layered shadows only on popovers.
- **A status bar** (fileparty): now playing in miniature, sync state, offline budget, the active Connect device.
- **Keyboard:** everything works from the keyboard, and there is a command palette.
- **States and targets:** focus always visible; 24 px minimum hit targets; hover, active and focus states with *more* contrast than rest.
- **Motion:** only `opacity` and `transform`, about 120 ms, interruptible, off under reduced motion.
- **Words:** sentence case; buttons start with a verb; errors say how to fix them; empty views say what fills them.
- **Avoid:** everything centred, the same card everywhere, accent stripes, emoji markers, decorative gradients.

## 3. What chorus adds (the innovation)
1. **Colour from artwork, never under text.**
   - The server runs Material Color Utilities (quantise → score → seed) once per album and stores the seed hue (see §6).
   - Each theme places that hue at *fixed tones* with capped chroma. Contrast is checked at runtime, with a neutral fallback. This avoids Plexamp's legibility problem.
2. **An ambient field.** A soft, low-chroma field from the seed (UltraBlur's idea, without blurring the picture into mush), only behind Now Playing and album headers.
3. **The album as an object.**
   - The tracklist reads like a sleeve: sides or discs from the disc and track data, durations in tabular figures.
   - A **liner notes** pane holds credits, label, year, format, the origin of each file (its provenance and service), and *your history with this record*: first heard, plays, last played.
4. **Lyrics as typography.**
   - Time-synced, with word-by-word highlighting done by **weight** (Inter variable), not colour alone.
   - Background vocals are smaller; duets alternate sides; a held note swells slowly.
5. **Progress shows the music.** The seek bar is a hairline loudness envelope from the server's analysis, with a subtle ripple only while playing.
6. **The queue as a timeline.**
   - Past, now and next on one axis, with clock times ("ends 22:41").
   - Gapless joins and crossfades are visible.
   - Radio additions sit below a line labelled "Radio continues", each with its *why*.
7. **"Why is this here?"** Every generated item carries its `Why` (a chorus-domain type), shown as a quiet one-line note or tooltip. This is also the answer to "what does the dial do".
8. **Tiers in form, not only colour.**
   - Library: no badge, the default.
   - Trial: a dotted outline on the cover.
   - Stream: a small wave glyph.
   - Not playable: dimmed, with the reason.
   - "Like to own" is a single, obvious action.
9. **Neglect shown gently.** Albums unplayed for a long time sit at a slightly lower tone (the Vinyls "cobwebs" idea, done with tone), and a "Rediscover" shelf collects them.
10. **Transport is never hidden.** Previous, play/pause, next, shuffle, repeat and queue are always visible (Spotify's rollback is the lesson). Panes resize; they don't collapse into menus.
11. **One expressive moment per screen.** The album title, or the stat headline, takes the emphasised weight; everything else is plain Inter.
    - Play ↔ pause changes shape with a critically damped spring; under reduced motion it is a crossfade.
12. **Wrapped as a document.** 9:16 cards made of type and small multiples, plus a **receipt** that shows how each stat was computed (honest, like Spotify 2026). Exported as images, and kept out of the everyday UI.
13. **Presets with a live preview** (Symfonium's "Styles" done better): a few named layouts, previewed beside the choice.
14. **One design across four clients.**
    - The seed and tone math produces CSS variables (web/Tauri), a Compose `ColorScheme` (Android, alongside Material 3 Expressive) and ratatui RGB (TUI).
    - The TUI adds: a cover-colour toggle (kew), image-protocol art (rmpc), panels that hide when they don't apply (spotify-player), numbered views, and a persistent status line.

## 4. Type
- **Inter, variable.**
  - Body 14–15 px in lists; up to four sizes per screen.
  - Tabular figures for every time, count and track number; a slashed zero where ids appear.
- **Display moments:** Inter at its heaviest weight with tight tracking, or one display face chosen in the visual pass (candidates: Instrument Sans, Sofia Sans Condensed). This is the one place to decide with the owner.
- **Lyrics:** Inter variable, large, with weight animation for the active word.

## 5. Mock screens (wireframes to react to)

**Now Playing (desktop, 1280 px)**
```
┌ ambient field from the cover (low chroma) ─────────────────────────────────────────────┐
│  ┌───────────────┐   Archangel                                   ┌ Lyrics ───────────┐ │
│  │               │   Burial · Untrue · 2007                      │ Holdin' you…      │ │
│  │     cover     │   ▸ why: you replayed "Near Dark" 4× this week │ ▶ **tell me** I   │ │
│  │               │                                               │   can't…          │ │
│  └───────────────┘   1:42 ─╌╌╌╌∿∿∿∿╌╌╌╌╌╌╌╌─ 3:58                  └───────────────────┘ │
│        ⇄   ⏮   ⏸   ⏭   ↻   ☰ queue   ♡ like   ⌁ phone (Connect)                         │
├──────────────────────────────────────────────────────────────────────────────────────────┤
│ Up next · ends 22:41                                                                     │
│  22:30  Near Dark            Burial         3:54                                         │
│  22:34  Ghost Hardware       Burial         4:52     ─ gapless ─                         │
│  ── Radio continues (familiar ◉━━━━○ adventurous) ─────────────────────────────────────  │
│  22:39  Kiara                Bonobo        ∿ 4:30   why: sounds like Archangel           │
└──────────────────────────────────────────────────────────────────────────────────────────┘
 ▸ Archangel · Burial   1:42/3:58     ⟳ synced   ⌁ this computer   offline 12.4/20 GB
```

**Album page**
```
┌ ambient field ───────────────────────────────────────────────┐
│ [cover]  Untrue                                               │
│          Burial · 2007 · Hyperdub · FLAC + Opus               │
│          ▶ Play   ⇄ Shuffle   ♡   ⋯                           │
├───────────────────────────────┬──────────────────────────────┤
│ Side A                        │ Liner notes                   │
│  1 Untitled           0:45    │ Written & produced: Burial    │
│  2 Archangel          3:58    │ Label: Hyperdub HDBCD002      │
│  3 Near Dark          3:54    │ Your history: first heard     │
│ Side B                        │   2019-03-02 · 214 plays ·    │
│  …                            │   last week                   │
└───────────────────────────────┴──────────────────────────────┘
```

**TUI (`chorus`)**
```
 1 Library  2 Queue  3 Discover  4 Lyrics  5 Stats          ⌁ desktop  ⟳ synced
┌ Artists ───────┬ Albums ─────────────┬ Tracks ───────────────────────────────┐
│ Bonobo         │ Untrue (2007)       │  1 Untitled                    0:45   │
│▶Burial         │ Kindred EP (2012)   │ ▶2 Archangel                   3:58   │
│ Caribou        │                     │  3 Near Dark                   3:54   │
└────────────────┴─────────────────────┴───────────────────────────────────────┘
 ▶ Archangel — Burial   1:42 ━━━━━━━━━──────────── 3:58   ? help  : command
```

## 6. The owner's decisions (2026-12-08, session 001)
- **Album colour is computed on the server:** once per album with Material Color Utilities, stored, and shared by every client. Each client still checks contrast per theme.
- **Inter only:** the emphasised moment uses Inter's heaviest weight; no second display face.
- **The ambient field appears on Now Playing and album pages only.** Artist pages, lists, the queue and settings stay neutral.
- **Presets, all four, with a live preview:**
  - **Focus:** art, lyrics and transport;
  - **Library:** artists → albums → tracks columns;
  - **Compact:** one dense list and a mini player;
  - **Curator:** inbox, discovery review and requests side by side.

_Updated in session-001 — 2026-12-08._
_Updated after session-017 — 2026-12-12 (partly replaced by WEB.md)._
