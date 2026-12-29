# The web interface

`web/` holds the interface of chorus: Svelte pages that run in the browser, in the desktop app and in one of the Android
apps. This page describes how it is built, for its developers. [STYLE](STYLE.md) describes how it looks.

## 1. Development

```sh
cd web
npm ci
npm run dev       # Vite's development server
npm run build     # web/dist, which chorusd serves
npm run check     # types
npm run lint
npm test          # unit tests
npm run e2e       # the pages in a browser, against a test server
npm run gen:api   # the API types, from the OpenAPI document
```

| Library | Use |
|---|---|
| [Svelte 5](https://svelte.dev) and Vite | the pages and their build |
| [openapi-fetch](https://openapi-ts.dev) | the typed API client |
| [Bits UI](https://bits-ui.com) | menus and the command palette |
| Tauri's API | the bridge to the core, in the apps only |

openapi-fetch stays at 0.15.2. **Why:** newer versions rewrite the response types, and ids of different kinds would mix.

## 2. One interface, two places

```text
             Svelte pages (web/)
              |  typed API     |  Player interface
   browser ---+--- desktop and phone apps
      |                 |
 HTTP to chorusd    commands and channels of Tauri
 <audio> in page    chorus-client-core: mirror, outboxes,
                    kept files, player, Connect
```

### 2.1 One typed API

Pages call the generated client, `web/src/lib/api/client.ts`. In the browser it sends HTTP with the session's cookie. In
the apps the same call goes to the core, which answers from the server or from its mirror
([APP §3](APP.md#3-the-bridge)). A page never knows where it runs.

Reads that are made at the same moment travel as one `POST /api/batch`.

### 2.2 The Player interface

`web/src/lib/player/types.ts` defines what a page knows of the player: a snapshot and the commands. Pages draw the
snapshot and never keep a queue of their own.

| Where | Implementation |
|---|---|
| Browser | two `<audio>` elements, the second one preloading; Web Audio for loudness and equaliser; Media Session for media keys |
| Apps | the core's player, over Tauri |

In the browser the server's queue is the only queue. A browser may refuse to start sound that nobody asked for on the
page; it then shows a button to press.

### 2.3 Shared rules

Some rules exist twice, in the core and in `web/src/lib/view.ts`: the orders of each list, sorting, the current lyric
line and times. Both are tested against `crates/chorus-client-core/tests/view-examples.json`. Change a rule there first.

**Why not the core as WebAssembly:** it would add more to the page than the whole interface weighs, for about a hundred
lines of rules, and would need a weaker content security policy.

### 2.4 Serving

`chorusd` serves the built pages from the folder in `CHORUS_WEB` (`--web`).

- **Content security policy.** The page may load scripts, styles, pictures and sound from its own server only, and can't
  be put in a frame.
- **Compression.** The build leaves a `.gz` beside each script and stylesheet, and the server sends it.
- **Caching.** Files under `/assets` are named by their content, so a browser may keep them for good.

## 3. The apps on a phone

Android suspends a web view in the background. The sound therefore never depends on the page: a foreground service holds
the process, and the core plays ([APP §6](APP.md#6-android)).

## 4. Pages

| Address | Page |
|---|---|
| `/` | Home: what you played last, your week, most played, songs not heard for a while, newly added |
| `/search` | search in the library and the streaming services; suggestions before you type |
| `/albums`, `/artists`, `/songs`, `/loved` | the library's lists |
| `/album/…`, `/artist/…`, `/song/…` | one album with its editions, one artist, one song with its files and streams |
| `/genres`, `/composers` | all of them; `/genre/…` and `/composer/…` show one |
| `/label/…` | the albums on a label, by its name; an album's page leads there |
| `/playlists`, `/playlist/…`, `/folder/…` | every playlist in one list, those a service made apart; **Folders** shows them in their folders, and tidies the ones an import made. Pinned playlists come first in every order, also here when they lie in a folder |
| `/found/…` | an album or artist of a streaming service, in full |
| `/history` | what you played; from there `/stats`, `/recap`, `/wrapped` (a year told as a story, out on 1 December), `/marks` (loved and rated) and `/links` (unknown songs) |
| `/now` | the player over the whole window; `/now/more` opens the queue and lyrics over it on a phone |
| `/downloads` | what the server downloads |
| `/device` | what this device keeps, in the apps |
| `/settings/…` | look, playing, history, apps and account |
| `/tidy/…`, `/edit/…` | correcting the library: open questions, changes, missing songs, names, files, sources |
| `/server/…` | administration ([SERVER-PAGE](SERVER-PAGE.md)) |

The address is the only state of where you are, so links and the Back button always work.

## 5. Keys

| Key | Does |
|---|---|
| `Space` | play or pause |
| `N`, `P` | next, previous song |
| `←`, `→` | back, forward 10 seconds |
| `-`, `+`, `M` | quieter, louder, mute |
| `L` | love this song |
| `S`, `R` | shuffle, repeat |
| `Q`, `Y` | next songs, lyrics |
| `/` | search |
| `Ctrl+K` | the command palette |
| `Ctrl+Z` | undo what was just done |
| `?` | the list of keys |

In a list of songs, `↑` and `↓` move, `Enter` plays, `Shift` with the arrows picks several, `Ctrl+A` picks all,
`Ctrl+C` and `Ctrl+V` copy to a playlist, `Delete` takes out and `Esc` lets go.

## 6. Behaviour every page shares

- **Every name is a link** to its page (`lib/ui/links.ts`, `To.svelte`, `SongNames.svelte`). A click on a link in a row
  never also plays or picks the row.
- **Where a song plays from** is shown by `Source.svelte`: a file, or the service it streams from. The history shows
  what sounded then.
- **Sorting** has one control, `SortBy.svelte`, and is remembered for each view in this browser. Long library lists are
  sorted by the server, over everything there is. Playing a sorted list plays it in that order.
- **Page heads** have one order: the title, then what you can do, then how the page is shown (`PageHead.svelte`).
- **Long lists** draw only the rows in sight.
- **Reloads are quiet.** A page keeps what it shows while it asks for what changed, and never reloads a form somebody is
  typing in.
- **Undo.** Changes to playlists and to the library can be taken back.
- **Settings that belong to the device,** such as the theme, the volume and the sound, stay in the browser.
- **On a phone,** menus are sheets. Swiping down closes the player, up opens the queue, and sideways goes to the next or
  last song. A song swiped to the right joins the queue.

An album is listed once, whatever its editions; its page leads to the others.

## Limitations

- There is no report that runs the same scenarios on every client [G-343]. [CAPABILITIES](CAPABILITIES.md) checks that
  each feature exists, not that it behaves the same.
