# The look of chorus

_Chosen by the owner on 2026-12-12 from clickable mockups ("okay, we can work with this"); the way there is in [WEB](WEB.md) §5. The values live in `web/src/styles/tokens.css`; this page says how to use them. The mockup is `docs/design/mockups/src/room.*` (`python3 docs/design/mockups/src/build.py`)._

## 1. In short
A dark, warm room with solid colours. The covers bring the colour; the interface adds one accent. Panels all lie on one level.

## 2. Rules from the owner's reactions

| Rule | Why |
|---|---|
| Solid grounds: one wall colour, one panel colour. No gradients or glow behind content | the glow made the player bar look sunken |
| One level: panels and the bar share ground, edge and corners; no shadows on them | "i don't like the depth of the playbar" |
| Dark is deep, light has real colour | "too light now" |
| Soft corners, round play buttons | "why are all the mockups so square?" |
| Calm sizes: one large title per screen, the rest small | the record crate was "too big and loud" |
| Information is welcome: plays, last heard, format, the week | asked for after the crate |
| Illustration is an option, off by default; every screen is finished without it | "the drawing can be polarising" |
| No Material, none of Atlas's styles | decided before the mockups |

## 3. Themes
Lamplight (default), Rosewood, Moss, Citrus and Ink, each light and dark. A theme sets six colours; everything else derives from them, so a new theme is six pairs.

| Token | Use |
|---|---|
| `--wall` | behind and between the panels |
| `--panel` | panels and the player bar |
| `--ink`, `--ink-soft` | text; secondary text |
| `--accent` | active icons, the playing song, the played part of the waveform |
| `--fill`, `--on-fill` | main buttons and the current place in the side bar |

`web/scripts/check-contrast.mjs` (in the gate) keeps text at 4.5:1 or better in every theme. State is never shown by colour alone: shuffle and repeat also get a dot, the playing row an icon.

## 4. Type
Titles: Hanken Grotesk 800. Text: Figtree. Both are SIL OFL, and chorusd serves them itself: the pages load nothing from other servers. Times and counts use tabular figures. A book-like title face (Newsreader) was in the mockup as a switch; left out unless the owner asks for it.

## 5. Layouts (independent of the theme) [G-342]
- **Three panes:** side bar, page, what is playing; the player bar below.
- **Wide:** no right pane, the player bar on top.
- **Phone:** its own design, not a narrow desktop (§7).

**Side bar:** places, never screens. Home, Search, Discover; *Your library*: Albums, Artists, Songs, History; *Playlists*: each with its covers. An album or the playing song is reached through its cover.

## 6. The player bar
1. **The song:** cover, title, artist, format, heart.
2. **Playing:** shuffle, previous, play, next, repeat on one line; the waveform with both times on its own line below.
3. **Where and how loud:** lyrics, next songs, the playing device; volume below.

The waveform is the position control. It needs peaks from the server [G-344]; without them it is a plain bar.

## 7. The phone
**In the Kotlin app (2026-12-22, after "the UI is just weird and it just feels off"):** a setting is one row that says what it is now, its choices a tap away in a sheet, never all at once; lists hold things, and what makes a thing is a button over them; a filter doesn't look like a tab; without the server Home opens with what is on the phone. An album's page and the player take their colours from the cover.

Three tabs: Home, Search, Library. Home opens with one large "carry on" button and four tiles. The player is a full screen: cover, waveform, controls within the thumb's reach, then lyrics and the next songs by scrolling. Elsewhere a small bar with play and next. The owner hasn't commented on it; it is settled with the phone app [G-341].
