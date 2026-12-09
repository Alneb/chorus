# The chorus TUI (`chorus`): screens, keys and how it's built

_M3, session 004 (night of 2026-12-09). Crate: `crates/chorus-tui` (binary `chorus`). All logic is in client-core ([CLIENT-CORE.md](CLIENT-CORE.md)); this crate draws and maps keys. Prior art: [research/07](../research/07-m3-clients.md) (tuna's UX table, ncspot, rmpc, spotify-player, jellyfin-tui)._

**Status:** designed; every open question answered (2026-12-09). Only `chorus login` exists; the screens are next.

## Goals
1. **tuna's look and muscle memory** (PLAN §7.2): numbered views, the same keys, art, the visualiser, synced lyrics.
2. **None of tuna's playback oddities:** the TUI never owns a queue; it renders the player actor's snapshot and sends commands.
3. **Discoverable:** key hints in the status line, a `?` overlay, a command palette (`:`), and rebindable keys, all generated from one table of actions.
4. **Never freezes:** the event loop never waits on the network or the disk (tuna lesson 4).

## Screens

| Key | Screen | Content | Source |
|---|---|---|---|
| `1` | **Now playing** (home; `Esc` returns here) | cover art (ratatui-image: Kitty/Sixel/iTerm2/half-blocks), title/credit/album/year, progress, codec + bitrate, visualiser, synced lyrics (scrub, select, copy), the queue's next 3 | player snapshot, mirror, cover via signed URL, lyrics from the server (M4) |
| `2` | **Queue** | the one queue, current entry marked, repeat state, "Playing on <device>" when another device is the player | player snapshot (+ Connect) |
| `3` | **Library** | artist → album → track tree, albums newest first, `J`/`K` jump artist, hearts on liked tracks | mirror |
| `4` | **Playlists** | user playlists (once the server has them), then the generated ones (E3, M8) | mirror |
| `5` | **Discover** | placeholder until M8 (stream-tier mixes, LB "created for you"); replaces tuna's YT Explorer | server |
| `/` | **Search** | the server's ranked search (SEARCH.md) as an artist → album → track tree; the mirror's plain match when offline | API, mirror |
| `d` | **Devices** (Connect picker) | every announced device; `Enter` transfers playback there | Connect |
| `?` | **Help** overlay | every action, its keys and description, searchable | the action table |
| `:` | **Palette** | fuzzy-run any action by name | the action table |
| `F7` | **Settings** | local preferences (theme, art protocol, visualiser, keymap path) and the logged-in server/device | config file |

**Layout:** a one-line tab bar (`1 Now · 2 Queue · 3 Library · 4 Playlists · 5 Discover`, clickable), the screen, and a two-line footer: now playing + progress + volume + device on top, context key hints below (tuna's footer + ncspot's status line, research/06 "terminal players": a persistent status line, numbered views, one accent colour, optional art).

**Colour:** one accent from the playing album's colour, computed on the server (DESIGN-UI §6), with a contrast floor against the terminal background; tuna computed it locally from the cover.

## Keys (defaults = tuna's, research/07 §1)

| Keys | Action | Notes |
|---|---|---|
| `1`–`5`, `Tab`/`Shift+Tab`, `Esc` | switch view / home | |
| `j k ↑ ↓`, `gg G`, `J K` | move, top/bottom, previous/next artist | |
| `Shift+↑↓` | extend selection | |
| `Enter` | play; on a collapsed album/artist expand, `Enter` again plays all (replaces the queue) | `QueueOp::Replace` |
| `e` / `a` (`A`) | enqueue / play next | `Append` / `PlayNext` |
| `i` | enqueue mode (Enter enqueues instead of replacing) | |
| `Space`, `p` | play/pause | |
| `← → h l` | seek −/+5 s | |
| `n .` / `N ,` | next / previous | |
| `+ =` / `-` | volume | |
| Queue: `Shift+J/K`, `x`/`Del`, `Shift+Del`, `r` | reorder, remove, clear, shuffle | `Move`, `Remove`, `Clear`; shuffle waits for the server's model (CONNECT.md gap) |
| Now playing: `↑↓` + `Enter`, `v`, `y` | scrub lyrics + jump, select, copy | |
| `f` / `F` | **new:** love / hate the playing (or selected) track | open question 2 |
| `d` | **new:** devices (Connect picker) | tuna's `d` was "download"; open question 2 |
| `/`, `?`, `:`, `F7`, `F9`, `q` | search, help, palette, settings, mouse capture toggle, quit | |

**Dropped with tuna's acquisition features:** `u` (paste a URL), `d`/`D` (download), `Shift+Y` (copy YouTube URL), `F8` (LB playlist sync), `5` YT Explorer. Open question 3.

**Rebinding** (spotify-player's command table + jellyfin-tui's keymap semantics): every action is a variant of one `Action` enum with a name, a description and default keys. `~/.config/chorus/keys.toml` maps `"ctrl-s" = "shuffle"` (adds), rebinding an existing key replaces it, `= "none"` unbinds, and actions with arguments use `"seek(-10)"`. The help page, the palette and the footer hints are all rendered from the same table, so they can't disagree with the real bindings. An exhaustive `match` on `Action` dispatches, so an action without a handler doesn't compile.

## How it runs
- **One loop, three inputs:** crossterm's `EventStream` (keys, mouse, resize), the player's `watch` snapshot, and a 30–60 fps tick only while the visualiser is visible (tuna redrew at up to 60 fps). Each iteration draws once from state already in memory.
- **No network in the loop:** browsing reads the mirror (SQLite, sub-millisecond); search calls the API in a task and shows a spinner (tuna's `busy_label`); covers load in a task and are cached by album.
- **MPRIS / media keys:** souvlaki; publish the position only on a ≥ 1 s jump or a pause flip (tuna lesson 3). Media-key events become ordinary player commands.
- **Visualiser:** an FFT (rustfft, as tuna) over the samples the cpal backend already produced, through a lock-free tap; no PipeWire capture (tuna lesson 5).
- **Terminal hygiene:** restore the terminal on panic and on `SIGTERM`; keyboard enhancement flags when the terminal supports them (tuna used them for `Shift+Enter`).
- **Logging:** to `~/.local/state/chorus/tui.log`, never to the screen.

## Open questions for the owner
1. ~~**Day one.**~~ **Answered (2026-12-09): all four before switching:** library + queue + transport + MPRIS, cover art + accent, synced lyrics (pulls M4 lyrics forward), visualiser. Was: Which tuna features must the first usable chorus TUI have before you switch? Recommended order: (1) library + queue + transport + MPRIS, (2) cover art + accent, (3) synced lyrics (needs the server's lyrics, M4), (4) visualiser. Is anything else a blocker (mouse, multi-select, enqueue mode)?
2. ~~**Keys.**~~ **Answered: tuna's keys as defaults, plus `f`/`F` love/hate and `d` devices.** Was: Keep tuna's bindings exactly as defaults (recommended: your muscle memory), with the new ones `f`/`F` love/hate and `d` devices, or switch to an ncspot/rmpc-style vim scheme? And is `d` for devices fine now that download moved to the server?
3. ~~**tuna's acquisition features**~~ **Answered: (a) move to the server (M5/M7/M8); keep tuna installed for downloading until then.** Was: (YT Music explorer, download, paste a URL, LB "created for you" playlists). (a) Retire them with tuna and get them back as server features (M5 acquire, M7 capture, M8 discovery) (recommended: one implementation for every client); (b) keep tuna installed alongside until M5/M8 ship (no work, two apps for a while); (c) port them into the chorus TUI temporarily (duplicates work that M5 redoes).
4. ~~**Where does playback happen by default?**~~ **Answered: load the queue paused at the saved position.** Was: The TUI announces itself as a Connect player. When you open it while the phone is playing, it shows "Playing on phone" with remote controls (decided, CONNECT.md). When nothing plays anywhere: load the queue paused at the saved position (recommended) or start empty?
5. ~~**Config format.**~~ **Answered: TOML in `~/.config/chorus/` (`tui.toml`, `keys.toml`).** Was: TOML in `~/.config/chorus/` (`tui.toml`, `keys.toml`; recommended, like jellyfin-tui/rmpc use their own formats) — any preference?

## Next (after the answers)
1. The skeleton app: tabs, footer, Now playing + Queue + Library over the mirror and the player (FakeBackend/Silent until the cpal backend lands).
2. MPRIS (souvlaki), search, the Devices picker.
3. Art, lyrics, visualiser; keymap file, help, palette.

_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (M3 design)._
_Updated in [session-005](../memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (owner answered the M3 open questions)._
