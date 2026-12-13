# The chorus TUI (`chorus`): screens, keys and how it's built

_M3, session 004 (night of 2026-12-09). Crate: `crates/chorus-tui` (binary `chorus`). All logic is in client-core ([CLIENT-CORE.md](CLIENT-CORE.md)); this crate draws and maps keys. Prior art: [research/07](../research/07-m3-clients.md) (tuna's UX table, ncspot, rmpc, spotify-player, jellyfin-tui)._

**Status:** first usable slice built (session 010, 2026-12-10): the frame, Library / Queue / Now playing / Search / Playlists / Settings, help and device overlays, transport through the player actor, offline browsing from the mirror. Placeholders that say "later": Discover, synced lyrics, cover art, visualiser, palette. Try it: `bash docs/scripts/tui-demo.sh` (§As built). Not yet: MPRIS, `keys.toml`, mouse, the accent from the server. [G-064]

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
| `5` | **Discover** | searches the stream providers; its songs play, queue and are loved like any (session 017); before a search it shows the server's shelves with why (2026-12-13); replaces tuna's YT Explorer | server |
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
| `Shift+↑↓` | mark rows (§Marked rows) | |
| `Enter` | play; on a collapsed album/artist expand, `Enter` again plays all (replaces the queue) | `QueueOp::Replace` |
| `e` / `a` (`A`) | enqueue / play next | `Append` / `PlayNext` |
| `i` | enqueue mode (Enter enqueues instead of replacing) | |
| `Space`, `p` | play/pause | |
| `← → h l` | seek −/+5 s | |
| `n .` / `N ,` | next / previous | |
| `+ =` / `-` | volume | |
| Queue: `Shift+J/K`, `x`/`Del`, `Shift+Del`, `r` | reorder, remove, clear, shuffle | `Move`, `Remove`, `Clear`; shuffle waits for the server's model (CONNECT.md gap) [G-015] |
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

## As built (session 010): the first usable slice

**Try it.** `bash docs/scripts/tui-demo.sh` builds `chorusd` and `chorus` (through `capped.sh` when present), generates 24 tagged Opus tone tracks (three artists, two albums each, accented names so search folding shows), starts a throwaway `chorusd serve --scan` on `127.0.0.1:4599`, registers a `chorus_app` device, writes its key where `chorus login` would, and opens the TUI. Everything lives in one temp dir: the script sets `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_STATE_HOME`, so the real `~/.config/chorus` is never read or written. `q` quits and the server stops with it. Options: `--audio silent|none` (no sound card / no decoding), `--keep` (keep the temp dir: library, server log, mirror, TUI log), `--smoke` (headless: runs the TUI in a pseudo-terminal, presses `3 j Enter q`, and passes only if the screen showed the library, the mirror holds the 6 albums, and `q` quit).

**For real:** `chorus login https://music.example.org` once, then `chorus` (`--server` when several logins are stored; `--audio device|silent|none`; `--no-connect`). With `--server` naming a server without a stored login, `chorus` pairs first. Logs go to `~/.local/state/chorus/tui.log` (`CHORUS_LOG=debug` for more).

**Layout as built.** As designed above: tab bar on top; the screen; a two-line footer (what plays, tuna's `━━◉┈┈` progress bar, volume, "playing on <device>"; then the view's key hints, replaced for 5 s by a notice). tuna's persistent art panel became the left 38 % of **Now playing** only: with art still a placeholder, a panel on every screen would be an empty box everywhere, and the footer already says what plays (open question 6). **Superseded in session 012** (§Redesign): the owner chose a cover column in every view.

**The split (owner's rule, session 010): the TUI crate holds only UI** (rendering, keys, view state, calls into client-core). Everything a web or desktop client would also need lives in client-core, with its tests there (CLIENT-CORE.md §Session, library, playing):

| client-core module | Does |
|---|---|
| `session` | wires one login: `Mirror` + `Client`, the play-event `Outbox` flusher, the player actor (`ServerSource`, queue edits sent to the server), the audio output (`Audio`), Connect, the **sync loop** (`SyncView { status, generation }`) and the **restore**; `Session::player` is an ordered command port, refusals arrive on `Streams::problems`; `mirror_path` |
| `library` | the mirror as a browsable library in memory (artists → albums → tracks, likes, playlists), `search` (mirror FTS → grouped `Hit`s), `album_from`, `hit_tracks`, `toggle_feeling` |
| `playing` | what a UI reads off a `Snapshot`: `position_now`, `current_index`, `up_next`; `move_one` (the queue edit for `J`/`K`) |
| `format` | `credit`, `clock`, `sort_key` |
| `credentials::choose`, `login::log_in` | which stored login to open; the whole device login (method choice, code prompt, wait, store) behind a `show(&Prompt)` callback |

| TUI module (`crates/chorus-tui/src`) | Does |
|---|---|
| `main.rs` | the CLI (`chorus`, `chorus login`), the runtime, logging |
| `login.rs` | prints client-core's login prompt on the terminal |
| `services.rs` | the async glue: each client-core call (library load, search, a like, a transfer) runs in a task and answers with an `Event` |
| `run.rs` | the event loop: one `tokio::select!` over crossterm's `EventStream`, the tasks' `Event`s, client-core's streams (snapshots, Connect, sync, problems), a 4 Hz redraw tick only while something moves (progress, spinner, notice), SIGTERM/SIGHUP |
| `app.rs` | view state, and what actions and events do; one exhaustive `match` on `Action` |
| `action.rs` | the action table: each action's name, description and default keys by scope (Global, List, Library, Queue); a key-sequence matcher (`gg`). Help and footer hints render from it |
| `tree.rs` | the Library screen's open/closed nodes and selection |
| `ui/` | the frame, the screens, the overlays |

**How the rules are kept.**
- *The loop never waits.* Player commands go into client-core's ordered command port (an unbounded channel drained by one task; the loop never awaits the actor). Mirror reads (library, search), likes and Connect transfers run in tasks and come back as `Event`s. The loop only applies one input to memory and draws.
- *The TUI owns no queue.* The Queue screen, the footer and Now playing render the actor's `Snapshot`; even the volume shown is the snapshot's (a pressed-but-unconfirmed value is held only so `+ + +` adds up).
- *Offline browsing.* The catalogue is read from the mirror at start (before any network) and again after a sync pass that changed something: every album (`group` documents), every edition (so a queue entry from any edition, or from another device, has a title), every artist profile, likes and playlists. Artist → albums newest first → the default edition's tracks. Albums whose artists have no mirrored profile go under their first credited name, so nothing mirrored is unreachable.
- *Search* is the mirror's FTS (`Mirror::search`: accents folded, word prefixes), offline-capable; one task per keystroke, tagged with a sequence number so a late answer never replaces a newer one. Hits are grouped artists, albums, songs (tuna's order); Enter on an artist opens it in the Library. The server's ranked search (typo tolerance) is the online upgrade, not wired yet. [G-090]
- *Sync.* `Client::sync` (flush the safe-write outbox, then pull) at start, when Connect says something changed, and every 5 minutes. Connect's `wake_sync` points at this loop instead of client-core's `follow_sync`, because the screens must know when to reload. A pass that refetched the queue hands it to the player (`Adopt`). The tab bar shows `first sync…`, `syncing…`, `synced`, `N to send`, `offline`, or `log in again`.
- *Restart* (owner's answer to question 4): the mirrored queue is adopted at once and, only while nothing plays here, its current entry is loaded **paused** at the saved position (`StartAt { play: false }`, which sends no play event).
- *Audio.* `--audio device` (default) opens the cpal device and falls back to the silent engine, said in Settings and the log, when there is none; `silent` decodes in real time without sound; `none` is client-core's `FakeBackend` (no decoding: tests, a remote-only TUI).
- *Terminal hygiene.* `ratatui::init()` enters raw mode and the alternate screen and installs a panic hook that restores the terminal before the panic message; SIGTERM and SIGHUP quit cleanly; quitting ends the current play ("stopped"), bounded to 2 s.

**Keys built** (tuna's defaults, research/07 §1): `1`–`5`, `Tab`/`Shift+Tab`, `Esc` (close, else home), `j k ↑ ↓`, `gg`/`Home`, `G`/`End`, `PgUp`/`PgDn`, `J`/`K` (artists in the Library, reorder in the Queue), `Enter` (open a closed node; on an open node or a track, replace the queue and play; a track starts its album there; in enqueue mode it appends), `e` enqueue, `a`/`A` play next, `i` enqueue mode, `Space`/`p`, `← → h l` seek ±5 s, `n .`/`N ,`, `+ =`/`-`, Queue `x`/`Del` and `Shift+Del`, `f`/`F` love/hate (again: clear), `s1`–`s5` rate the track (`s0` clears; 5★ also loves, 1★ hates, 2–4★ clear love/hate on the server), `S` star/unstar the track's album, `H` hide/show the track in shuffle and radio (session 013; G-157, G-210, G-211), `d` devices (Enter transfers), `/` search, `?`/`F6` help, `F7` settings, `q`. New: `⌫` closes a Library node. **Stubs that say so:** `:` palette. *(Session 013: `r` toggles shuffle with the Settings shuffler, `g r` shuffles the library, `6` opens Settings.)* **Not yet:** `Shift+↑↓` multi-select, `F9` mouse, the lyrics keys. [G-091] (Session 012: `F9` mouse, `o` page and the explore pages are built, §Redesign.)

**Tests.** The moved logic is tested in client-core (`tests/session.rs`: a whole session against a real chorusd, sync generation, library, search, album_from, like toggle, the command port; unit tests for `playing`, `format`, `credentials::choose`, `login::choose_method`/`canonical`, `mirror_path`). `cargo test -p chorus-tui`: unit tests (the keymap's scopes and `gg`, no key sequence bound twice in a scope) and `tests/render.rs`, which starts a real chorusd in process (the real router over a real store; two artists, two albums), syncs a fresh mirror through `session::start`, drives the `App` with key events (open an artist and an album, play a track, pause, volume down), waits on the actor's snapshots, and renders every screen and overlay on ratatui's `TestBackend` with assertions on the text (`-- --nocapture` prints them).

### Prior art: what we took
| From | Taken | Not taken |
|---|---|---|
| **tuna** (the owner's player) | numbered views and their keys; the Library tree with `J`/`K` artist jumps and "Enter opens, Enter again plays all"; `i` enqueue mode; `— Title —` headings, the filled accent selection bar, the `━━◉┈┈` progress bar, the status block under the cover, its default accent colour; spinners while work runs (`busy_label`); the two-column help page | its own queue next to mpv's playlist (the two-queue bug): the actor owns the queue; network and disk on the UI thread; YouTube and download features (moved to the server, answer 3) |
| **spotify-player** (MIT; design) | one command table behind keys, help and hints, with names ready for a keymap file | its Spotify-specific views |
| **jellyfin-tui** (GPL-3.0; design only) | keymap semantics planned for `keys.toml` (add, replace, `none` unbinds); screens over an offline mirror | — |
| **ncspot** (BSD-2-Clause), **rmpc** (BSD-3-Clause) (design) | a persistent status line with context hints; vim list keys; `gg` as a sequence | rmpc's MPD model (the queue in a daemon) |
| **ratatui** 0.30 (MIT, dependency) | `ratatui::init`/`restore` and their panic hook (no hand-written terminal guard); `List`/`ListState` scrolling; `TestBackend` for render tests | — |
| **crossterm** 0.29 (MIT, dependency) | `EventStream` (`event-stream` feature): keys are one more `select!` branch | a dedicated input thread |
| **ferrowarden** (the owner's) | ratatui 0.30 rather than 0.29 (two RUSTSEC advisories gone) | — |

Considered, not used yet: **tui-input** (MIT, research/07 §6) for the search box, which needs only append and backspace today; it comes with the palette (cursor movement, history). **ratatui-image** waits for cover art, **souvlaki** for MPRIS. No code was copied from any of these.

### Gaps still open in client-core
1. ~~Mirror location helper~~, ~~a sync loop that tells the UI when the mirror changed~~: built (`session::mirror_path`, `SyncView::generation`). ~~`connect::follow_sync` unused~~: removed in session 017, the session's loop does its work [G-065].
2. ~~`Mirror::list` takes the kind as a string~~: `mirror::DocKind` since session 017. [G-066]
3. No lookup from a track id to its document: `Library::load` reads every edition to title queue entries. Fine today; at the 100k-track perf target an index (track uid → edition) would be cheaper than holding every edition. [G-067]
4. The in-process test server (`tests/support`) can't be shared across crates, so the TUI's `tests/render.rs` builds its own; a small `chorus-testkit` dev crate would remove the copy. [G-068]

## Redesign (session 012): covers, one player bar, touch

The owner tried the session-010 slice on the real library and found it not slick enough. This pass is UI only (the owner's rule: the TUI holds rendering, keys, view state and calls into client-core); everything a web or desktop client would also need went into client-core first, with its tests (commit "feat(client-core): covers …"): `cover`, `accent`, `search`, `explore`, `account_settings`, `prefs`, `media_keys`.

### Layout
```
  1 Now   2 Queue   3 Library   4 Playlists   5 Discover   Rounds              synced
                                      Rounds
                                      Four Tet · 2007
                                      Tracks
   ╭──────────────╮                        1  Hands   3:20
   │ cover column │                        2  She Moves She   3:20
   ╰──────────────╯
  Rounds
  Four Tet · 2007                     copies: OPUS 160 kbps (plays)
  ⏸ Near Dark          2:31 ━━━━━━━━━━━━◉┈┈┈┈┈┈ 3:20                        vol 100%
    Burial · Untrue                 ⏮     ▶     ⏭                  −  +    repeat all
  Enter play from here   e enqueue   a play next   Esc back   ? keys
```
(The box marks where the image goes; nothing draws a border there.) Top to bottom: the tab bar (the view's title after the tabs when it isn't a tab), the **cover column** on the left (about a third of the width, in every view) beside the view, a blank line, the **player bar** (two rows), a blank line, the **key hints**. Two cells of margin left and right and blank lines between blocks: the owner asked for "a bit more space".

**Narrow terminals (owner, session 012):** the cover column hides by itself below **90 columns** (`ui::COVER_AUTO_WIDTH`), so lists keep their room. `c` (`toggle-cover`) flips what the last frame showed: on a narrow terminal it shows the column (down to 50 columns, below which the screen would get under 20 cells), on a wide one it hides it. The choice lasts for the run, not saved in `tui.toml`. Modelled as `app::CoverColumn { Auto, Shown, Hidden }`; `tests/render.rs` checks all four transitions at 80 and 110 columns.

### Cover art (owner, session 010: left column, every view)
- **What it shows:** the selected row's cover (a track's or album's: the album's shown edition; an artist's first album with a cover until artist images exist; in Playlists the playlist's first matched track, on a playlist page the selected entry), else the playing track's. Under it: title, a dim second line, and "now playing" in the accent when it shows what plays. Tapping the column opens the page of what it shows.
- **Where covers come from:** client-core's `cover`: `GET /api/library/releases/{id}` answers a freshly signed `cover_url` (the mirror stores URLs without signatures), the bytes are fetched without the key, cached atomically under the data dir as `<edition>.jpg|png|webp` (the extension sniffed from the bytes; the first cache's `<edition>.img` files are renamed on first read), a missing cover is remembered as `<edition>.none` for an hour, the cache is pruned to a byte budget; offline, cached covers still load. The decoded image is shrunk once to at most 1024 px a side (`cover::MAX_EDGE`) before anything keeps it.
- **Drawing:** ratatui-image 12 (`Picker`) plus our own reading of its answer (`art::detect`, below); `tui.toml` can force `sixel`, `kitty`, `iterm2`, `halfblocks` or `off`. Detection runs before raw mode, before anything else reads stdin. Images are square-cropped and scaled to the box; the box's height comes from the real cell size (a square cover is `width × cell width / cell height` rows), not a fixed 1:2.
- **Detection** (`art::decide`, pure and tested; `art::detect` gathers the inputs and logs them):
  1. `off` / `halfblocks` / `sixel` / `kitty` / `iterm2` in `tui.toml` win (`Reason::Configured`).
  2. `auto`: ratatui-image's query (DA1 for sixel, the kitty query, `CSI 16 t` for the cell size, 2 s timeout). If it picked a graphics protocol, that's it (`Answered`).
  3. If it settled on half-blocks: on **Konsole** (`KONSOLE_VERSION` set) use sixel (`KonsoleSixel`, see "What was wrong"); else if `TERM`/`TERM_PROGRAM` names a sixel terminal that draws ours correctly (first `-` part: `foot`, `mlterm`) use sixel (`TermHint`); in both cases only when the cell size is known, from the query's answer or else the window's pixel size (`TIOCGWINSZ` through crossterm), otherwise half-blocks (`NoCellSize`).
  4. Otherwise half-blocks, with the reason: `NoAnswer(<ratatui-image's error>)` or `NoGraphics`.
  The choice, the cell size, the query time, the env hints and the reason go to the log (`info`, "cover art protocol"); **Settings → Cover art** shows "sixel · 9×19 px cells · Konsole: sixel (…)"; and an `auto` that ends on half-blocks is said once at start: `cover art: half-blocks — <reason>; set art = "sixel" in tui.toml if the terminal has sixel`. Never a silent fallback.
- **Work limits:** at most 3 loads and 2 encodes run at once (`art::MAX_LOADS`, `MAX_ENCODES`), and only for what a frame shows or what plays. A frame over the limit asks for nothing; every finished load or encode is an event, every event redraws, and that frame asks for what shows *then*: scrolling past twenty albums no longer queues twenty downloads ahead of the one the selection stops on.
- **What was wrong (owner, session 012: "art in the tui is so pixel, it should be the real image and it doesn't load always, it takes a long time to load, and it does not appear in mpris"):**
  1. *Pixelated:* the owner runs Konsole (26.08). ratatui-image 12 **blacklists sixel and kitty whenever `KONSOLE_VERSION` is set** (its compatibility matrix marks Konsole's sixel broken; the 13.0 notes name the two bugs: Konsole erases one extra cell to the right of a sixel image, and erases other images to its right). It doesn't even send DA1, answers half-blocks, and `detect` took that silently. Both bugs need something to the right of the image: the cover column is the only image on screen and has a 3-cell gap to its right, so sixel is safe here. foot answers DA1 with sixel and was never affected. Kitty graphics on Konsole stay off: Konsole has no unicode placeholders, which ratatui-image's kitty needs.
  2. *Slow:* the demo runs the debug `chorus`, where the image crates ran at opt-level 0. Measured on the owner's covers (1000×1011 JPEG; a 3243×3262 one), per cover, before → after:

     | step | 1000 px before | 1000 px after | 3000 px before | 3000 px after |
     |---|---|---|---|---|
     | decode | 816 ms | 28–48 ms | 4 388 ms | 86–109 ms |
     | shrink to ≤ 1024 px | — | 0 | — | 91 ms |
     | accent sample (48 px) | 110 ms | 8 ms | 1 103 ms | 8 ms |
     | sixel encode, 38×18 cells | 655 ms | 45 ms | 2 879 ms | 45 ms |
     | **total** | **1.6 s** | **~0.1 s** | **8.4 s** | **~0.25 s** |

     Fixes: `[profile.dev.package.*]` `opt-level = 3` for `image`, `zune-jpeg`, `zune-core`, `png`, `fdeflate`, `image-webp`, `icy_sixel`, `quantette` (the sixel quantiser: alone it was most of the encode), `palette` and `ratatui-image` (client-only leaf crates, the server's builds don't change); the decoded cover shrunk once to 1024 px (every resize and every encode at a new size used to start from the 3000 px original); the work limits above (scrolling used to start a download, decode and encode for every row passed, all competing with the one wanted). The owner's library: 745 of 837 album folders have `cover.jpg`, mostly 1000–1200 px, ~550 KB.
  3. *Doesn't always load:* (a) the slow path above looked like nothing loading; (b) **92 of the owner's 837 album folders have no cover file**: the server serves only `cover|folder|front.jpg|jpeg|png|webp` beside the music, not embedded art, so those showed the ♪ placeholder (fixed on the server later in session 012: embedded art is served first, design/COVER-ART.md); (c) a failed encode marked the cover missing for the whole run, and a "no cover" answer was never asked again in the run (now: a failed encode is remembered per size only; "no cover" expires after an hour like client-core's `.none`); (d) a failed load (offline, a server error) was retried only on the next key press, since nothing redrew after the 30 s (now the loop ticks while the shown cover waits on a retry).
  4. *Not in MPRIS:* the playing cover was loaded only when the cover column happened to show the playing album, and the art published only when its file already existed. Now every snapshot asks for the playing edition's cover (`App::publish_media` → `Art::want`, even with `art = "off"`), and its arrival republishes the metadata with the art. `mpris:artUrl` is a percent-encoded `file://` URL of the cached file with its real extension (`media_keys::art_url`).
  To see it: `CHORUS_LOG=info,chorus_client_core::cover=debug,chorus_tui=debug chorus`, then `~/.local/state/chorus/tui.log` has "cover art protocol" (the reason), "cover loaded" (source, bytes, fetch_ms, decode_ms) and "cover encoded" (encode_ms) lines.
- **Rendering guards** (`art.rs`), each against a bug seen in other players:
  1. *Flicker / CPU:* an image is encoded once per (cover, cell size), off the event loop, and drawn with the stateless `Image` widget. An unchanged frame produces the same cells, ratatui's diff sends nothing, so sixel data isn't re-sent every frame.
  2. *Leftover pixels:* the whole cover box is painted every frame (blank cells first, then the image). When a smaller image or none replaces a bigger one, the old cells are rewritten as text, which erases the old pixels.
  3. *Selection changes and scrolling:* while the wanted cover loads, the previous image stays only if it was encoded for the same size, so fast scrolling doesn't flash empty and a resize never shows an image of the old size.
  4. *Popups:* an open popup hides the image (placeholder): text drawn over sixel pixels and then removed would leave a hole, and an image can't be dimmed. Closing the popup redraws it.
  5. *View switches:* the column sits at the same place in every view, so a switch never moves it; the encoded image is reused.
  Failures (offline) retry after 30 s, "no cover" after an hour, never every frame. A bounded number of decoded (24, each ≤ 1024 px) and encoded (8) images is kept.

### Colour
The accent is client-core's `accent::pick` on the shown cover (24 hue bins weighted by chroma; greys don't vote; an almost colourless cover keeps tuna's default), then `accent::readable` caps the saturation and moves the lightness until the WCAG contrast against the terminal background (`theme = "dark" | "light"` in `tui.toml`) reaches the floor. Pure functions with tests; `accent_from_cover = false` turns it off.

### Player bar
One bar at the bottom of every view, two rows: left, the state glyph and title, then credit · album; centre, the **progress bar with elapsed and total either side**, and under it ⏮ ▶/⏸ ⏭; right, `vol N%` and under it `− +` and the repeat state. Now playing no longer repeats the progress (a render test counts it). No shuffle indicator (owner: shuffle waits for its own design). With nothing queued: `■ nothing queued`, an empty bar, `--:--`.

### Unbuilt features [G-064]
Discover, the review inbox and editing are one dim, borderless line each; no outlined boxes. The owner's order for the bigger TUI features (session 010): Settings → Exploring (both built) → the review inbox and the journal [G-132]; editing is mostly for the web UI but still needed here eventually [G-133].

**Paused visualiser and Up next (owner, 2026-12-11):** when playback is paused the visualiser keeps its last frame, frozen and dimmed [G-064]; Up next keeps showing 3 tracks.

**Lyrics and the visualiser keep their space** (owner, session 012: "the lyrics disappeared, i would like a blank space while they are not built"; "also leave the space for the visualizer"). Now playing is laid out by `views::now_layout` from the screen's height alone, never from what plays, so nothing moves when they land:
```
                                                                (margin, on a tall screen)
  Near Dark                       title, credit, album · year   (3 rows)
                                                                (blank)
           the sung line          lyrics: all the rest, ≥ 3 rows
                                                                (blank)
                                  visualiser: 8 rows
              visualiser · soon   (its bottom row)
                                                                (blank)
  Up next                         title + 3 tracks, always last (4 rows)
```
*(Session 013, G-222: Up next moved under the visualiser and a top margin added, owner's request; earlier it sat under the title.)* The split is tuna's track view (lyrics `Min(3)` above a blank row and an 8-row spectrum). On a short screen the margin goes first, then the visualiser shrinks (and disappears below 2 rows), the lyrics keep 3. The visualiser area is blank but for one small dim note; `draw_visualiser(f, area)` is the stub the visualiser work fills in. A unit test pins the heights at 30, 16 and 13 rows. "Up next" is now a fixed title + 3 rows (the Queue view has the rest).

**Synced lyrics on Now playing** (session 012, [LYRICS.md](LYRICS.md) §9). When the playing recording changes (`App::follow_lyrics`, from every snapshot and library load) the TUI asks client-core's `LyricsStore` once: the server's versions, else the copy cached on disk (`<mirror dir>/lyrics/`), so lyrics heard once work offline. It follows the best version (`lyrics::best`: original before translations, synced before plain, the owner's files before LRCLIB). `views::lyrics_rows` (pure, unit-tested) decides the rows, `draw_lyrics` paints them centred:
- **synced:** the sung line (`lyrics::current_line`: the last stamp reached, 200 ms early, the version's offset applied) sits on the area's middle row in the accent (bold), the lines around it dim; the text moves up one row per line, so the eye never has to search. Before the first stamp the first line waits on the middle row, unlit;
- **plain:** dim, a window that slides from the top to the bottom over the song's length;
- **instrumental, none, still loading, offline without a cached copy:** the area stays blank (owner: blank space, not boxes); a failure is logged, never shown.
Long lines are cut with `…` at the area's width. Not built yet: the keys (scrub `↑↓` + `Enter` to seek, select, copy) [G-091], word-by-word highlight for enhanced LRC and choosing another version (translation, romanised) [G-093].

### Key hints (3–5 per view, then `? keys`)
Rendered from the action table, so a rebinding in `keys.toml` shows; key in the accent, label dim; a notice replaces them for 5 s.

| View | Hints |
|---|---|
| Now playing | `Space` play/pause · `n` next · `d` devices · `/` search |
| Queue | `Enter` play · `x` remove · `J` move · `r` shuffle on/off (G-224, built session 013) |
| Library | `Enter` open · play · `o` page · `e` enqueue · `/` search |
| Playlists | `Enter` open · `e` enqueue · `a` play next |
| Discover | `Enter` play · `e` enqueue · `a` play next · love · `/` search; on the home: an artist's `Enter` opens their page or searches for them, hate = not interested; an empty search goes back to the home. An album or artist opens in full [G-366]: every track, missing albums too; `Enter` plays (a song without a known stream is looked for, and asked about when unsure), `S` saves the album, `Esc` goes back. `W` on a library album or artist page opens the same |
| Search (typing) | type to search · `Esc` results |
| Search (results) | `Enter` play · open · `o` page · `e` enqueue · `/` type |
| Settings | `→` change · `←` back · `Esc` home |
| Artist page | `Enter` open album · `e` enqueue · `Esc` back |
| Album / playlist page | `Enter` play from here · `e` enqueue · `a` play next · `Esc` back |
| Devices popup | `Enter` play there · `Esc` close |
| Help popup | `Esc` close |

Why these: the first hint is what Enter does there (the one thing people guess wrong), then the one or two view-specific verbs, then the way out. Volume, seek and the view numbers are dropped: the player bar and the tab bar show them, and they are on `?`.

### Popups
Help and the device picker share one helper: the screen behind is dimmed (every cell kept, in dim grey), a centred box is cleared, a rounded border in the accent, a title, two cells of horizontal padding and one row vertical, content in groups (help: Everywhere | Lists, Library, Queue, Settings, two columns). A tap outside closes; a tap on a row selects, a second tap acts. **Devices:** with one device the picker says "Only this device is online. Open chorus on another device (the phone, the web) and it appears here." (the owner's demo showed only the TUI and looked broken); when Connect is down, "Not connected to the server".

### Scrobble accounts (session 016) [G-215]
Settings' **Scrobble accounts** row ("2 accounts · Enter manages") opens a popup over the screen: one row per account (`●` on, `○` off, then client-core's `account_line`: protocol · name at the server · state), then **+ Connect a ListenBrainz account** and, when the server has a Last.fm API account, **+ Link a Last.fm account**. Under the rows, what the selection needs: an account's queue and last failure (`account_detail`: "12 waiting · 3 held · last error: rate limited (…)", or "nothing waiting").
- **Enter** on an account switches forwarding on/off; `r` sends what waits now (`account-retry`; in this popup `r` is not shuffle); `x`/`Del` removes, **pressed twice** on the same account (the first press says what the second does; any new list disarms it).
- **ListenBrainz:** Enter opens a token box. Type or paste the token (bracketed paste is on, so a paste is one event; the TUI turns it off on every way out); it shows as dots with a length, never the token. Enter sends it, and the server checks it with ListenBrainz before saving it; Esc cancels. Paste also feeds the search box.
- **Last.fm:** Enter starts the web-auth and the popup shows the page to approve chorus on (the popup is 110 columns wide so the ~100-character URL fits on one line to copy). The row becomes **✓ Finish linking Last.fm**; Enter asks the server, and client-core's `finish_lastfm` turns its 409 into `Linked::NotApproved` ("not approved yet: approve chorus on that page, then Enter again") instead of an error.
- Every change is said in the status line and answered with the list re-read (`Services::sink_change`). Online only: offline the popup says the accounts need the server.
- Tested end to end in `tests/render.rs` `scrobble_accounts`, against a real chorusd with fake ListenBrainz/Last.fm links: connect with a pasted token, off, retry, remove twice, Last.fm before and after approval.

### Listen imports (session 016) [G-158]
Settings' **Listen imports** row ("2 imports · Enter manages") opens a popup: the user's imports, newest first, one line each from client-core's `import_line` ("spotify · done · 4 files · 12345 stored · 210 already there"), then **+ Import a listening history: ‹ format ›**. Under the rows, the selected import's per-file report (`import_detail`: listens, stored, already there, refused, to review, skipped with reasons; "ignored" for a file the format doesn't read) or its error.
- **← →** (or `h`/`l`) on the popup pick the format (ListenBrainz, Last.fm, Maloja, Spotify; `import-format-next`/`-previous`, so in this popup they don't seek). **Enter** on the start row opens a path box: type or paste a file, or a folder (Spotify's history is a folder of JSON files; every visible file directly in it is sent, and the server reports the ones it doesn't read as ignored, so nothing is skipped silently). `~/` is the home folder. Enter uploads; Esc cancels.
- client-core's `files_at` reads the files off the event loop and refuses more than the server's 1 GiB limit before reading them. The server imports in the background; the popup re-reads the list every 2 s while one runs (`Services::watch_imports`, one watcher at a time), and Enter on an import re-reads it.
- Tested in `tests/render.rs` `mix_and_imports`: the popup, the format picker, a pasted folder, the upload and the finished import's report (the test server's import port is unwired, so the import fails and the popup shows why).

### Library control (session 016) [G-226]
On the Library, **`v`** cycles the filter: all → with a loved song → rated (the album or a song on it) → starred → lossless (an edition has a lossless copy) → lossy only → added in the last 30 days. **`O`** ("order"; `o` opens pages) cycles the sort: name (artists A–Z, albums newest first) → recently added (artists by their newest added album, albums newest added first) → newest release. The header adds the arrangement ("2 artists · 2 albums · 4 tracks · lossless · by recently added"); an empty result says "No album matches this filter". A search hit the filter hides clears the filter when revealed.
- The arranging is client-core's `arrange` (`Library::arranged`, pure and tested), so the web and Android get the same filters. "Added" is `ReleaseGroupDto.added_at`, the album row's `created_at` (the first scan that found it); a mirror synced from an older server has none, and those albums sort last and are never "added lately".
- Not kept between runs yet (it starts at all / by name). Sort options on the other lists are G-118.

### Play a mix (session 016) [G-259]
**`g c`** [G-119] opens the same popup with the composers the files' tags name. **`g e`** ("gEnres", `genres.rs`) [G-245] opens every genre with its counts; Enter lists one's songs, Enter again plays from there, `e` queues a song, `o` opens its album, `g m` plays a mix of the genre, Esc goes back one step. Online only ([GENRES](GENRES.md)).

**`g d`** ("get, download") [G-168] asks the server to fetch the selected streamed song, or the playing one, into the library as a file.

**`g i`** ("info", `info.rs`) [G-247] reads about the open page's or the selection's artist or album (a song's is its album) in the read-only popup: the text with its source, licence and page, the links, the portrait's author. The cover column shows an artist's portrait when the server has one. Online only ([ARTIST-INFO](ARTIST-INFO.md)).

**`g m`** ("go mix", beside `g r`) asks the server for 60 songs picked by the user's shuffler (`GET /api/library/random-tracks`, SHUFFLE.md §Random mixes) and plays them as the context, in the server's order: client-core's `play_mix` turns shuffle off first (the queue would otherwise reshuffle the mix) and starts a `ContextRef::Mix` context with the mix's seed. Songs this device's mirror doesn't hold yet are left out. Offline it says that a mix needs the server and that `g r` shuffles this device's library.

### Library upkeep (session 017) [G-216, G-217]
Two Settings rows, wording from client-core's `upkeep`:
- **Library scan:** the last scan's report ("Enter scans now · last scan
  2026-12-11: 2731 files, 3 new, 1 gone"; the hint first, so a narrow screen cuts the report). Enter starts one; while it runs the row shows the stage and count, re-read every 2 s.
  When it ends the report is said, and a sync pass fetches the new music. If a scan already runs (started
  by someone else), that one is followed.
- **Deleted imports:** a popup of the imported playlists the user deleted, which importing skips;
  Enter lets one come back with the next import.

### Choosing the copy that plays (session 017) [G-212 partial]
On the song page, Enter on a copy (its line or any of its facts) makes it the one that plays on
every edition; Enter on the chosen one goes back to the automatic pick. The dim line at the bottom says
which of the two Enter does. It needs the server; the page redraws from the server's answer.

`P` on a copy plays it now, this once [G-213]: its track goes to the front of the queue and starts,
streaming that copy (client-core's `Session::play_copy`: a one-time `CopyChoice` the player's
source honours by fetching the copy's own signed `/stream/copies/{id}`). The next time the track
plays, the pinned or automatic copy plays again. The queue holds tracks, not copies, so a copy that
isn't on a track of the library (`found_on_track` empty) can't be played this way; the notice says so.

### The Journal (session 017) [G-132]
`U` ("undo") opens the Journal: three books, `Tab` / `→` / `l` to the next and `Shift+Tab` / `←` /
`h` back. **My changes** lists the person's likes, ratings, stars and hides, newest first; Enter
undoes the selected one. **Library history** lists merges, edits, links and their undoing ("undid:
changed a field of “Untrue” · ana"); Enter undoes the selected event (needs `curate`). **Review
inbox** lists the rules' open questions ("same song? “A” — Burial ⇄ “A (Remastered)” — Burial ·
87 % · same ISRC") with the count still open; `y` merges, `n` keeps the two apart for good
(needs `curate`). A line that can't be acted on is dimmed, and Enter on it says why. The lines come
from client-core's `journal` module, names read from the mirror, so the web will show the same
words. Online only; a page of 100 per book. Batch decisions (`decide_reviews`) stay for the web.

### A copy on its own edition (session 017) [G-212]
On a song page's copy, `V` ("version") pins that copy on the edition whose tags named it
(`found_on_edition`): there it plays instead of the automatic pick, while other editions keep
theirs. Pressing it again unpins it there. Enter still pins a copy on every edition, which beats
an edition pin only where no edition pin exists (the server's rule). Default chosen overnight:
the copy's own edition, not the edition the page was opened from, because the song page has no
edition of its own. The copy's facts say "pinned on N editions".

### The copy preference (session 017) [G-212]
Settings → "Prefer copies" shows the user's general copy rule: the one over everything, on any
network (COPY-RULES.md). Enter/→ and ← step through automatic (the server's pick, lossless first),
lossless, the smallest, Opus, FLAC, MP3 and CD rips; automatic removes the rule. Rules for an
album, an artist, an edition or one network are counted beside it ("· 2 narrower rules") and are
made in the web (G-203). client-core `copy_rules::{step, rules_line, set_general}`.

### The Queue view in sections (session 017) [G-154]
The Queue view (`2`) shows headings from client-core's `queue_view`: "Played (n)" (dimmed),
"Now playing", "Next in queue (n)", "Next from: <album> · ⇄ spread (n)". Headings are never
selected: moving, Home/End and taps skip them; after a remove or a move the selection stays on
its entry (or the nearest one). Numbers stay the flat position (the player bar's "track 3 of 12").

### A source's record, the sources' status (session 017) [G-304]
In the Sources popup, `o` on a link opens that source's record as MusicBrainz's (or another
source's) kept copy says it: the facts (title, credit, date, length), the ids (MBID, barcode,
ISRC), the tracks, the records it names, its page on the source's site. On a candidate the
record is already in the lookup's answer, so it opens at once. Esc comes back to Sources. On a
song's Sources, `m` asks AcoustID which recordings it sounds like ([FINGERPRINTS](FINGERPRINTS.md)).
Settings → Metadata sources lists every source that is on or has said something: on/off, its
claims (and superseded ones), links, refusals, kept records and open reviews. Both are one
read-only popup ("Reading"); the lines are client-core's `sources::{record_lines,
source_status_line}`. A source is switched on or off in the server's configuration, not here.

Popup sizing (fixed on the way): `list_popup` now takes the number of lines the rows and the
note need and adds the frame (border and padding, 4 lines) and the gap itself. It used to take a
total "extra" that had to include them, which cut the last rows or hints of several popups.

### Playlist editing (session 017) [G-133, part 1]
`C` (anywhere) adds the selected song, else the playing one, to a playlist: a picker lists the
playlists the person may change (owner or editor; view-only ones aren't offered) and, last,
"New playlist…", whose name box makes the playlist with the song in it. On a playlist's page
(scope "Playlist page", only when the page shows a playlist) `J` / `K` move the selected entry one
place down / up and `x` / Delete removes it; a view-only playlist says so instead. The page is
read again after each edit, with the selection kept on the entry (a move) or where it was (a
removal).

Why these keys: `J` / `K` / `x` are the Queue's move and remove, so the same hands work on both
lists; `C` ("collect") was free in every scope (`a` / `A` are "play next").

Offline: adding and removing go through client-core's write outbox (`Op::AddEntries`,
`Op::RemoveEntries`), so they work offline and show at once (an added song shows from its
recording's page until the next sync matches it to a track). Moving and making a playlist ask
the server: the outbox has no op for them yet; a move is followed by a sync so the page shows the
server's order.

Part 2: the Playlists view (scope "Playlists") renames the selected playlist (`E`, owner only;
the box starts with the current name), saves a copy as the person's (`Y`, the box starts with
"<name> (copy)") and deletes it (`x` twice: the first press says it goes for everyone it is
shared with). All three need the server; after each, a sync and the library read again bring
the list up to date. `E` / `Y` were free (`R` is Repeat; `y` is the review inbox's accept).

Part 3: `u` on a playlist page opens its History (online): the entry edits, newest first
("2026-12-12 · owner removed 1 song", "· undone", "(taking an edit back)"; lines are
client-core's `explore::playlist_edit_line`). Enter takes the selected edit back; an edit already
undone, or itself an undo, is dimmed and says so; the server refuses when the songs changed
since. After an undo, a sync, then the page and the history are read again.

Part 4: `w` on a playlist page opens Sharing: the members ("friend · may edit") and, for the
owner, "Invite someone…" (a name box; the invited person may listen). Enter on a member switches
listening ⇄ editing, `x` takes them off, `T` twice hands the playlist over (the owner stays on as
an editor; then a sync, the library and the page again). Others see the list and are told only
the owner changes it. The server's answer to each change is the new member list, so the popup
needs no sync. Inviting as a listener first is the cautious default: one more Enter makes them
an editor.

Part 5: Enter on an unmatched entry (an import that found no library song; editable playlists
only) opens Match: the library's candidates for what the file said, searched like the Listens
popup's unlinked texts (one shared helper, `services::library_candidates`: "artist title",
else the artist's songs). Enter on one matches the entry for everyone (online), then a sync and
the page again. On a matched entry Enter still plays from there.

Left: playlist folders (no TUI row asks for them yet: the Playlists view is flat).

### Listens (session 017) [G-086, TUI part]
`L` opens the Listens popup: three shelves, `Tab` / `→` / `l` between them. **History**: the
person's listens, newest first ("2026-12-11 · Burial — Archangel · external", "· not linked"
when no song is linked); `x` twice deletes the selected one (the first press says what the second
does: the listen goes here and, when the account allows, where it was scrobbled). **Unlinked**:
the texts no song is linked to, with their listen counts; Enter searches the library for
"artist title" and, when that finds nothing (a typo, a live version), lists the artist's songs;
Enter on a candidate links every listen of that text. **Suspicious**: the links the resolver is
least sure of, with its score and why; `x` says the link is wrong (unlinked, and kept unlinked).
`r` runs the resolver now. Lines are client-core's `listens::{listen_line, unlinked_line,
suspect_line}`. Dates are UTC (as the server keeps them). Online only; stats stay for the web.

### Lyrics by hand (session 017) [G-221]
On Now playing the list keys and the wheel pick a lyrics line and hold the text there; Enter or a
tap plays from it; Esc follows the song again. Details: [LYRICS](LYRICS.md).

### Sleep timer (session 017) [G-115]
`Z` steps through 15, 30, 45, 60, 90 minutes, the end of the track, off. While it runs the player
bar says "sleep 14 min". It pauses this device only. "End of track" pauses 0.4 s before the end, so the
next song isn't heard starting; if the track is skipped it pauses too. The timer keeps counting
while playback is paused. It isn't kept across restarts.

### Touch and mouse
Touch arrives as mouse events (a tap is a click, a swipe is the wheel). Mouse capture is on by default (`mouse = false` in `tui.toml`, `F9` toggles while running, so terminal text selection stays reachable).
- **One hit map per frame** (`hit.rs`): the renderer records each target with its rectangle *while drawing*; the input handler only looks a point up (topmost first: a popup is recorded after the screen under it). Geometry is never recomputed in the input handler, so a target can't be hit where it wasn't drawn.
- **Targets:** tabs; list rows in every view and popup (tap selects, tap the selected row again = Enter: open or play); the cover column (opens the page); the player bar's title (goes to Now playing); ⏮ ▶ ⏭, `−` `+`, the repeat state; the progress bar (press = seek point, drag scrubs, release seeks; a tap is press + release); the volume readout (wheel changes the volume); outside a popup (closes it); inside a popup on nothing (swallowed).
- **Sizes:** every target is at least one full row high; ⏮ ▶ ⏭ are 5 cells wide with a blank cell between them, `−` and `+` 3 cells each (the glyph padded by a space on both sides), the repeat state and the volume readout as wide as their text.
- **Wheel:** scrolls the list under it by 3 rows; over the volume it changes the volume.
- **Tests:** `tests/render.rs` taps the targets of the frame just drawn on `TestBackend` (tab, row select then open, wheel, repeat, volume, a seek at ¾ of the bar, a tap outside a popup, the cover column, settings rows) against a real chorusd.

### Exploring (owner order: settings, then exploring)
`o` (or a tap on the cover column) opens a page for the selection; pages stack and `Esc` walks back. **Artist page:** the discography grouped by kind (Albums, EPs, Singles, Compilations, Live, Other; client-core's `explore::Kind`), with year and edition count, and up to three related artists. **Album page:** its editions when there are several (label "2011 · Deluxe · CD · GB"), the shown edition's tracks by disc, and the selected track's **copies** (codec, quality, which one plays by default). **Playlist page:** every entry, matched or not ("N not in the library"); Enter plays from the selected entry (unmatched entries are skipped). Headings are drawn but never selected. **About (session 015, G-258):** an artist page ends with the artist's facts (kind, names, ids, relations with dates and sources), and an album page with the shown edition's (released, label, media, barcode, how many tracks have a copy). Both come from client-core's `details`, like the song page's.

### Details: the song page (session 015) [G-258]
The owner, session 014: "basically the interesting metadata of the server is all hidden". **`I`** opens the song page of the selected track, or of the playing one when nothing is selected (the same target rule as `f`/`s1`–`s5`). It stacks like every page, and `Esc` goes back. It is read from the mirror (client-core `details::song_page`), so it opens offline too. Every fact comes from client-core's `details` functions, so the web UI and Android will show the same labels.

**`M`** ("metadata", G-304) opens the **Sources** popup about the open page (a song; an album's shown edition; an artist), else the selected or playing song: each field with the source its shown value came from, its policy and `≠` when the sources disagree; every claim under it (the same claim from several files once, `×2`); the links to the sources' records (`linked` or `refused`). Enter on a claim uses its value (a manual edit naming the claim, held over rescans, undone in the history; needs `curate`). `x` on a link says it is wrong (unlinked for good; needs `curate`); on an album, `m` asks MusicBrainz about the edition now and lists the candidates judged against it (tracks agreeing, verdict), and Enter links the selected one. Online only (METADATA.md §11, §17 Q7).
- **About:** the recording's own facts (length, version, ISRCs, MusicBrainz ids, when it was added; whatever the server knows).
- **Credits:** each role with its people and where the fact came from ("you", MusicBrainz, the file's tags, a streaming provider).
- **On:** every edition the song appears on ("OK Computer · disc 1 · track 6", and `as "…"` when the edition titles it differently). Enter opens that edition's album page; `e`/`a` add the album.
- **Copies:** each copy's one-line label (accent), then all its facts indented under it: format, length, kind, provenance ("came from"), file path, when it was added, and how it plays (by default, pinned on editions).

Fact rows are selectable so a long page scrolls row by row. The render test (`tests/render.rs`, `explore`) opens it from an album page and checks every section.

### Search
Client-core's `search::search`: online, the server's ranked search (`/api/search`, relevance and importance, typo tolerance), bounded by 3 s; offline (or when the server can't answer), the mirror's FTS. The screen says which answered ("ranked by the server" / "offline: matches from this device's copy"). Hits the mirror doesn't hold yet are dropped (nothing to show them with).

### Settings
Read and written through client-core's `account_settings`: **quality on Wi-Fi** and **on mobile data** (presets cycle with `←`/`→`/Enter or two taps; an online-only `PATCH /api/me/settings`, then a sync brings it into the mirror), **show hidden songs** (the library honours hidden rows unless on), **scrobble accounts** (a row that opens their popup, below; the read-only lines under the settings list them too). **This device's quality**: the server now lets a device key read and set its own device's override (`GET`/`PUT /api/devices/{id}/stream-quality`, key with `stream`, that device only; owner, session 012). **Built (session 013):** the row reads the override when Settings opens and cycles "follows your setting" → every preset with `←`/`→`/Enter (shown at once, then the server's answer; offline it says it needs the server). TUI-only rows: cover art protocol, accent from the cover, terminal background, mouse; plus server, login, audio, sync, Connect, mirror path.

### Files
`~/.config/chorus/tui.toml` (`art`, `accent_from_cover`, `theme`, `mouse`, `volume`; unknown keys are refused with the file and line) and `keys.toml` (`"key" = "action"`, `none` unbinds); read and written by client-core's `prefs` (atomic writes). The **volume is kept**: every confirmed change is written back and restored at start (open question 8).

### MPRIS / media keys
Client-core's `media_keys` (souvlaki over zbus, feature `media-keys`, on by default): one thread owns the controls; the TUI sends what plays, with the playing cover as a `file://` URL (loaded for MPRIS whatever the cover column shows; §Cover art "What was wrong" 4); metadata on track change, playback on a play/pause flip or a ≥ 1 s position jump, volume on change (tuna's lesson: publishing every frame backed up D-Bus). Media-key requests become ordinary player commands. Without a session bus it logs and runs without.

### Playlists on the owner's library (finding)
The Playlists view shows whatever the server's mirror holds, with entries, and plays them. On the real library it was empty because the demo ran `--playlist-sync-secs 0`, which turns the server's `.m3u8` import off; the TUI doesn't work around that (a server read-only mode that still imports is being built separately). The empty view says so: "Playlist files in the library appear here once the server's playlist sync has imported them."

### Shuffle: not built [G-015]
Owner, session 010: shuffle gets its own design pass. *(Built in session 013: `r` and a ⇄ indicator in the player bar; G-224 changes `r` to on/off.)*

### Prior art for this pass
| From | Taken | Avoided |
|---|---|---|
| **tuna** (the owner's; ratatui-image 4, `StatefulImage`, `Picker::from_query_stdio`, a local `dominant_color`) | the art panel on every screen, querying the terminal before raw mode, half-blocks fallback, the accent from the cover | re-encoding through `StatefulImage` on every resize/frame; the single most vivid pixel as the accent (one red pixel in a grey cover won) |
| **ratatui-image** (MIT, dependency) | protocol detection (`Picker`), sixel/kitty/iTerm2/half-block encoders, the stateless `Image` widget for pre-encoded protocols | the libchafa feature (pkg-config link); `StatefulImage` (re-encodes when the area changes) |
| **rmpc** (BSD-3-Clause; design only) | an album-art pane beside lists in any layout; clearing the image area when the art changes or a popup opens; a cover cache on disk | its own escape-code writer |
| **spotify-player** (MIT; design only) | cover in the playback panel, popups centred over the view, mouse clicks on the progress bar to seek | per-frame cover redraw |
| **ncspot** (BSD-2-Clause; design only) | a status bar with the progress bar in the middle, shuffle/repeat glyphs on the right (repeat taken, shuffle left out by the owner's call), mouse support for lists and the bar | — |
| **termusic** (GPL-3.0; design only) | ueberzug/sixel/kitty choice as a config key with an automatic default | — |
| **Spotify / Material popups** | dimmed backdrop, tap outside to close | — |

No code was copied from any of these.

### What's left
- The visualiser (an FFT tap on the cpal output): the last of the owner's four "switch from tuna" features (synced lyrics: session 012; their keys: G-091).
- Shuffle (its own design pass), the palette (`:`).
- Artist images (the column uses an album cover until the server has them); the accent computed once on the server (DESIGN-UI §6) instead of per client.
- Per-device quality from the TUI needs a server change (below).
- Real-terminal check on Konsole and foot (sixel) by the owner: the render tests use half-blocks on `TestBackend`, which can't show pixel leftovers. Konsole now gets sixel by our own rule (§Cover art); if its sixel bugs show anyway, `art = "halfblocks"` is the way back.
- Covers embedded in the audio files (92 of the owner's 837 album folders have no cover file) need the server to serve them.

### Marked rows (multi-select) [G-091]
tuna's behaviour (its `queue_sel`/`search_sel`/`lib_sel` sets), in `marks.rs`:
- `Shift+↑↓` marks the selected row and the one moved to. Plain moves keep the marks, so several separate ranges can be marked. The tab line says `3 MARKED`; a marked row has a `•` in its gutter and the accent.
- Where: the Library, Search, the Queue, and the tracks, albums and entries of pages. Elsewhere (and in popups) `Shift+↑↓` just moves.
- Enter plays them as the new queue (appends in enqueue mode; songs queued by hand stay, as with any replace), `e`/`a` queue them, `C` adds them to a playlist, `x` removes them from the queue or the playlist. Acting ends the marks; leaving the `C` picker keeps them. `Esc` unmarks before it goes back.
- An artist or album stands for all its tracks; a song marked twice that way (album and track) counts once. A song twice in a playlist or the queue stays twice.
- A mark names what the row shows (track, entry id), not its index: unlike tuna, the queue can advance, or an artist open, without marks sliding to other rows. A mark whose row isn't listed (a closed album's track) doesn't count.
- Changing the view or page drops the marks, and so does an edited playlist being read again.
- Still for one row only: love/hate, ratings, hide, and `J`/`K` moves.

## Open questions for the owner
1. ~~**Day one.**~~ **Answered (2026-12-09): all four before switching:** library + queue + transport + MPRIS, cover art + accent, synced lyrics (pulls M4 lyrics forward), visualiser. Was: Which tuna features must the first usable chorus TUI have before you switch? Recommended order: (1) library + queue + transport + MPRIS, (2) cover art + accent, (3) synced lyrics (needs the server's lyrics, M4), (4) visualiser. Is anything else a blocker (mouse, multi-select, enqueue mode)?
2. ~~**Keys.**~~ **Answered: tuna's keys as defaults, plus `f`/`F` love/hate and `d` devices.** Was: Keep tuna's bindings exactly as defaults (recommended: your muscle memory), with the new ones `f`/`F` love/hate and `d` devices, or switch to an ncspot/rmpc-style vim scheme? And is `d` for devices fine now that download moved to the server?
3. ~~**tuna's acquisition features**~~ **Answered: (a) move to the server (M5/M7/M8); keep tuna installed for downloading until then.** Was: (YT Music explorer, download, paste a URL, LB "created for you" playlists). (a) Retire them with tuna and get them back as server features (M5 acquire, M7 capture, M8 discovery) (recommended: one implementation for every client); (b) keep tuna installed alongside until M5/M8 ship (no work, two apps for a while); (c) port them into the chorus TUI temporarily (duplicates work that M5 redoes).
4. ~~**Where does playback happen by default?**~~ **Answered: load the queue paused at the saved position.** Was: The TUI announces itself as a Connect player. When you open it while the phone is playing, it shows "Playing on phone" with remote controls (decided, CONNECT.md). When nothing plays anywhere: load the queue paused at the saved position (recommended) or start empty?
5. ~~**Config format.**~~ **Answered: TOML in `~/.config/chorus/` (`tui.toml`, `keys.toml`).** Was: TOML in `~/.config/chorus/` (`tui.toml`, `keys.toml`; recommended, like jellyfin-tui/rmpc use their own formats) — any preference?

6. ~~**(new, session 010) The art panel.**~~ **Answered by the owner (session 010): a left column with the cover in every view** (built in session 012, §Redesign). Was: tuna showed the cover on every screen; the slice shows it on Now playing only, and the footer says what plays everywhere else. Recommended: keep it on Now playing, and add a small cover of the selected album beside the Library once ratatui-image lands; or (b) tuna's panel on every screen (familiar; costs ~38 % of the width for lists).
7. ~~**(new, session 010) Enter on a track.**~~ **Answered (owner, 2026-12-11): the track's album becomes the context, playing from that track** (the two-layer queue: what you queued yourself still plays first) [G-113]. Was: As built it replaces the queue with the track's album and starts there (tuna's Library and Spotify do this). Alternative: replace the queue with that one track. Recommended: keep the album.
8. ~~**(new, session 010) Volume.**~~ **Built (session 012): saved in `tui.toml` and restored at start.** Was: It is the player's software gain (percent², 50 % ≈ −12 dB), not the system mixer, and not kept across restarts yet. Recommended: save it in `tui.toml` and start there; or follow the system volume (as mpv-based tuna did).

## Next (after the answers)
1. ~~The skeleton app: tabs, footer, Now playing + Queue + Library over the mirror and the player.~~ Done (session 010, §As built).
2. ~~MPRIS (souvlaki); the server's ranked search when online.~~ Done (session 012).
3. ~~Art~~, ~~keymap file, help~~, ~~lyrics~~ (session 012); visualiser, palette.

## Owner requests after trying the TUI again (2026-12-12)
Registered in [GAPS.md](../GAPS.md), which has the details and what the code shows so far:
- Discover is a home with shelves; search is one part of it [G-314].
- The demo runs every stream source [G-315].
- A search box takes the keyboard only after `/` or a click [G-316].
- YouTube links in imported MusicBrainz/ListenBrainz playlists play [G-317].
- Fewer unrecognised tracks in playlists and the queue [G-318].
- Search finds playlists and Discover results [G-319].
- Sorting is easy to find and the same in every list [G-320].
- Tracks, copies, releases and recordings show their details (codec, bitrate, source) where one browses [G-321].

_Updated in session-004 — 2026-12-09 (M3 design)._
_Updated in session-005 — 2026-12-09 (owner answered the M3 open questions)._
_Updated in session-010 — 2026-12-10 (first usable slice: as built, prior art taken, tui-demo.sh)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
_Updated in session-012 — 2026-12-10 (TUI redesign: cover column, player bar, hints, popups, touch, explore, settings, MPRIS)._
_Updated in session-012 — 2026-12-10 (cover column hides below 90 columns; `c` toggles it)._
_Updated in session-012 — 2026-12-10 (the server side of "this device's quality": a device key may now set its own)._
_Updated in session-012 — 2026-12-10 (cover art: Konsole sixel detection with reasons, timings, work limits, MPRIS art; lyrics and visualiser space on Now playing)._
_Updated in session-012 — 2026-12-10 (synced lyrics on Now playing: follow rules, blank when none)._
_Updated in session-012 — 2026-12-10 (the coverless albums: fixed on the server, COVER-ART.md)._

_Updated in session-012 — 2026-12-11 (owner-request audit: the review inbox and editing views registered, G-132 and G-133; Enter on a track answered; the paused visualiser)._
_Updated in session-013 — 2026-12-11 (this device's stream quality: client-core methods and the TUI row)._
_Updated in session-013 — 2026-12-11 (rate, star album, hide keys)._

## Owner requests after trying the TUI on ~/Music (2026-12-11)
- **Now view and help** [G-222]: the title, artist and album appear three times (header, under
  the art, player bar): show them once; Up next always below the visualiser; bigger art and more
  breathing room; the `?` help legible (grouped, aligned, generated from the keymap); Settings
  and lyrics findable (the owner could not find them).
  **Built (session 013):**
  - The track is named once, by the view's title block. On Now playing the cover column has no
    caption, and the player bar's left side says `track 3 of 12 · in the queue` instead of the
    title (shuffle and repeat are already on its right). Other views keep the caption and title.
  - Up next is always last, under the visualiser; a margin row above the title when tall.
  - The art takes two fifths of the width on Now playing (22–72 columns, was 3/10, ≤ 42), and
    the whole column's height (no caption).
  - Settings is the sixth tab (`6`, still `F7`), so it is visible on the tab bar.
  - `?` help: sections by purpose (`action::Group`: Playback, Screens, Love/rate/hide, In a list,
    Library, Queue, Settings, The app; an exhaustive match, so a new action must pick one), keys
    aligned per section in the accent, descriptions cut with `…` to the column, sections packed
    top to bottom into as many columns as the height needs and the width allows (≥ 24 columns
    each, never split), the popup nearly full-screen. Descriptions were shortened to fit.
  - Footer hints: `r shuffle` on Now playing, `gr shuffle all` on the Library.
  - Lyrics were already drawn (the owner's song had none until the `.txt` fix); their keys are
    G-221.
- **Shuffle controls** [G-224] **built (session 013):** `r` turns shuffle on with the shuffler
  chosen in Settings ("Shuffle with": spread, weighted, random; a per-user setting
  `shuffle_algorithm`, synced to every device) and off again. `g r` shuffles the whole library
  (client-core `playing::shuffle_all`: one track per song, a `PlayContext` with
  `ContextRef::Library`, sampled down to the queue's 10 000 entries by the seed when larger).
- **The library needs more control** [G-226]: filters and sort options on the Library view.

_Updated in session-013 — 2026-12-11 (owner requests after trying the TUI)._
_Updated in session-013 — 2026-12-11 (G-222 Now view and help built; G-224 shuffle controls built)._

_Updated in session-015 — 2026-12-11 (the TUI song page)._

_Updated in session-016 — 2026-12-11 (the scrobble-accounts popup, G-215; listen imports G-158, library control G-226, play a mix G-259)._

_Updated in session-017 — 2026-12-12 (scans, deleted imports, copy pins, lyrics by hand, the sleep timer)._
_Updated in session-017 — 2026-12-12 (the Sources popup, G-304)._
_Updated in session-017 — 2026-12-12 (play a chosen copy once, G-213)._
_Updated in session-017 — 2026-12-12 (the Journal popup, G-132)._
_Updated in session-017 — 2026-12-12 (source records and statuses, G-304; popup sizing; the Queue view's sections, G-154; edition pins and the copy preference, G-212)._
_Updated in session-016 — 2026-12-11 (the scrobble-accounts popup, G-215)._
_Updated in session-017 — 2026-12-12 (Discover rows play)._
_Updated after session-017 — 2026-12-13 (albums and artists in full)._
_Updated after session-017 — 2026-12-12 (marked rows, G-091)._
_Updated after session-017 — 2026-12-12 (owner requests, G-314–G-320)._
_Updated after session-017 — 2026-12-12 (the Genres popup; composers)._
_Updated after session-017 — 2026-12-12 (the information popup)._
_Updated after session-017 — 2026-12-13 (the Discover home)._
