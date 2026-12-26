# The look of chorus

The visual rules of the web interface, which the desktop app and the phone apps share. This page is for whoever adds or
changes a screen. The values are in `web/src/styles/tokens.css`; this page says how to use them. [WEB](WEB.md) describes
how the interface is built.

## 1. In short

A page on a ground. The page holds what you look at. The menu, the queue and the player lie directly on the ground
around it, without boxes of their own. The covers bring most of the colour, the theme's ground adds one, and the
interface has one accent.

## 2. Rules

| Rule | Why |
|---|---|
| Solid colours: one for the ground, one for the page. No gradient or glow behind content | a glow makes neighbouring parts look sunken |
| One level: no shadows on the page, the menu or the player | depth draws the eye away from the content |
| Dark themes are deep. In light themes the ground has the theme's full colour and the page is nearly white | the theme stays recognisable in both modes |
| Nothing floats: the player is part of the ground | content never lies hidden under a control |
| The current place is marked quietly, without the accent | the accent is kept for what acts |
| Soft corners, round play buttons | one shape language for every control |
| One large title per screen, everything else small | the hierarchy is clear at a glance |
| Show useful facts: plays, last heard, format | the interface is for people who know their library |

State is never shown by colour alone: shuffle and repeat also get a dot, the playing row an icon.

## 3. Themes

There are thirteen, each light and dark: Lamplight (default), Ember, Cherry, Rosewood, Iris, Dusk, Harbour, Reef, Pine,
Moss, Fern, Citrus and Mono. A theme sets the colours below; everything else derives from them.

| Token | Use |
|---|---|
| `--wall`, `--wall-ink`, `--wall-accent`, `--wall-on` | the ground, and the text, accent and button text on it |
| `--panel`, `--ink`, `--accent`, `--on-fill` | the page, and the same three on it |
| `--fill` | main buttons; the accent, unless a theme says otherwise (Citrus) |

An element with the class `ground` maps the ground's colours onto the page's names. A component inside it is therefore
written once.

`<html>` carries the choice: `data-theme-name` for the theme, and `data-theme` (`light` or `dark`) where the user
overrides the system's mode.

**The cover's colour.** The player and the top of an album take 16 % of the cover's colour over their own, and the
text's contrast is kept (`web/src/lib/tint.ts`). It is on by default and has a switch in Settings.

**Contrast.** `web/scripts/check-contrast.mjs` checks that text stays at 4.5:1 or better in every theme, light and
dark, on the page and on the ground.

**The Kotlin app** has the same themes. `docs/scripts/themes.py` writes them from `tokens.css`; run it after changing a
theme.

## 4. Type

| Use | Font |
|---|---|
| Titles | Hanken Grotesk, weight 800 |
| Text | Figtree |

Both are under the SIL Open Font License. `chorusd` serves them itself, so the pages load nothing from other servers.
Times and counts use tabular figures.

| Token | Size |
|---|---|
| `--size-small` | 13 px |
| `--size-text` | 15 px |
| `--size-heading` | 18 px |
| `--size-title` | 34 to 44 px, with the window's width |

## 5. Layouts

The layout doesn't depend on the theme. You choose two things in Settings.

| Frame | Look |
|---|---|
| Sheet (default) | the page is a sheet with round corners on the ground; the player shows the waveform |
| Lines | no gaps and no round corners, thin lines between the parts; the position is a line along the player's top edge |

| Layout | Parts |
|---|---|
| Three panes (default) | side bar, page and what is playing side by side; the player below |
| Player on top | the player over the whole width, the places in one line under it; the next songs and lyrics open beside the page. No side bar |

A narrow window has a design of its own ([§7](#7-the-phone)).

**Side bar.** It lists places, never screens: Home, Search and History, then the library (Albums, Artists, Songs, Loved
songs, Genres, Composers) and the playlists. At its foot are your name and the ways to Downloads, Tidy up, Server and
Settings. You reach an album or the playing song through its cover.

**Settings, Server and Tidy up** share one frame (`ui/Sections.svelte`). The sections stand in a column on the left, or
in a strip that scrolls on a narrow page. Beside them is one card to a subject and one line to a setting, with its name
on the left and its value on the right. An on/off setting is a switch; two or three short answers are one strip.

**Song rows** say where a song plays from. `ui/Source.svelte` is the only place that draws this.

| Mark | Meaning |
|---|---|
| Disc | a file in the library |
| Waves | a stream; the service's name is shown on hover and read to a screen reader |
| Tray with a tick | kept on this device |
| Tray with an arrow | still to be downloaded, or a button that does so |
| The same trays in a circle | the same, on the server |

What a title says of the recording ("Live", "2011 Remaster") follows it in a softer ink (`ui/Title.svelte`).

**Downloads** look like the library: songs, albums or artists that can be searched and sorted
(`ui/Collection.svelte`).

## 6. The player bar

The bar keeps its height whatever plays. It has three groups:

1. **The song:** cover, title, artist, format and heart.
2. **Playing:** shuffle, previous, play, next and repeat; below them the waveform with both times.
3. **Where and how loud:** lyrics, next songs, the playing device and the volume.

The waveform is the position control. A song without one has a plain bar. In Lines the times stand beside the controls.

The full view takes the whole window: the cover, with its colour behind it, and controls that fade while nobody moves.

## 7. The phone

A narrow window is not a small desktop:

- Four tabs at the bottom: Home, Search, Library and History. The small player with its progress line and the tabs are
  one piece of ground.
- The player is a full screen in the cover's colour, with the controls within the thumb's reach. Lyrics and the next
  songs open over it.
- Menus are sheets that open from the bottom, with the name of what they are about.
- Touch targets are at least 44 px high.

The Kotlin app follows the same rules, and these:

- A setting is one row that says what it is now. Its choices open in a sheet.
- A list holds things. What creates a thing is a button above the list.
- A filter doesn't look like a tab.
- Without the server, Home opens with what is on the phone.

In both, the queue shows what plays and what comes. What came before in it lies above, hidden until its button is pressed
(owner, 2026-12-26); earlier queues are in its menu. What played is in the history, where a day's name stays at the top
while its songs scroll past.
