# The terminal app

`chorus` is a music player for the terminal. This page has its screens, keys and files for users, and how it is built
for developers. The logic is in [CLIENT-CORE](CLIENT-CORE.md); this crate (`crates/chorus-tui`) draws and maps keys.

The terminal app receives fixes. New features go to the web interface and the phone app.

## Starting

```sh
chorus login https://music.example.org   # sign this device in
chorus                                   # open the player
```

| Option | Values | Meaning |
|---|---|---|
| `--server`, `CHORUS_SERVER` | an address | which server, when you are signed in to several |
| `--audio` | `device` (default), `silent`, `none` | where the sound goes |
| `--no-connect` | | don't announce this device to your other devices |

`chorus login` prints a page and a code, and waits until you have let the device in.

| Option of `login` | Meaning |
|---|---|
| `--method pair` or `idp` | pair on the server's page, or sign in at the identity provider |
| `--name` | the device's name (by default "chorus TUI on" and the host's name) |
| `--gate`, `CHORUS_GATE` | a header for a login page in front of the server, as `Name: value` |

To try it without a server of your own, run `bash docs/scripts/tui-demo.sh`. It makes a small library and starts a
server that goes away when you quit. The script's head lists its options.

## Screens

| Key | Screen | Shows |
|---|---|---|
| `1` | Now | the song, its lyrics and the next three songs |
| `2` | Queue | what played, what plays, what you queued and what the list brings next |
| `3` | Library | artists, their albums and songs as a tree |
| `4` | Playlists | your playlists and those shared with you |
| `5` | Discover | suggestions, and a search in the streaming services |
| `6`, `F7` | Settings | this device, your account and the server |
| `/` | Search | the library; without the server, this device's copy |

### Exploring

`o`, or a click on the cover, opens a page about the selection. Pages stack, and `Esc` goes back one. An artist's page
has the albums by kind and related artists. An album's page has its editions, its songs and the copies of the selected
song. A playlist's page lists every entry, also those that match no song.

### Details

`I` opens the page of the selected song, else of the one that plays. It has the song's facts, its credits with where
each comes from, the editions it is on and its copies. `Enter` on a copy makes it the one that plays; `Enter` again
goes back to the automatic choice. The page is read from the mirror, so it opens offline too.

### Search

Search asks the server and waits up to 3 seconds. Without an answer it searches this device's copy. The screen says
which of the two answered.

## Layout

From top to bottom: the tabs, the cover beside the screen, the player bar and the key hints.

- **The cover** takes about a third of the width. It hides below 90 columns, and `c` shows or hides it; it needs at
  least 50 columns. It shows the selected row's cover, else the playing song's.
- **The player bar** has the song, the progress with both times and the buttons, and the volume with the repeat state.
- **Now** divides the height by the screen's size alone, so nothing moves when lyrics arrive.

### Lyrics

Synced lyrics keep the sung line in the middle of their area. Plain lyrics slide by over the song's length. The arrow
keys or the wheel pick a line; `Enter` plays from it, and `Esc` follows the song again. [LYRICS](LYRICS.md) says where
they come from.

## Keys

`?` or `F6` shows every key. These are the defaults.

### Everywhere

| Keys | Action |
|---|---|
| `1` to `6`, `Tab`, `Shift+Tab` | switch screens |
| `Esc` | close, go back, home |
| `Space`, `p` | play or pause |
| `n` `.` / `N` `,` | next / previous |
| `←` `h` / `→` `l` | back / forward 5 s |
| `+` `=` / `-` | louder / quieter |
| `r`, `R` | shuffle, repeat |
| `g r` | shuffle the whole library |
| `g m` | a mix of the library |
| `g M`, `g X` | a radio around the selection; stop it |
| `g e`, `g c` | genres, composers |
| `f`, `F` | love, hate |
| `s 1` to `s 5`, `s 0` | rate, clear the rating |
| `S` | star the album |
| `H`, `g H` | don't play this song again; never play this artist again |
| `C` | add to a playlist |
| `g d` | have the server download a streamed song |
| `i` | enqueue mode: `Enter` adds to the queue instead of replacing it |
| `I`, `g i`, `M` | the song's page, about the artist or album, metadata sources |
| `d` | devices |
| `L`, `U` | listens, journal |
| `Z` | sleep timer: 15, 30, 45, 60 or 90 minutes, the end of the track, off |
| `c`, `F9` | cover, mouse |
| `/`, `?`, `q` | search, keys, quit |

### Lists

| Keys | Action |
|---|---|
| `j` `k`, `↓` `↑`, `PgDn` `PgUp` | move |
| `g g` `Home`, `G` `End` | top, bottom |
| `Enter` | open or play |
| `e`, `a` | add to the queue, play next |
| `o`, `W` | open the page; open the album or artist in full, with the songs you don't have |
| `Shift+↑`, `Shift+↓` | mark rows |
| `O` | choose the order |
| `Backspace` | collapse |
| `P`, `V` | play this copy once; pin it on its edition |

Marked rows act together: `Enter`, `e`, `a`, `C` and `x` take them all. An album or artist stands for all its songs.
`Esc` unmarks.

### By screen

| Where | Keys | Action |
|---|---|---|
| Library | `J` `K`, `v` | next / previous artist, change the filter |
| Queue | `J` `K`, `x` `Del`, `Shift+Del` | move a song down / up, remove, clear |
| Playlists | `E`, `Y`, `x` twice | rename, save a copy, delete |
| Playlists | `b`, `B` | a smart playlist's rules, a new smart playlist |
| Playlist page | `J` `K`, `x` | move, remove |
| Playlist page | `u`, `w`, `b` | history with undo, sharing, rules |
| Settings | `→` `←`, `Enter` | change |

### Key hints

The last line shows the three to seven most useful keys of the screen, then `?`. They come from the key table, so your
own keys show there. A message takes their place for 5 seconds.

## Popups

The screen behind a popup is dimmed. `Esc` or a click outside closes it.

| Popup | Opened with | Holds |
|---|---|---|
| Devices | `d` | your devices; `Enter` plays there |
| Listens | `L` | history, most played, last 30 days (Enter plays from there, streams too), unlinked texts, doubtful links |
| Journal | `U` | your changes, the library's history, and the questions waiting for a decision |
| Sources | `M` | where each fact comes from; `x` unlinks, `o` opens the record, `m` asks MusicBrainz or AcoustID |
| Sharing | `w` on a playlist | the members; `Enter` changes what one may do, `x` removes, `T` twice hands the playlist over |

A key that deletes or hands over must be pressed twice. The first press says what the second will do.

Entries of an imported playlist that match no song can be matched by hand: `Enter` on one lists the candidates.

## Settings

| Rows | Notes |
|---|---|
| Quality on Wi-Fi and on mobile data; this device's own quality | the device can follow your account's setting |
| Show hidden songs, and other switches of your account | [SETTINGS](SETTINGS.md) |
| Shuffler, copy preference | [SHUFFLE](SHUFFLE.md), [COPY-RULES](COPY-RULES.md) |
| Loudness, crossfade, equaliser | on this device only |
| Cover art, accent from the cover, theme, mouse | on this device only |
| Library scan, deleted imports, metadata sources | for the library |

### Scrobble accounts

The row "Scrobble accounts" opens a list of your accounts with their state. `Enter` turns forwarding on or off, `r`
sends what waits, and `x` twice removes an account.

- **ListenBrainz:** `Enter` on the row to connect opens a box for the token. The token is never shown, and the server
  checks it before it keeps it.
- **Last.fm:** `Enter` shows a page where you approve chorus. Press `Enter` again afterwards.

### Listen imports

The row "Listen imports" lists your imports with their reports. `←` and `→` choose the format: ListenBrainz, Last.fm,
Maloja, Spotify or YouTube Music. `Enter` asks for a file or folder, up to 1 GiB. The server imports in the background.

## Files

| File | Holds |
|---|---|
| `~/.config/chorus/tui.toml` | settings |
| `~/.config/chorus/keys.toml` | your keys |
| `~/.local/state/chorus/tui.log` | the log; `CHORUS_LOG` sets its level |

Settings in `tui.toml`; an unknown one is refused with its line:

| Setting | Default | Values |
|---|---|---|
| `art` | `auto` | `auto`, `sixel`, `kitty`, `iterm2`, `halfblocks`, `off` |
| `accent_from_cover` | `true` | `true`, `false` |
| `theme` | `dark` | `dark`, `light`: the terminal's background |
| `mouse` | `true` | `true`, `false` |

The app also keeps the volume and the orders of lists there.

`keys.toml` adds or changes keys. Each line gives a key the name of an action, and `none` frees it. The names are in the
`actions!` table of `crates/chorus-tui/src/action.rs`, such as `play-pause`, `next`, `shuffle`, `toggle-cover`:

```toml
"ctrl-s" = "shuffle"
"g g"    = "none"
"f9"     = "none"
```

Modifiers are `ctrl-`, `alt-` and `shift-`. Named keys are `space`, `enter`, `esc`, `tab`, `backtab`, `backspace`,
`del`, `up`, `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown` and `f1` to `f12`.

## Cover art

With `art = "auto"` the app asks the terminal what it can draw. It uses sixel, kitty or iTerm2 graphics when the
terminal answers, and half-blocks otherwise. Settings shows what was chosen and why, and an `auto` that ends on
half-blocks says so at start.

- **Konsole, foot and mlterm** get sixel even when the query stays silent, as long as the size of a cell is known. If
  images leave traces, set `art = "halfblocks"`.
- **A cover that can't be loaded** is tried again after 30 seconds.

`art.rs` follows these rules, and each prevents a visible fault:

1. An image is encoded once for each cover and size, outside the event loop. An unchanged frame sends nothing.
2. The whole box is painted every frame, so a smaller image leaves no pixels of a larger one.
3. While a cover loads, the last image stays only if it has the same size.
4. A popup hides the image, because text over sixel pixels would leave a hole.
5. The cover has the same place in every screen.

### Timings

At most 3 covers load and 2 are encoded at a time, and only those a frame shows. A cover is shrunk to 1024 px before
anything else. The crates that decode and encode pictures are optimised in development builds too (`Cargo.toml`).
**Why:** without that, a large cover takes seconds instead of about a tenth of one.

## Colour

The accent comes from the shown cover and is moved until it has enough contrast against the terminal's background.
A cover without colour uses the default accent.

## Touch and mouse

Every target can be clicked or tapped: tabs, rows, the cover, the buttons, the progress bar and the volume. A click
selects a row, and a second one opens or plays it. The wheel scrolls three rows, and changes the volume over the volume.
`F9` gives the mouse back to the terminal, for selecting text.

The renderer records each target while it draws it (`hit.rs`), so a click can't hit something that isn't there.

## Media keys

The app registers on the session bus as an MPRIS player with title, cover, position and volume. Without a session bus
it runs without.

## How it runs

- **One loop** waits for keys, the player's snapshots and the results of tasks. Every frame is drawn from memory.
- **No network or disk in the loop.** Lists come from the mirror; searches, covers and changes run in tasks.
- **One table of actions** (`action.rs`) feeds the keys, the help and the hints. An action without a handler doesn't
  compile.
- **Only drawing here.** What another client would need too belongs in the client core.
- **The terminal is restored** when the app ends, also after a panic.

`tests/render.rs` draws every screen on a test terminal against a real server, and clicks what was drawn.

## Limitations

- The visualiser and the command palette aren't there; Now keeps an empty area for the first, and `:` only says so
  [G-064].
- Keeping music for offline use has no screen [G-012].
- Lines of the lyrics can't be selected and copied [G-091].
- Playlist folders aren't shown, and the library can't be edited beyond playlists and the journal's decisions [G-133].
- There is no tag editor [G-198], no list of the server's downloads [G-420] and no statistics [G-086].
- Names and lyrics in other scripts have no Latin reading [G-367].
