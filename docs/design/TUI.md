# The chorus TUI (`chorus`): screens, keys and how it's built

_M3, session 004 (night of 2026-12-09). Crate: `crates/chorus-tui` (binary `chorus`). All logic is in client-core ([CLIENT-CORE.md](CLIENT-CORE.md)); this crate draws and maps keys. Prior art: [research/07](../research/07-m3-clients.md) (tuna's UX table, ncspot, rmpc, spotify-player, jellyfin-tui)._

**Status:** first usable slice built (session 010, 2026-12-10): the frame, Library / Queue / Now playing / Search / Playlists / Settings, help and device overlays, transport through the player actor, offline browsing from the mirror. Placeholders that say "later": Discover, synced lyrics, cover art, visualiser, palette. Try it: `bash docs/scripts/tui-demo.sh` (§As built). Not yet: MPRIS, `keys.toml`, multi-select, mouse, the accent from the server. [G-064]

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

**Layout as built.** As designed above: tab bar on top; the screen; a two-line footer (what plays, tuna's `━━◉┈┈` progress bar, volume, "playing on <device>"; then the view's key hints, replaced for 5 s by a notice). tuna's persistent art panel became the left 38 % of **Now playing** only: with art still a placeholder, a panel on every screen would be an empty box everywhere, and the footer already says what plays (open question 6).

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

**Keys built** (tuna's defaults, research/07 §1): `1`–`5`, `Tab`/`Shift+Tab`, `Esc` (close, else home), `j k ↑ ↓`, `gg`/`Home`, `G`/`End`, `PgUp`/`PgDn`, `J`/`K` (artists in the Library, reorder in the Queue), `Enter` (open a closed node; on an open node or a track, replace the queue and play; a track starts its album there; in enqueue mode it appends), `e` enqueue, `a`/`A` play next, `i` enqueue mode, `Space`/`p`, `← → h l` seek ±5 s, `n .`/`N ,`, `+ =`/`-`, Queue `x`/`Del` and `Shift+Del`, `f`/`F` love/hate (again: clear), `d` devices (Enter transfers), `/` search, `?`/`F6` help, `F7` settings, `q`. New: `⌫` closes a Library node. **Stubs that say so:** `r` shuffle (waits for the server's shuffle model), `:` palette. **Not yet:** `Shift+↑↓` multi-select, `F9` mouse, the lyrics keys. [G-091]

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
1. ~~Mirror location helper~~, ~~a sync loop that tells the UI when the mirror changed~~: built (`session::mirror_path`, `SyncView::generation`). `connect::follow_sync` is now unused by the TUI (the session's loop also flushes writes); keep it or fold it into `session`. [G-065]
2. `Mirror::list` takes the kind as a string (`"group"`, `"edition"`, `"artist"`); a `DocKind` enum (what `DocKey::kind` returns) would make a typo a compile error. [G-066]
3. No lookup from a track id to its document: `Library::load` reads every edition to title queue entries. Fine today; at the 100k-track perf target an index (track uid → edition) would be cheaper than holding every edition. [G-067]
4. The in-process test server (`tests/support`) can't be shared across crates, so the TUI's `tests/render.rs` builds its own; a small `chorus-testkit` dev crate would remove the copy. [G-068]

## Open questions for the owner
1. ~~**Day one.**~~ **Answered (2026-12-09): all four before switching:** library + queue + transport + MPRIS, cover art + accent, synced lyrics (pulls M4 lyrics forward), visualiser. Was: Which tuna features must the first usable chorus TUI have before you switch? Recommended order: (1) library + queue + transport + MPRIS, (2) cover art + accent, (3) synced lyrics (needs the server's lyrics, M4), (4) visualiser. Is anything else a blocker (mouse, multi-select, enqueue mode)?
2. ~~**Keys.**~~ **Answered: tuna's keys as defaults, plus `f`/`F` love/hate and `d` devices.** Was: Keep tuna's bindings exactly as defaults (recommended: your muscle memory), with the new ones `f`/`F` love/hate and `d` devices, or switch to an ncspot/rmpc-style vim scheme? And is `d` for devices fine now that download moved to the server?
3. ~~**tuna's acquisition features**~~ **Answered: (a) move to the server (M5/M7/M8); keep tuna installed for downloading until then.** Was: (YT Music explorer, download, paste a URL, LB "created for you" playlists). (a) Retire them with tuna and get them back as server features (M5 acquire, M7 capture, M8 discovery) (recommended: one implementation for every client); (b) keep tuna installed alongside until M5/M8 ship (no work, two apps for a while); (c) port them into the chorus TUI temporarily (duplicates work that M5 redoes).
4. ~~**Where does playback happen by default?**~~ **Answered: load the queue paused at the saved position.** Was: The TUI announces itself as a Connect player. When you open it while the phone is playing, it shows "Playing on phone" with remote controls (decided, CONNECT.md). When nothing plays anywhere: load the queue paused at the saved position (recommended) or start empty?
5. ~~**Config format.**~~ **Answered: TOML in `~/.config/chorus/` (`tui.toml`, `keys.toml`).** Was: TOML in `~/.config/chorus/` (`tui.toml`, `keys.toml`; recommended, like jellyfin-tui/rmpc use their own formats) — any preference?

6. **(new, session 010) The art panel.** tuna showed the cover on every screen; the slice shows it on Now playing only, and the footer says what plays everywhere else. Recommended: keep it on Now playing, and add a small cover of the selected album beside the Library once ratatui-image lands; or (b) tuna's panel on every screen (familiar; costs ~38 % of the width for lists).
7. **(new, session 010) Enter on a track.** As built it replaces the queue with the track's album and starts there (tuna's Library and Spotify do this). Alternative: replace the queue with that one track. Recommended: keep the album.
8. **(new, session 010) Volume.** It is the player's software gain (percent², 50 % ≈ −12 dB), not the system mixer, and not kept across restarts yet. Recommended: save it in `tui.toml` and start there; or follow the system volume (as mpv-based tuna did).

## Next (after the answers)
1. ~~The skeleton app: tabs, footer, Now playing + Queue + Library over the mirror and the player.~~ Done (session 010, §As built).
2. MPRIS (souvlaki); the server's ranked search when online. (Mirror search and the Devices picker with transfer are built in a first form.)
3. Art, lyrics, visualiser; keymap file, help, palette.

_Updated in session-004 — 2026-12-09 (M3 design)._
_Updated in session-005 — 2026-12-09 (owner answered the M3 open questions)._
_Updated in session-010 — 2026-12-10 (first usable slice: as built, prior art taken, tui-demo.sh)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
