# Roadmap

What gets built, in order. One page on purpose: every open item with its details is in
[GAPS.md](GAPS.md), and how each part works is in [design/](design/). Order agreed on 2026-12-22.

**Where it is today.** One server in daily use: your files, streams and listening history in one
library; suggestions, mixes and downloads; the web app, the Android apps, the terminal app, and the
OpenSubsonic and Jellyfin APIs for other players.

## 1. Built, waiting for its release
What was agreed on 2026-12-22 for the apps, and the parts of the next step that were ready:
- **Playback** that always goes on to the next song or says why; the queue goes on with similar songs;
  earlier queues; speed from 0.5 to 2.
- **Sign-in** in both apps: server address, custom headers, the browser, name and password, a code.
- **Pages redesigned:** Settings, Server and Tidy up; the full player; the wide layout; album, artist and song pages.
- **History that explains itself:** what plays now, where and on which device, what was skipped, and
  the best guess beside each old listen that has no sure song.
- **Android:** a home you arrange, Downloads like the library, a widget [G-448].
- **Discovery:** new releases by the artists you like, and one search over everything.
- **Library:** pieces of one album join it, a song's page lists its versions [G-019], cleaner titles.

First comes trying all of it on real phones and the real library, and fixing what turns up.

## 2. Next: discovery and the library
Two lines of work that can run side by side.

**Discovery**
1. **A model of your taste** [G-183], planned in [TASTE-MODEL](design/TASTE-MODEL.md). It learns from
   what you play, skip, love and keep, starting from patterns in public listening data. It proposes; one
   ranker mixes it with the other sources, says why, and has a dial from familiar to adventurous. First a
   design with a measured baseline: it ships only if it beats today's suggestions on listens held back
   from it. Streaming popularity is not used.
2. **Picks from people:** listeners with similar taste, Bandcamp, blogs, radio stations [G-184].

**Library**
1. **Better matching:** more songs linked to MusicBrainz, and fewer questions [G-235, G-382].
2. **Genres** from more sources; they feed the taste model too [G-330].
3. **Mass tag editor:** values for many songs at once, with a preview and undo [G-199].
4. **File reorganiser:** names and folders by a pattern you set, with a preview and undo [G-193, G-194].
5. **Relations from MusicBrainz:** covers by others, samples, who is in which band [G-018, G-019].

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
