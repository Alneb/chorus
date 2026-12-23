# Roadmap

What gets built, in order. One page on purpose: every open item with its details is in
[GAPS.md](GAPS.md), and how each part works is in [design/](design/). Order agreed on 2026-12-22.

**Where it is today.** One server in daily use: your files, streams and listening history in one
library; suggestions, mixes and downloads; the web app, the Android apps, the terminal app, and the
OpenSubsonic and Jellyfin APIs for other players.

## 1. Built lately
In 0.0.16 and 0.0.17; what each release brought is in its [notes](https://github.com/Alneb/chorus/releases).
- **One file of a song**, whichever album or single it is on, on the server and the phone [G-480].
- **Playback** that goes on: a stream is read ahead, and a short loss of the network isn't heard [G-421].
- **The apps:** redesigned pages, thirteen themes, lists that keep their place, words and queue that close with a short pull.
- **Library:** albums that lack songs and their download [G-176], safer tag writing and file moves with a preview and
  undo [G-193, G-194], fewer doubles [G-382], deleted playlists that come back.
- **People:** accounts for friends who see nothing of your library [G-442], and accounts deleted with 30 days to change
  one's mind [G-001].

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
4. **Relations from MusicBrainz:** covers by others, samples, who is in which band [G-018, G-019].

## 3. Later
- Bandcamp purchases as FLAC [G-219]; songs caught from other apps [G-185].
- Concerts, your own videos and YouTube's, on the artist's page only [G-141, G-476].
- Separate libraries, one per person: a [proposal](design/SEPARATE-LIBRARIES.md) [G-041].
- The code split into feature crates.

## In every step
- **Offline, sync and moving music between devices** keep getting faster and more dependable.
- **Slow queries and repeated code** go down; no number in [DEBT.md](reports/DEBT.md) may rise.
- **New features go into the web/desktop app and the Kotlin app.** The terminal app and the older
  Android app (the web app in a window) stay and get fixes; the terminal app gets no new features.

Earlier plans: [11 to 22 December](history/roadmap-2026-12-11-to-12-22.md),
[9 to 11 December](history/roadmap-2026-12-09-to-12-11.md), and [PLAN.md](PLAN.md) for the first design.
