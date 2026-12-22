# Roadmap

What gets built, in order. One page on purpose: every open item with its details is in
[GAPS.md](GAPS.md), and how each part works is in [design/](design/). Order agreed on 2026-12-22.

**Where it is today.** One server in daily use: your files, streams and listening history in one
library; suggestions, mixes and downloads; the web app, the Android apps, the terminal app, and the
OpenSubsonic and Jellyfin APIs for other players.

## 1. Now: finish the apps
The web app (which is also the desktop app) and the Kotlin Android app.
- **Bugs first**, playback before anything else.
- **Sign-in** in both: server address, custom headers, the browser (OIDC), name and password, a code.
- **Pages redesigned:** Settings, Server and Tidy up; the full player; the wide layout.
- **History that explains itself:** what plays now, what was skipped [G-391], and the best
  guess shown beside each old listen that has no sure song.
- **Android:** music that goes on when the queue ends, earlier queues, a home you arrange, playback
  speed, a widget [G-448].

## 2. Next: discovery and the library
Two lines of work that can run side by side; they start once step 1 is done.

**Discovery**
1. **Radar:** new releases from the artists you like, as a shelf and a playlist [G-182].
2. **One search:** library, catalogue and streaming services in one list, each song once [G-169, G-187].
3. **A model of your taste** [G-183], planned in [TASTE-MODEL](design/TASTE-MODEL.md). It learns from what you play, skip, love and keep, starting from
   patterns in public listening data. It proposes; one ranker mixes it with the other sources, says
   why, and has a dial from familiar to adventurous. First a design with a measured baseline: it
   ships only if it beats today's suggestions on listens held back from it. Streaming popularity is
   not used.
4. **Picks from people:** listeners with similar taste, Bandcamp, blogs, radio stations [G-184].

**Library**
1. **Better matching:** more songs linked to MusicBrainz, clean titles, fewer questions, and
   questions that show what differs [G-235, G-382].
2. **Genres** from more sources; they feed the taste model too [G-330].
3. **Mass tag editor:** many songs at once, with a preview and undo [G-199].
4. **File reorganiser:** names and folders by a pattern you set, with a preview and undo [G-193, G-194].
5. **Versions of a song** (live, remaster, cover, demo) together on its page [G-018, G-019].

## 3. Later
- Bandcamp purchases as FLAC [G-219]; songs caught from other apps [G-185].
- Concerts, your own videos and YouTube's, on the artist's page only [G-141, G-476].
- Accounts for friends [G-442].
- The code split into feature crates.

## In every step
- **Offline, sync and moving music between devices** keep getting faster and more dependable.
- **Slow queries and repeated code** go down; no number in [DEBT.md](reports/DEBT.md) may rise.
- **New features go into the web/desktop app and the Kotlin app.** The terminal app and the older
  Android app (the web app in a window) stay and get fixes; the terminal app gets no new features.

Earlier plans: [11 to 22 December](history/roadmap-2026-12-11-to-12-22.md),
[9 to 11 December](history/roadmap-2026-12-09-to-12-11.md), and [PLAN.md](PLAN.md) for the first design.
