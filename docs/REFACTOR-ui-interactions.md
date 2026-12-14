# Interactions in the web UI: audit, prior art, the action model

The owner (2026-12-14): "many parts of the UI are incomplete, such as the … in songs or albums, and need more
interactions"; they want "the full Spotify experience". One catalogue (owner, 2026-12-14, binding): an owned and
a streamed song, album or artist behave the same; an action that can't apply to one of them (e.g. a file's
folder for a stream) is hidden, never replaced by a different kind of row.

This page is the audit of what was missing (§1), what other players do and what we take (§2), the one action
model every menu, gesture and key goes through (§3), and what was built (§4) and what remains (§5).
The look stays as chosen ([STYLE](design/STYLE.md)): menus are the one Bits UI menu (`MenuHost.svelte`), notices
the one bar at the bottom.

## 1. Audit (2026-12-14, before this work)

How each place behaved, from reading every page and component in `web/src` and clicking through them.
"Menu" means the "…" button; "right click" the context menu.

### 1.1 Everywhere
| What | State before |
|---|---|
| One source of actions | partly: `lib/ui/actions.ts` had `songMenu` (songs) and `markItems` (love/rate/hide); the album, artist, playlist, listen and queue menus were each written in their page, so they had drifted (an album card's right click gave a *song* menu of all its songs with no "Go to artist"; the album page's "…" gave another list; the side bar's playlists had no menu at all) |
| Right click = "…" | only on song rows (`SongTable`, `StreamRow`) and album cards (right click only, no "…"). Nothing on artist cards, playlists, listens, the player bar's song, the queue's rows (only "…") |
| Long press (phone, Android app) | not handled; Chromium fires `contextmenu` on a long press, so it worked by accident where `oncontextmenu` was set, and nowhere else |
| Keyboard menu key / Shift+F10 | opened the menu at the window's corner (the event's 0,0) |
| Multi-select | none anywhere: no shift/ctrl click, no select all, no bulk actions |
| Drag and drop | reorder in a playlist's own order and in the user's queue; no drag of songs to a playlist in the side bar, nor to the queue |
| Double click / Enter | double click played in `SongTable`; Enter only worked on the focused play button; no arrow keys between rows |
| Keyboard shortcuts | Space, `n`, `p`, `/`, Ctrl+K (palette). No seek, volume, love, repeat/shuffle keys; no `?` help listing them |
| Feedback | one notice with an optional "Undo" (`notices.svelte.ts`); used for playlist add/remove. Queue removal, "hate", "keep out of shuffle" gave no notice and no undo |
| Copy a link / share | missing everywhere |
| Loading/empty/error | `Load.svelte` gives every page a loading line and an error with "Try again"; most lists have an empty text. Fine, kept |

### 1.2 Per place
| Place | Missing or dead |
|---|---|
| Song rows (`SongTable`) | menu had Play next, Add to queue, Add to a playlist (picker with "New playlist…"), Download, Rate, Hate, Keep out of shuffle, Correct it, About this song, Go to album, Go to artist. Missing: **Play** (from the menu), **Love/Unlove**, **Copy link**, **Start a mix from this song**, a divider structure; selection; Enter/arrows |
| Song rows not placed yet (`StreamRow`, the best-guess rows) | menu only after the song was fetched (fine: it is looked up then shown); no right click on touch beyond the accident above |
| Album cards (`AlbumCard`, every shelf and grid) | no "…"; right click gave a song menu of all its songs: no album marks (love, rate, hide), no Go to artist, no Copy link, no Play/Shuffle |
| Album page | "…" = the song menu of all songs + album marks; no Shuffle-next, Go to artist, Copy link; selection of songs |
| Artist cards (`Grid` artists, search) | no menu, no right click, no play |
| Artist page | "…" = only marks (rate, hide, which files, correct). Missing: Play next, Add to queue, Add to playlist, Copy link |
| Playlists in the side bar | no menu, no right click, no drop target |
| Playlist page | "…" had Rename, Share, Folder, Save a copy, Like every song, Undo a change, Delete; missing Play next, Add to queue, Copy link. Song rows: Remove, Move up/down. No multi-select remove |
| Playlists page (grid) | folder menus only; the playlists themselves have no menu |
| Queue (`UpNext`) | "…" = song menu + Move up/down/remove; no right click; no undo after removing; no drop of songs from a list; no "Play now" |
| Player bar / now playing | the song: no menu, no right click (Spotify's most-used one: go to album/artist, add to playlist) |
| History | a listen's menu was its own list (Play, About this song, Delete); missing Play next, Add to queue, Add to playlist, Go to album/artist, Love |
| Home, Discover, Search, Genres, Stats | made of the rows and cards above, so they inherit them; Stats' rows are plain links (kept: a statistic is a link to the thing) |
| Lyrics, Settings, Tidy up, Server | no item actions needed beyond what they have (forms with their own buttons); not in scope here |

## 2. Prior art (what exists, what we take, what we avoid)

| Project | Licence | What we take | What we avoid |
|---|---|---|---|
| Spotify (desktop/web) | proprietary: behaviour only | the song menu's order (queue actions first, then playlist/like, then go-to, then share); right click = "…"; Ctrl/Shift click selection with the same menu for many; drag songs onto a playlist in the side bar; `?`-style shortcut sheet (Ctrl+/); Space, Ctrl+←/→, Shift+←/→ seek | its nested "Share" submenu (one "Copy link" is enough); its many Electron-only shortcuts |
| Feishin (Navidrome/Jellyfin client) | GPL-3.0 | a context menu defined once as a list of action ids per item kind and filtered by what applies (the idea behind §3); "Play now / Play next / Add to queue" on albums and artists, not only songs | its very long menus |
| Supersonic (Subsonic desktop) | GPL-3.0 | the same menu for a selection of many songs; "Play next" on albums | — |
| Navidrome's web UI | GPL-3.0 | bulk select with a toolbar; "Add to playlist" picker with "New playlist" first | Material look (STYLE: no Material) |
| Jellyfin web | GPL-2.0-only: **inspiration only** | nothing copied; confirms "Instant mix" as a song/album/artist action | — |
| Tauon | GPL-3.0 | keyboard-first lists (arrows move, Enter plays) | its custom drawing |
| foobar2000 | proprietary: behaviour only | selection semantics (click, Ctrl toggle, Shift range from the anchor, Ctrl+A) | — |

Libraries (Svelte 5):
| Library | Licence | Decision |
|---|---|---|
| [Bits UI](https://bits-ui.com) `DropdownMenu` (already used) | MIT | **kept** for every menu, also the right click and long press (one host, one look); its `ContextMenu` part would make a second host with its own trigger per row, which is what drifted before |
| [svelte-dnd-action](https://github.com/isaacHagoel/svelte-dnd-action) | MIT | **not taken**: it owns the list's DOM order and animates items, which fights `SongTable`'s virtual rows (only rows in sight exist, placed absolutely); HTML5 drag events behind our own small adapter (`lib/ui/drag.svelte.ts`) are enough for "these songs, dropped here" |
| [@tanstack/svelte-virtual](https://tanstack.com/virtual) | MIT | not needed now: `SongTable` already draws only the rows in sight; revisit if a second virtual list is needed |
| [svelte-gestures](https://github.com/Rezi/svelte-gestures) | MIT | not taken: Chromium and the Android WebView (the phone app) already fire `contextmenu` on a long press, so every `oncontextmenu` is also the long press; only WebKit (iOS, not a target) lacks it |

## 3. The action model (`web/src/lib/actions/`)

One place says, for each kind of thing, which actions exist and when they apply; every way in (the "…" button,
right click, long press, the menu key, a selection of many, keyboard shortcuts on a focused row) asks it.

- **Subjects** are a discriminated union (`Subject` in `model.ts`): `songs` (one or many tracks, with the place
  they sit in: a list, an album, a playlist entry, the queue, a listen), `album`, `artist`, `playlist`.
- **Actions** are a union of string literals (`Action`), each with its label, icon and section in one table
  (`ACTIONS`); the menu is built from `actionsFor(subject, can)` in a fixed order with dividers between sections.
  A missing label or a typo in an action's name is a compile error.
- **When** an action applies is a pure function of the subject and the user's capabilities (`Can`: may correct,
  can download, playlist editable, place in the queue…), so it is unit-tested with `node --test` without a page.
- **Doing** it is `run(action, subject, …)` in `lib/ui/actions.ts`, the only place that touches the player, the
  server and the router for menu actions; destructive ones say what happened with "Undo".
- **One catalogue:** the subject never says "owned" or "streamed"; an action that needs a file (Download into the
  library, Which files play) is offered only when the thing has what it needs, decided from the data
  (`downloads.ts` `ownable`), not from a kind of row.

## 4. Built

### 4.1 The model and the song, album, artist, playlist and queue menus
- `lib/actions/model.ts`: `Subject`, `Place`, `Action`, `ACTIONS` (label, icon, section), `actionsFor`,
  `startsSection`, `keyAction`; `model.test.ts` (12 tests). `lib/actions/selection.ts`: click / Ctrl / Shift /
  select all / "the menu acts on the selection when the row is in it"; `selection.test.ts` (8 tests).
- `lib/ui/actions.ts` is now the runner: `openMenu(e, subject)`, `menuAt(place, subject)` (for menus opened after
  an `await`: the event's element is gone by then, which is why an album card's right click used to open at the
  last menu's place), `run`, `runKey`. The old `songMenu`, `markItems` and `queueItems` are gone; the playlist
  page's own menu moved to `lib/ui/playlistActs.ts`, so the side bar gives the same one.
- Menus have groups with a line between them (`Item.split`, Bits UI `DropdownMenu.Separator`).
- The menu key and Shift+F10 open the menu at the focused row instead of the window's corner (`menu.place`).
- **Every song row** (`SongTable`): the full menu (Play, Play next, Add to queue | Add to a playlist…, Love,
  Hate, Rate…, Keep out of shuffle, Download | About this song, Go to album, Go to artist | Copy link |
  Correct it…). Click picks a row, Ctrl/⌘ click adds one, Shift click a range, Ctrl+A all, Escape none; the
  arrows (Page Up/Down, Home, End) move between rows, Shift+arrows pick, Enter plays, Delete takes the picked
  rows out of a playlist; right click on a picked row acts on all picked rows ("Play 12 songs", "Love 12
  songs" with Undo, add them to a playlist, remove them from it). A click on the title, cover or number still
  plays (the phone's tap), unless Ctrl or Shift is held.
- **Drag and drop** (`lib/ui/drag.svelte.ts`, one adapter over HTML5 drag events): songs (the picked ones
  together, "12 songs" under the pointer) onto a playlist in the side bar, onto a playlist's page, or onto the
  queue. Reordering in a playlist's own order and in the queue stays as it was.
- **Album cards** everywhere: a "…" (on hover; touch screens long-press), and the right click gives the album's
  menu (Play, Shuffle, Play next, Add to queue | Add to a playlist…, Love, Rate…, Keep out of shuffle | Go to
  artist | Copy link | Which files play…, Correct it…) instead of a song menu of all its songs.
- **Album and artist pages**: the "…" is the same album and artist menu.
- **Artist cards** (Artists): right click gives the artist's menu.
- **Playlists in the side bar**: right click gives the playlist's menu (the page's: Play, Shuffle, Play next,
  Add to queue | Rename…, Share…, Put in a folder…, Save a copy…, Like every song…, Undo a change… | Delete…);
  songs dropped on one of one's own join it.
- **The queue**: the right click is the "…"; "Remove from the queue" has Undo (it comes back as the next song).
- **The player bar**: a right click on the playing song gives its menu.

### 4.2 History
- A listen's "…" and its right click are the same menu: a linked listen gets its song's full menu plus
  "Delete this listen…"; a listen known by its words only is its own subject (`kind: "listen"`: Play, which
  looks it up and plays the best guess with "It's right"; Say which song it is…; Delete this listen…).

### 4.3 Checked in a real browser
Headless Chromium (playwright-core with the system browser) against a local chorusd on a scratch database of
the real library (read-only, `--read-only-library`): the album card's right click and its "…" give the same
12-item album menu (Play, Shuffle, Play next, Add to queue | Add to a playlist…, Love, Rate…, Keep out of
shuffle | Go to artist | Copy link | Which files play…, Correct it…). The selection, keys and drag were checked
by the unit tests only: the release chorusd at hand was older than the web's API (its `/api/library/tracks`
answered 400), and a fresh build waited behind the other agents' builds; **check them by hand next**.

## 5. What remains, ranked

The owner's order (2026-12-14): **starting music** and **everywhere** first, then owning it, then finding things.

**Starting music** (one tap to something good)
1. **Radio / mix from a song, album or artist** ("Start a mix"): needs a server endpoint (seed → songs: same
   artist, related artists, similar by listens). Nothing exists yet (`/api/discover/artists/{id}/related` gives
   artists only); the action belongs in the model's `play` section once it does.
2. Play/shuffle on every card without opening it: album cards have Play on hover and in the menu; on touch
   only the long press reaches it (the round Play is hidden without hover). Decide: a small always-visible play
   on phone cards, or tap = open as now (Spotify's way).
3. Home and Discover rows: "Play all" on each shelf (Most played has it; Newly added, Picked at random,
   Albums you don't have do not); StreamRow (songs not placed yet) still has no selection or keys.
4. Queue: "Play now" for a queued entry is a click, but no Enter/arrows; Undo of a removal puts the song next,
   not back in its exact place (needs a queue "insert before" op on both players).

**Everywhere** (the same UI in the desktop and Android apps)
5. Verify long press in the Android WebView on a device (Chromium fires `contextmenu`; `user-select: none` is on
   the shell); add `-webkit-touch-callout: none` if a link preview appears instead.
6. Hover-only actions to remove: AlbumCard's Play and "…" are hidden on touch (the long press is the way);
   SongTable's "…" is always visible (good). Touch targets: row "…" is 40 px, card "…" 28 px (desktop only).
7. Drag and drop does not work by touch (HTML5 drag needs a mouse); on the phone the menus' "Add to a
   playlist…"/"Add to queue" are the way. Reordering by touch needs a handle and pointer events.
8. Copy link is hidden in the apps (their pages have no web address): needs the server's public URL from the core.

**Owning it**
9. Multi-select download ("Download into the library" works for many already) and multi-select on album and
   artist grids (select albums, add all to a playlist).
10. Undo for "Hate" and "Keep out of shuffle" (they act at once, a second click undoes; no notice yet).

**Finding things**
11. Keyboard shortcut sheet (`?`) and the missing shortcuts (seek, volume, love the playing song, repeat,
    shuffle); listed in one table the palette also reads.
12. History: covers, album and artist links on each row (needs the listen's track in `ListenDto`, see below),
    a filter box, the playing-now row with the player's controls; "Play from here" (this and the later listens).
    The owner asked for this (2026-12-14: "improve the history to be more interactive, and show more info
    and regarding the playing now"); only the shared menu is done.

**Needs from the one-catalogue data model** (the other agent): `ListenDto` with its song as a `TrackDto`
(cover, album and artist ids) when linked; `PlayingNow` with the same; one row kind for "not placed yet" songs
so `StreamRow` can become a `SongTable` row (then selection, keys and drag work there too); `AlbumCardDto`
with a release id so found albums get the same album menu.

_Updated in session-023 — 2026-12-14 (new: audit, prior art, the action model, what was built, what remains)._
