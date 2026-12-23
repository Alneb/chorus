# The look of chorus

_Chosen by the owner on 2026-12-12 from clickable mockups, and again on 2026-12-22 ("I really like the new colors and the new UI you made"); the way there is in [WEB](WEB.md) §5. The values live in `web/src/styles/tokens.css`; this page says how to use them. The first mockup is `docs/design/mockups/src/room.*` (`python3 docs/design/mockups/src/build.py`)._

## 1. In short
A page on a ground. The page holds what you look at; the menu, the queue and the player lie directly on the ground around it, without boxes of their own. The covers bring the colour, the theme's ground adds one, and the interface one accent.

## 2. Rules from the owner's reactions

| Rule | Why |
|---|---|
| Solid colours: one for the ground, one for the page. No gradients or glow behind content | the glow made the player bar look sunken |
| One level: no shadows on the page, the menu or the player | "i don't like the depth of the playbar" |
| Dark is deep; in the light the ground has the theme's full colour and the page is nearly white | "too light now"; "the colors are too pastel" (2026-12-22) |
| Nothing floats: the player is part of the ground, not a pill over the page | "I dont like the way the floating things are now" (2026-12-22) |
| The current place is marked quietly, not with the accent | "The colors are too strident" (2026-12-22) |
| Soft corners, round play buttons | "why are all the mockups so square?" |
| Calm sizes: one large title per screen, the rest small | the record crate was "too big and loud" |
| Information is welcome: plays, last heard, format, the week | asked for after the crate |
| Illustration is an option, off by default; every screen is finished without it | "the drawing can be polarising" |
| No Material, none of Atlas's styles | decided before the mockups |

## 3. Themes
Thirteen, each light and dark: Lamplight (default), Ember, Cherry, Rosewood, Iris, Dusk, Harbour, Reef, Pine, Moss, Fern, Citrus and Mono. A theme sets the colours below; everything else derives from them.

| Token | Use |
|---|---|
| `--wall`, `--wall-ink`, `--wall-accent`, `--wall-on` | the ground, and the text, accent and button text on it |
| `--panel`, `--ink`, `--accent`, `--on-fill` | the page, and the same three on it |
| `--fill` | main buttons; the accent, unless a theme says otherwise (Citrus) |

An element with the class `ground` maps the wall's colours onto the page's names, so a component inside it is written once.

**The cover's colour.** The player and the top of an album take 16 % of the cover's colour over their own; the text's contrast is kept (`web/src/lib/tint.ts`). On by default, a switch in Settings.

`web/scripts/check-contrast.mjs` (in the gate) keeps text at 4.5:1 or better in every theme, on the page and on the ground. State is never shown by colour alone: shuffle and repeat also get a dot, the playing row an icon.

## 4. Type
Titles: Hanken Grotesk 800. Text: Figtree. Both are SIL OFL, and chorusd serves them itself: the pages load nothing from other servers. Times and counts use tabular figures. A book-like title face (Newsreader) was in the mockup as a switch; left out unless the owner asks for it.

## 5. Layouts (independent of the theme) [G-342]
Two styles, chosen in Settings:
- **Sheet** (default): the page is a sheet with round corners on the ground; the player has the waveform.
- **Lines:** no gaps and no round corners, thin lines between the parts; the position is a line along the player's top edge, and the player is lower.

And how the parts stand:
- **Three panes:** side bar, page, what is playing; the player below.
- **Wide:** the player on top, over the whole width; the places in one line under it; the next songs and lyrics open beside the page when asked for. No side bar.
- **Phone:** its own design, not a narrow desktop (§7).

**Side bar:** places, never screens. Home, Search, History; *Your library*: Albums, Artists, Songs, Loved songs, Genres, Composers; *Playlists*. At its foot the user's name with icons for Downloads, Tidy up, Server and Settings. An album or the playing song is reached through its cover.

**Search** also suggests: before anything is typed it shows what used to be the Discover page.

**Settings, Server and Tidy up** (owner, 2026-12-22: they "need a better design"): one frame, `ui/Sections.svelte`. The sections stand in a column on the left with an icon each, a strip that scrolls on a narrow page. Beside them one solid card (`--card`) to a subject, and in it one line to a setting: its name on the left, what it is now on the right; on or off is a switch, two or three short answers are one strip (`.segments`), a look is chosen by a small picture of it. Each scrobbling service is a card of its own that says whether it is connected. The server's facts are tiles above.

**Every song's row says where it plays from:** a disc is a file, waves are a stream (the service's name on hover and to a screen reader), a second mark, a tray with a tick, is kept on this device; the tray with an arrow is still to come or a button that brings it (the server's are the same in a circle) (`ui/Source.svelte`, the only place that draws it). What a title says of the recording ("Live", "2011 Remaster") stands after it in the softer ink (`ui/Title.svelte`).

**What was downloaded** looks like the library: songs, albums or artists, searched and sorted (`ui/Collection.svelte`), on the server and on the device.

## 6. The player bar
The bar keeps its height whatever plays. Its full view takes the whole window: the cover, its colour deep behind it (up to 50 %, the text kept readable), and the controls fade while nobody moves.

1. **The song:** cover, title, artist, format, heart.
2. **Playing:** shuffle, previous, play, next, repeat on one line; the waveform with both times on its own line below.
3. **Where and how loud:** lyrics, next songs, the playing device; volume below.

In Lines the times stand beside the controls. The waveform is the position control. It needs peaks from the server [G-344]; without them it is a plain bar.

## 7. The phone
**In the Kotlin app (2026-12-22, after "the UI is just weird and it just feels off"):** a setting is one row that says what it is now, its choices a tap away in a sheet, never all at once; lists hold things, and what makes a thing is a button over them; a filter doesn't look like a tab; without the server Home opens with what is on the phone. An album's page and the player take their colours from the cover.

**The web on a phone (2026-12-22):** four tabs: Home, Search, Library, History. The player with its progress line and the tabs are one piece of ground at the bottom. Home is titled by the day, with six covers to go back to in two columns, then the month's most played songs and the week. The player is a full screen in the cover's colour: cover, waveform, controls within the thumb's reach; lyrics and the next songs open over it. 

**The same in the Kotlin app (2026-12-22)** [G-341]: its themes are written from the web's by `docs/scripts/themes.py`; the theme, Sheet or Lines, light or dark, and the covers' colour are rows under Settings, "Look". An album's colour also lies behind the status bar while its top is in sight.

**Songs that played** (owner, 2026-12-22: "this is bad the payed before and the huge space"): the next songs have one heading, with the way to "Played before" at its end; what played takes the list's place, the last one first. In the history the song that plays now is one card, a day's name stays at the top while its songs go by, and the time stands at the end of the row.
