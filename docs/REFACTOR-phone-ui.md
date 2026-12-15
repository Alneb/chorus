# The web UI on a phone, and the owner's web notes of 2026-12-14

The owner's notes ([feedback](memory/feedback/owner-2026-12-14-web.md)): the app must work well on a
phone (touch, layout, safe areas, Connect controls); history too plain and without "playing now";
the artist page's buttons in a weird order; no mark of whether a song is a file or a stream;
titles that don't go to their page; and, added the same day, sorting on every list. The song page
("Details / On these albums / Plays from") was liked and kept as it is. What was built is in
[design/WEB.md §6](design/WEB.md#6-names-sources-sorting-and-the-phone-owner-feedback-2026-12-14);
this file says why it looks the way it does.

## 1. Prior art (no code copied: the layouts and behaviour only)

| What | Who does it how | What chorus takes |
|---|---|---|
| Names as links | Spotify web, Feishin (GPL-3.0), Navidrome's web UI (GPL-3.0), Jellyfin web (GPL-2.0, behaviour only): the title, artist and album of a row each link to their page; a row click selects, a double click plays | The same on a desktop. On a phone, a tap on the row plays (every phone player does), the names still go to their pages |
| Source mark | Plexamp marks what is downloaded, Symfonium (proprietary) badges a song by its server and whether it is cached, Feishin shows the server's icon per row | One small mark per row: a disc for a file here, the stream mark for a stream, beside the format that names the service |
| Header buttons | Spotify's album and artist pages: Play, Shuffle, heart, download, "···" on the left, sort and list view on the right; Feishin the same split | Actions left with "···" last among them, view controls (only yours, sort) apart on the right; on a phone their own line |
| Sort | Spotify (sort per playlist, "custom order" first, remembered), Feishin (a sort menu per list, remembered per list), Navidrome (column headers) | One menu control per list, the list's own order first, the same choice again turns it round, remembered in the browser: each playlist its own, the other views one per kind |
| History | Last.fm's library and ListenBrainz's listens page: "Scrobbling now" on top, then rows with cover, title, artist, album and time; Plexamp's history: the device and how much was heard | "Playing now" on top with its device, then richer rows; device and skipped per listen wait for the server [G-390, G-391] |
| Phone player and menus | Spotify, YouTube Music and Finamp: a full-screen player with a bar to close it, the song's menu, a device button under the controls; long-press menus as bottom sheets with the subject's name on top | The same; the menu is one component that becomes a sheet under 720 px |
| Connect on the phone | Spotify: the mini player says "Playing on …" in green and has a device button | The same, in the accent colour |

## 2. Choices made (and what was not done)

- **One link helper, not a copy per page.** `links.ts` returns the route (or nothing), `To.svelte`
  draws it; nothing stops a click: the router's window listener must still see it, so a row asks
  `onLink(e)` instead.
- **The global song-row rules are `.song-row`.** They were `.song`, and the player bar's own box
  of that name lit up on hover (owner, 2026-12-14: "a weird halo"). The same trap was hit before
  with `.round` (see Cover.svelte).
- **Sorting is a view, never an edit.** A playlist sorted otherwise than its own order can't be
  dragged; its order changes only by moving songs. Album pages lose their track numbers when
  sorted otherwise (they would lie).
- **Sorting stays in client-core's vocabulary.** `view.ts` is shared with the terminal and the
  apps (tested against `view-examples.json`); new views borrow a list kind and rename its first
  order instead of adding kinds on one side only [G-392].
- **Each playlist remembers its own order** (owner, 2026-12-15; until then all playlists shared one
  choice). The rules are in `sortMemory.ts` (a `SortPlace` is a kind of view, or one playlist by its
  public id), tested without a browser. The old shared choice is left unread: nobody chose it for all
  of them. The usual order is kept as no entry, so only playlists sorted otherwise take room. Other
  views (albums, artists, search, history, loved) keep one choice per kind.
- **History sorted otherwise than by time is one flat list**: days make sense only in time order.
- **No swipe gestures yet** [G-397]: they need care not to fight scrolling, and were not asked.

## 3. Open

G-390 to G-399 in [GAPS.md](GAPS.md).

_Written in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-14._
_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-15._
