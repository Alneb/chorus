# History

Generated from the git log by `docs/scripts/update-history.sh`.
Last regenerated: 2026-12-16 00:34:01 CET

## Summary

- Commits: 981
- Branch: work/round-2
- First commit: 2026-12-08
- Latest commit: 2026-12-16

## Graph

```
* 9cc4456f 2026-12-16 alneb  (HEAD -> work/round-2) fix: a picture that can't be fetched now is asked for again, an empty library folder keeps its songs, a new list replaces the whole queue; the queue shows what played before; the browser starts songs on the device that plays
* 4d80d1d6 2026-12-15 alneb  (origin/work/connect-offline, origin/main, origin/HEAD, work/connect-offline, main) docs: history
* 4f91ceb0 2026-12-15 alneb  fix(app): a song picked for another, paused device always starts there, also when it is the song it stood on
* 70c7f2c8 2026-12-15 alneb  docs: history
*   6a760e5d 2026-12-15 alneb  Merge main: identification and Tidy up
|\  
| * e54d5522 2026-12-15 alneb  (origin/work/identification) docs: history
| *   6533c520 2026-12-15 alneb  Merge main: the watcher, the extractor and the covers after their review
| |\  
| * | f07e0e27 2026-12-15 alneb  fix(identity): a concert is never merged with a studio take by length; an expired question can be asked again, and one nobody judged stays open
| * | 8cada1e4 2026-12-15 alneb  fix(web): a no to a whole group of questions is asked twice, since it can't be undone
| * | e00080d8 2026-12-15 alneb  docs: history
| * | b868de3e 2026-12-15 alneb  docs: identification and matching: why the backlog never ended, the rules, Tidy up, and how others do it
| * | 03be85e9 2026-12-15 alneb  feat(web): songs to try show the service mark instead of a cut-off sentence; the store's link tests get a file of their own
| * | d150a376 2026-12-15 alneb  docs: history
| * | dcb8e2a6 2026-12-15 alneb  feat(web): Tidy up shows both sides of every question, answers alike ones together, and works by keyboard and on a phone
| * | 96faaa08 2026-12-15 alneb  feat(curation): "Is this album that MusicBrainz release?" is decided like any other question
| * | 1294e064 2026-12-15 alneb  fix(matching): how often a song is played no longer decides, and a concert isn't the studio take
| * | feb41f42 2026-12-15 alneb  feat(scrobbles): honest progress for songs played elsewhere
| * | e138d5e4 2026-12-15 alneb  fix(scrobbles): the backlog of unidentified songs drains
| * | 473d62b8 2026-12-15 alneb  feat(identity): rules-v2: an unnumbered copy joins its album's song, compilations reissue, a lone agreeing song is sure
* | | 605000bf 2026-12-15 alneb  ci: one version of the cache action
* | | a4dc63cb 2026-12-15 alneb  docs: history
* | | 0839f1f7 2026-12-15 alneb  fix(client-core): albums listed without the server also before a default edition is settled; clippy; ci: the phone build keeps Gradle's downloads
* | | 29da7e82 2026-12-15 alneb  test(api): a replaced connection is still the player
* | | 5d0bb779 2026-12-15 alneb  docs: Connect by turns, the apps without a server, the system's player; prior art; gaps closed
* | | f8677d0a 2026-12-15 alneb  refactor(web): what both players show of the queue, once
* | |   315c88ba 2026-12-15 alneb  Merge main: the server review's fixes, per-playlist sort memory
|\ \ \  
| | |/  
| |/|   
| * | b55b8bda 2026-12-15 alneb  (origin/work/server-review-fixes, work/server-review-fixes) docs: history
| * | 2e8dff13 2026-12-15 alneb  Merge main: each playlist remembers its own sort order
| |\| 
| | * 65f73603 2026-12-15 alneb  docs: history
| | * 27eefd9e 2026-12-15 alneb  feat(web): each playlist remembers its own sort order
| * | cf057d2d 2026-12-15 alneb  docs: history
| * | a41216f9 2026-12-15 alneb  Merge main: downloads and loading streams pushed live, origins ranked by who set them
| |\| 
| * | 80d3d320 2026-12-15 alneb  docs: history
| * | 68c67508 2026-12-15 alneb  test: clippy's naming and loop lints in the new tests
| * | 2aafe7a9 2026-12-15 alneb  docs: history
| * | 71103a54 2026-12-15 alneb  test(scans): the slot test lets go of the progress channel before the next start
| * | c2f5baf3 2026-12-15 alneb  docs: the extractor's liveness, whose failure a breaker counts, and what the watcher really does
| * | 84219b0d 2026-12-15 alneb  fix(watcher): a lost event or a remount watches the directory afresh; stopping ends the scan
| * | 376d28ac 2026-12-15 alneb  refactor(extract): routing a line is its own function
| * | 3b9f0445 2026-12-15 alneb  fix(providers): a probe its caller drops counts as a failure, and only its own
| * | f1b58ac6 2026-12-15 alneb  fix(covers): a library directory that is one album has its cover again; folders are listed once
| * | 49dd207f 2026-12-15 alneb  fix(extract): a ping carries the workers' load; the sidecar's failures stay off the providers' breakers
* | | a64375c7 2026-12-15 alneb  feat(web): Connect by turns in the browser and the app's page: claims and answered handoffs, what was asked shown at once, a steady position, failures said; what is kept on this device and its offline states; server: a replaced connection hasn't left
* | | 2a9ce45f 2026-12-15 alneb  feat(app): the system's player gets the cover (notification, lock screen, MPRIS) and only what plays here; song, album and artist pages, and covers, without the server; what is kept, pin by pin; a CI workflow that checks the app and builds the phone's
* | | 0f69b670 2026-12-15 alneb  feat(client-core): the queue's standing (checking, remembered, current), an awake() that revives a dead connection, tests for yesterday's queue and for handing over and straight back
* | | caa26e13 2026-12-15 alneb  feat(client-core): Connect by turns: claims and answered handoffs, the queue read on its own (a failing library sync no longer leaves yesterday's song), dead connections noticed, remote edits load nothing here
* | | 49344e81 2026-12-15 alneb  feat(connect): the hub on the state machine: the old player plays until the new one answers, a broken connection keeps its device for 15 s, stale reports change nothing, a player paused for 10 minutes rests, nothing is dropped from an outbox
* | |   8cbc6b00 2026-12-15 alneb  Merge branch 'main' into work/connect-offline
|\ \ \  
| | |/  
| |/|   
| * | c6c85528 2026-12-15 alneb  (origin/work/downloads-review-fixes, work/downloads-review-fixes) docs: history
| * | 6aaae292 2026-12-15 alneb  chore(services): two clippy findings
| * | 06e65715 2026-12-15 alneb  chore: generated files (sqlx, OpenAPI, the web client) and what the first full CI run found
| * | e1316ee6 2026-12-15 alneb  ci: apt no longer asks Microsoft's repository, which nothing here needs (it answered 403)
| * | 3ec636fe 2026-12-15 alneb  docs: who hears the live downloads
| * | d3bd97d6 2026-12-15 alneb  docs: downloads and loading streams pushed live, origins ranked by who set them
| * | 1f3f281a 2026-12-15 alneb  feat(web): downloads and loading streams come over the event socket; no timers ask for them
| * | 3a0ec47b 2026-12-15 alneb  fix: a copy's origin says who set it, downloads and streams are pushed, sync backs off
| |/  
* / cf9dfd2d 2026-12-15 alneb  feat(connect): the session's state machine and its wire types: turns (epochs), acknowledged handoffs, stable device ids (the hub follows)
|/  
* 139a30e3 2026-12-15 alneb  (worktree-agent-a22e4ed121ac491e6, worktree-agent-a0f2fd6131578d770) docs: history
* 4c21067a 2026-12-15 alneb  fix(app): chorus's own 502-504 error body passes the bridge through
* dddc37ad 2026-12-15 alneb  fix(client-core): sync retries Retry failures in place and snapshots when far behind
* 77755a3f 2026-12-15 alneb  fix(store): picture tables take every Source name; a bad source errors
* 2f9e2f52 2026-12-15 alneb  docs: history
*   5d9df0b0 2026-12-15 alneb  Merge work/downloads: download destination settings, history and queue, Downloads page, stream loading feedback
|\  
| * 4ba8ee07 2026-12-15 alneb  (origin/work/downloads, worktree-agent-a59cc6904e7585582) feat(web): Downloads page, download settings with pattern preview, and player stream loading feedback
| * f538c790 2026-12-15 alneb  fix(downloads): apply migration 7 under legacy rename; finish downloads and stream feedback backend
| *   7f31dc78 2026-12-15 alneb  Merge branch 'main' into worktree-agent-a59cc6904e7585582
| |\  
| * | 90484afd 2026-12-15 Claude  feat(web): downloads helper with format costs and steps; Download all button for lists
| * | efe35334 2026-12-14 alneb  feat(downloads): the destination is a setting (folder + name pattern), a format choice, a history, progress and cancel
* | |   ef9dcec1 2026-12-15 alneb  Merge work/watcher-origin: watcher fixes and robust rewrite, copy service and origin from folder (Task B)
|\ \ \  
| * | | 4236c59f 2026-12-15 alneb  (origin/work/watcher-origin, work-clean) feat(origin): a copy's service and its origin from the file's folder
| * | | 085b03f5 2026-12-15 alneb  fix(watcher): folders with dots, remounts, stop, events, overflow, playlists
| * | | 6aaf9f0f 2026-12-15 alneb  chore: rustfmt the long line in web_ui.rs from main
| | |/  
| |/|   
* | | 37e4ddcd 2026-12-15 alneb  (origin/work/backend-feedback, worktree-agent-a8c4102b77fcf5ed1) style: rustfmt the backend-feedback work (the committed picture and whole.rs modules were unformatted; CI's work-branch step had been formatting them)
* | | 8bcb6f0b 2026-12-15 alneb  docs: REFACTOR-backend-feedback with the robustness review's covers and extractor work; gaps G-406–G-408
* | | 4d426c14 2026-12-15 alneb  fix(app): cache only successful media responses, not a transient 502 for a day
* | | 04fe915e 2026-12-15 alneb  fix(covers): one shared client for provider pictures, permanent misses remembered 24 h, case-insensitive sidecars one folder up for disc folders; cache the no-picture 404 an hour
* | | cbcfd475 2026-12-15 alneb  fix(extract): book one restart per dead process, warm workers before the handshake, answer the ping on its own lane, shed background pre-resolve when busy; give a dropped half-open probe back
* | | 37612f66 2026-12-14 alneb  refactor: whole.rs split (the artist page, the pictures of listed albums) and stream_match's text keys in their own module: split candidates 11 → 10; sync's frame handling out of push_loop
* | | 7cbb7888 2026-12-14 alneb  Merge main (the web UI's phone work) into the backend-feedback work
|\| | 
* | | f3d584ac 2026-12-14 alneb  fix(connect): the server closes a socket that sent nothing, not even a pong, for 90 s (a dozing phone stayed a device nobody could reach)
* | | bd2749f1 2026-12-14 alneb  fix(covers): pictures of listed records through the picture sources (the catalogue's image tables, the Cover Art Archive adapter), 404 and remembered when none; provider only as fallback; fix(match): a live album's song row is live, versions ordered by version fit, covers last, then length
* | | 27e53ed0 2026-12-14 alneb  feat(api): /cover/record serves the pictures of records the library lacks; artists on Discover and on artist pages carry picture_url; OpenAPI and the web client regenerated; docs: REFACTOR-backend-feedback, G-380–G-388, review-classes.sql
* | |   d1c50021 2026-12-14 alneb  Merge origin/main (session 026's found-cover Picture) into the backend-feedback work: found pictures are cached by chorusd, records main's token doesn't cover (artists, catalogue albums) get /cover/record
|\ \ \  
| | |/  
| |/|   
* | | 2d10db96 2026-12-14 alneb  wip(pictures): record picture route and picture URLs on artists (before merging main)
* | | a5bb11cd 2026-12-14 alneb  feat(pictures): pictures of what the library lacks (an album on an artist's page, a suggested artist) from the Cover Art Archive, Wikidata, fanart.tv and the catalogue file's images, fetched once and kept in the art cache; owned albums and artists fall back to the catalogue's pictures; two slow Discover queries rewritten (EXPLAIN before/after)
* | | 77cb2fbe 2026-12-14 alneb  fix(suggestions): the day's albums to try wait for MusicBrainz and never search the streaming providers (a burst of 40 artists' provider searches stalled the shared extractor on the live server)
* | | 77d7704e 2026-12-14 alneb  fix(extract): a slow search no longer kills the shared extractor and pauses every provider: requests queue for the sidecar's workers (their deadline starts when sent), two timeouts only ping it (killed when the ping goes unanswered), and a restart or a full queue is Busy, which no provider's breaker counts
* | | 27459e62 2026-12-14 alneb  fix(web): a change on the server drops only the kept answers that show it (background lyrics, loudness and pictures no longer make every page, provider searches included, ask again every 30 s); a song's streaming versions are kept like the rest
* | |   8f7d0e47 2026-12-14 alneb  Merge main into the backend-feedback worktree
|\ \ \  
* | | | dd47b9d1 2026-12-14 alneb  wip(covers): picture URLs repeat within a week window and are kept immutable; clients round sizes to the server's edges (recovered from the killed agent)
| | | | * 4c28ab91 2026-12-15 alneb  (worktree-agent-adbafdccd4ae1b92a, final-wip) wip final watcher + origin
| | | | *   1f8c19ad 2026-12-15 alneb  Merge branch 'main' into worktree-agent-adbafdccd4ae1b92a
| | | | |\  
| | | | |/  
| | | |/|   
| | | * | a402670b 2026-12-14 alneb  docs: history
| | | * | bb482abe 2026-12-14 alneb  chore(debt): accept split_candidates 10 → 11: crates/chorus-services/src/whole.rs became one with f13822cd (found-album pictures); the backend-feedback work moves the picture code into its own module and pays it back
| | | * |   7e1714bc 2026-12-14 alneb  (origin/work/web-feedback, worktree-agent-a97dbb8d9a240973d) Merge remote-tracking branch 'origin/main' into worktree-agent-a97dbb8d9a240973d
| | | |\ \  
| | | |/ /  
| | |/| |   
| | | * | 6de2f8f2 2026-12-14 alneb  refactor(web): one Beat component for the playing bars (song lists and History) and one stored.ts for this browser's kept choices (prefs and sorts): the two copies the debt gate counted; a kept sort is checked before it is used
| | | * | 114d555e 2026-12-14 alneb  fix(web): the icons sit in web/public and chorusd serves them at the root (/favicon.ico, /favicon.svg, /apple-touch-icon.png, icon-192/512, manifest.webmanifest: ROOT_FILES in web_ui.rs, with a test); a web manifest for a phone's home screen; icons.sh writes there; ICON.md says why
| | | * | 6c92a234 2026-12-14 alneb  feat(web): album cards link their artist; docs: WEB §6, REFACTOR-phone-ui (prior art, choices), credits, gaps G-390–G-399
| | | * | 85f1cdd7 2026-12-14 alneb  feat(web): names always go to their page (one link helper, To and SongNames), a source mark on every song row (file or which service), one sort control remembered per view (album, playlist, artist, search, loved, history), page headers in one order (Play, Shuffle, love, keep, ··· then the view controls apart), a richer history (playing now on top, covers, links, source, length), Connect from the phone's mini player and Now page, a bottom-sheet menu on phones, 44 px touch targets; the global song-row rules renamed .song-row (they lit up the player bar on hover)
| | | * |   375ca2b3 2026-12-14 alneb  Merge branch 'main' into worktree-agent-a97dbb8d9a240973d
| | | |\ \  
| | |_|/ /  
| |/| | |   
| | | * | 7e1c66b1 2026-12-14 alneb  feat(web): the pairing page is a real page: the sign-in card, the code typed big in the device's shape, what asks in plain words (its name and kind, when and from where, how long the code still works, a warning when it asks to manage the server), Approve and Deny, a done state, refusals in words; it works signed out and on a phone. One sign-in frame for the web, the apps and /pair; safe-area tokens that are nothing in the app
| | | | * e7c2f5c8 2026-12-15 alneb  wip: task B file origin
| | | | * d9df6021 2026-12-14 alneb  fix(watcher): folders with dots, re-sync and remounts, stop, events, overflow, playlists
| | | |/  
| | |/|   
| | * | aaaeb166 2026-12-14 alneb  docs: history
| | * | f13822cd 2026-12-14 alneb  fix(discover): covers for albums listed by MusicBrainz or the catalogue
| | * | d5a11fcb 2026-12-14 alneb  docs: history
| | * | 06779167 2026-12-14 alneb  chore(debt): accept one clippy allow — CopyDto's four independent facts
| | * | de168a1e 2026-12-14 alneb  refactor(server): the watcher flag in its own args group; no new clippy allow
| | * | 9f8264c6 2026-12-14 alneb  docs: history
| | * | b16c6d41 2026-12-14 alneb  feat: a stream's codec is a guess until it plays; formats name the provider and files get a disc
| | * | 6b2b072a 2026-12-14 alneb  feat(server): the library is watched; a change starts one scan after a quiet moment
| | * | 8e7be401 2026-12-14 alneb  fix(web): a found album's address is a page, not a missing file (the 404 on /found/album/…)
| |/ /  
| * | 40d34cc2 2026-12-14 alneb  docs: history
| * | 6ae604d7 2026-12-14 alneb  docs: history
| * |   cd3de61b 2026-12-14 alneb  Merge the desktop Flatpak: release.yml bundles the .deb into chorus-VERSION-x86_64.flatpak (GNOME 51 runtime, org.chorus.app)
| |\ \  
| | * | 66f37897 2026-12-14 alneb  (worktree-agent-a70610c84a2e0cab1) docs: history
| | * | 80e4146f 2026-12-14 alneb  feat(release): the desktop app as a Flatpak. Every release carries chorus-X.Y.Z-x86_64.flatpak, a single-file bundle of the same binary as the .deb, repackaged into GNOME 51 from Flathub (apps/chorus/flatpak: manifest org.chorus.app, launcher, AppStream metainfo, bundle.sh which CI and a desktop both run); network, display, GPU and sound only. DEPLOY says how to install it; APP §8 the prior art, the choice and what was checked; gaps G-400–G-405
| |/ /  
|/| |   
| * | 814bd3cf 2026-12-14 alneb  docs: history
| * | 8261564c 2026-12-14 alneb  fix(android): the release build keeps the Kotlin that Rust calls by name (R8 had deleted Native.nowPlaying, so on the phone the playback service never started: no player in the notifications, dead Bluetooth buttons, music stopped in the background), and the page sits between the status bar, the navigation bar and the keyboard instead of under them
| |/  
| * bec8cbdc 2026-12-14 alneb  docs: history
| *   9fe3011f 2026-12-14 alneb  Merge the gaps work: the OIDC admin group follows the IdP's groups at every login (userinfo behind Authelia); ListenBrainz suggestions no longer fail on a large answer
| |\  
| | * 65584bb7 2026-12-14 alneb  (worktree-agent-a5bf955cc0012508f) style(suggestions): the quiet ListenBrainz note ends in a semicolon, as clippy's pedantic gate asks
| | *   6e826195 2026-12-14 alneb  Merge branch 'main' into worktree-agent-a5bf955cc0012508f
| | |\  
| | * | 7b136491 2026-12-14 alneb  fix(oidc): a member of the admin group is admin at every login, also behind Authelia 4.39 where the groups come only from userinfo; a login where the IdP names no groups (userinfo down or silent, a TUI device-flow login) leaves the role as it is instead of demoting the admin; the rule is written in AUTH.md, and the TUI's device-flow login that can't ask userinfo is G-369
| | * | 5f883569 2026-12-14 alneb  fix(suggestions): a big artist's best-known songs are read from the first rows of ListenBrainz's answer instead of refused at 4 MiB; one artist that fails no longer costs the person their songs to try; a ListenBrainz outage is noted quietly and retried, warned about only after half a day; an answer that is not ListenBrainz's JSON says what came (status, content type, size, first characters)
| * | | a97b81e6 2026-12-14 alneb  docs: history
| * | |   807c821c 2026-12-14 alneb  Merge the catalogue work: every listen, like and playlist song says which song it is; guesses kept with a ?; a Loved songs page
| |\ \ \  
| | * | | ff102b02 2026-12-14 alneb  (worktree-agent-aa7f08d1f6c70f063) docs: one catalogue — steps 2–5 built (rows say their song, guesses kept, Loved songs, looked up on view), what the UI work asked of the data model and where it stands, what is left ranked (G-369–G-378)
| | * | | 6179cc2f 2026-12-14 alneb  feat: a Loved songs page in the library lists every song you loved, owned or streamed, with Play, Shuffle and "Owned only"; songs loved by name only that no service has been matched to are listed under it
| | * | | d90284a9 2026-12-14 alneb  feat: History shows every listen as a song (cover, album and artist links, plays at once), a best guess with a "?" that opens what else it could be; a playlist song nobody is sure of plays its best guess in its own place in the list, and songs on screen never looked up are looked up while you look
| | * | |   51776362 2026-12-14 alneb  Merge branch 'main' into worktree-agent-aa7f08d1f6c70f063
| | |\ \ \  
| | | | |/  
| | | |/|   
| | * | | eceebcac 2026-12-14 alneb  feat: every listen, like and playlist song says which song it is (a song with cover, album and artist, the best guess, or not known yet), and an unsure lookup keeps its best guess instead of forgetting it
| | * | | 8c3fea2f 2026-12-14 alneb  docs: one catalogue — where owned and streamed music still differ (every page and the API behind it), what other systems do, the model to reach (every row that names a song says which song it is: sure, a kept guess, or not known yet) and the plan
| | | |/  
| | |/|   
| * | | 2b3ed4ac 2026-12-14 alneb  docs: history
| * | | 035ccbdb 2026-12-14 alneb  fix(android): the phone shows chorus's own icons: build.sh copies the generated icons into the Android project on every build (tauri android init copies them only once), and the notification and status bar use a white chorus glyph instead of Android's play icon
| | |/  
| |/|   
| * | b8bf0cdf 2026-12-14 alneb  docs: history
| * | f6ee0324 2026-12-14 alneb  feat: chorus has its icon — three voices rising into one note — in the desktop app, on Android (an adaptive icon on deep purple), in the browser tab and on a phone's home screen; one master SVG, and docs/scripts/icons.sh makes every size
| * | 346ba67a 2026-12-14 alneb  docs: history
| * |   296225ea 2026-12-14 alneb  (worktree-agent-aa972345e88068a74) Merge main into worktree-agent-aa972345e88068a74
| |\ \  
| |/ /  
|/| |   
* | | 89f49bca 2026-12-14 alneb  docs: history
* | | cfd18abb 2026-12-14 alneb  feat(release): a tag vX.Y.Z publishes a GitHub release with chorusd and the terminal client for Linux (x86_64, aarch64 when it builds), the desktop app as .deb, .rpm and .AppImage, and the signed APK, all at the tag's version, with SHA256SUMS and the tag's message as the text; a run by hand builds everything without publishing. The README says what chorus is now: one catalogue of owned and streamed music, discovery, history, the apps
| |/  
|/|   
| * 8517a8b5 2026-12-14 alneb  feat: a listen's right click and “…” give the same menu: a linked listen has its song's full menu and Delete; a listen known only by its words can be played (looked up, best guess confirmed with “It’s right”), linked or deleted from it
| * 185760a8 2026-12-14 alneb  feat: one menu for each kind of thing, the same from the “…”, a right click, a long press and the menu key; every song row has the full song menu; album cards get a “…” and the album's own menu; artists, playlists in the side bar, the queue and the playing song get theirs; songs can be picked with Ctrl and Shift (Ctrl+A for all) and acted on together; arrows, Enter and Delete work in song lists; songs can be dragged onto a playlist in the side bar or onto the queue
|/  
* e623994c 2026-12-14 alneb  docs: history
* cf7d680c 2026-12-14 alneb  feat: playlist songs keep the dates their file gives, and lists sort by last song added or when the list was made; History marks a listen a scrobble service has not taken yet and shows what plays now; an administrator enters the installation's Last.fm API account in Settings (sealed, in use at once); artist and search pages show one card per thing, owned or streamed, with an "Owned only" filter; a playlist song nobody is sure about plays the best guess, with the alternatives behind a "?"; CI signs the APK with the one release key
* 9bdbc073 2026-12-14 alneb  docs: history
* 4e1b0d27 2026-12-14 alneb  feat: one catalogue — listened songs the library lacks are found at the providers (in the background, and when clicked); the song page lists every version the services have; one album page with the songs that are missing, played and downloaded with the rest; artists by name open one page; names and lyrics in other scripts show their Latin reading, and search finds them by it
* 9252e3f6 2026-12-14 alneb  docs: history
* b1035422 2026-12-14 alneb  fix(web): lyrics already shown open instantly (kept per recording for the tab)
* a325c6f8 2026-12-14 alneb  docs: history
* 114b67ce 2026-12-14 alneb  fix(extract): the memory cap measures PSS, not summed RSS (each deno's shared libraries were counted again: 332 MiB RSS was 62 MiB PSS)
* 6505c1f7 2026-12-14 alneb  docs: history
* 7d8d08a3 2026-12-14 alneb  fix: the server's first night — Settings in tabs with an account menu and a signed-out page; apps sign out (their key revoked); playlist search and a folder/flat switch; playlist songs not in the library get their streams looked up in the background; the extractor's memory restart retries its requests (cap 1.5 GiB) instead of pausing YouTube Music; album songs keep the album's cover; round artist pictures; Firefox swipe back/forward; Last.fm API key from a file
* 0341df18 2026-12-13 alneb  docs: history
* f0d81604 2026-12-13 alneb  fix(oidc): an ID token without the username or groups is completed from the IdP's userinfo endpoint (Authelia 4.39+ leaves them out; the first real login was refused for it)
* 93d61767 2026-12-13 alneb  docs: history
* 3d62e9e9 2026-12-13 alneb  fix(image): ship requirements-deps.txt beside the extractor so its self-updates work; the no-sandbox warning says why (forced, or nothing usable)
* 4750562e 2026-12-13 alneb  docs: history
* 26924c49 2026-12-13 alneb  feat: like every song of a playlist at once, and download a whole album in one step
| * f2498f9d 2026-12-14 alneb  (metadata-wip) wip(metadata): library operations and tag writing, unfinished and uncompiled (saved from the chorus-metadata worktree before it was removed, 2026-12-14)
| | * 1e1c9489 2026-12-13 dependabot[bot]  (origin/dependabot/cargo/cargo-693f8e1b90) build(deps): bump the cargo group across 1 directory with 3 updates
| |/  
|/|   
* | 4cfa9f03 2026-12-13 alneb  docs: history
* | 60245ef0 2026-12-13 alneb  feat: the Server page reworked (an overview with problems, then tabs) and Tidy up inbox-first; the apps keep recent music offline by default
* | f55c1d47 2026-12-13 alneb  docs: history
* | 2e1c4ca7 2026-12-13 alneb  refactor: pay back the debt the last commits raised (CI's docs gate failed on it); three exemptions fewer than before
* | 87d50108 2026-12-13 alneb  docs: history
* | 747f8762 2026-12-13 alneb  feat: a device may manage the server when granted (at sign-in, or from a browser), the apps show the Server page then
* | eb81b9f6 2026-12-13 alneb  docs: history
* | df4c8728 2026-12-13 alneb  fix(auth): chorus starts and serves while the identity provider is down; the IdP is found at first use and retried in the background
* | a64787e2 2026-12-13 alneb  docs: history
* | 40a883fb 2026-12-13 alneb  feat(app): chorus as a Tauri app for Linux and Android (docs/design/APP.md)
* | dbea9042 2026-12-13 alneb  feat(web): the app's side of the page: the connect screen, a player driving the core, offline keep and settings
* | 7c9c9cd2 2026-12-13 alneb  feat(client-core): every way an app signs in (password, IdP code, pairing, a pasted device key), a login page in front told apart; the bridge's raw requests, pushes and offline answers
* | d7ef65ad 2026-12-13 alneb  docs: history
* | d13361da 2026-12-13 alneb  feat(client-core): a login gate's header on every request (API, socket, streams, login); chorus login --gate
* | 09f79ea5 2026-12-13 alneb  docs: history
* | de95e849 2026-12-13 alneb  fix: a catalogue that can't be opened leaves the server running, with a warning; readings measured and kept off
* | 434deb7e 2026-12-13 alneb  docs: history
* | be4d6891 2026-12-13 alneb  build: the image on Debian 13 (ffmpeg 7.1, Python 3.13); loudness works with ffmpeg 5.1 too
* | 5022aa1f 2026-12-13 alneb  docs: history
* | 66066dff 2026-12-13 alneb  fix: the extractor's sandbox tries bwrap once; inside a container it can't mount /proc, so the container is the sandbox
| | * cd82fd5f 2026-12-13 alneb  (origin/work/image) snapshot: image on Debian 13, loudness on ffmpeg 5.1, sandbox in containers
| |/  
|/|   
* | 01cff9fd 2026-12-13 alneb  docs: history
* | afe2e029 2026-12-13 alneb  docs: shared songs measured on the real catalogue
* | 4b9058dd 2026-12-13 alneb  feat: artists who share songs in the catalogue, a third voice of the suggestions [G-181 part]
* | 64c6872c 2026-12-13 alneb  docs: the blend as built; the API description by hand
* | 5a4ba9c8 2026-12-13 alneb  feat: albums and songs to try on the Discover home [G-183, G-314]
* | b6ef8108 2026-12-13 alneb  feat: albums and songs to try are prepared daily
* | 3ae6ccdc 2026-12-13 alneb  feat(domain): one list from what several sources propose, by rank
* | 7ddae70d 2026-12-13 alneb  fix: a downloaded file is read by its contents, not its unfinished name
* | 9dc8b3b0 2026-12-13 alneb  chore: generated files
* | aa40ec91 2026-12-13 alneb  fix(tui): the switches read the settings
* | 81694a03 2026-12-13 alneb  feat: ListenBrainz's weekly playlists, and a love that downloads, both per person [G-180 part, G-168]
* | 0c3fcda4 2026-12-13 alneb  fix(web): the quality menu opens at its button
* | 9a35f34a 2026-12-13 alneb  feat(web): a device's own sound quality [G-205]
* | 00e76a98 2026-12-13 alneb  feat: streamed songs are kept on the server, and can be owned as files [G-167, G-168 part, G-175 part]
* | 73554059 2026-12-13 alneb  fix: an artist nobody lists yet shows a provider's page of them; clippy; the saved filter in the story test
* | 2f6331f8 2026-12-13 alneb  feat: browse by year and by composer [G-120, G-119]
* | 23782ee5 2026-12-13 alneb  fix: a saved album keeps its cover and its order; search keeps its words in the address
* | 13adbd6a 2026-12-13 alneb  feat(web): whole albums and artists, saving, a Saved filter, Discover's suggestions [G-366, G-187, G-314]
* | 84aead19 2026-12-13 alneb  fix: clippy, tests for owned, and songs nothing plays stay out of the queue
* | a302ed1a 2026-12-13 alneb  feat: a saved album's songs are looked for in the background; hidden songs stay off album pages [G-366]
* | f50a61b2 2026-12-13 alneb  fix(services): an artist's full page lists one edition per album; sqlx-prepare reports every crate's errors
* | 1cbfe408 2026-12-13 alneb  wip save
* | 33cad97f 2026-12-13 alneb  refactor(store): releases settle in their own step
* | 245664f7 2026-12-13 alneb  feat!: hidden is only what a person hid; owned says a file is here [G-363, G-310]
* | 170f263e 2026-12-13 alneb  fix(tests): a bare payload is put as one; format
* | 103b9186 2026-12-13 alneb  fix(providers): Bandcamp pictures by the art's number, at the size wanted
* | 24615a47 2026-12-13 alneb  fix: a query says whether it is partial
* | 1d0b6435 2026-12-13 alneb  feat: Discover from every service, whole albums and artists, saving [G-366, G-181, G-183, G-314 part]
* | 09df0aaf 2026-12-13 alneb  docs: the Last.fm installation key exists
* | abbc9712 2026-12-13 alneb  docs: history
* | 41fab3d8 2026-12-13 alneb  feat: covers on search rows before they play; an undated album shows its first year
* | 35d9bb03 2026-12-13 alneb  docs: history
* | 3fa7ced2 2026-12-13 alneb  feat(web): statistics, scrobbling, genres, tidying up, server administration [G-050, G-200, G-204, G-206, G-131, G-086 part, G-203 part, G-205 part, G-305 part, G-092 part]
* | 1ff75b39 2026-12-13 alneb  fix(scrobble): a web page with status 200 is not a delivered listen
* | aa385629 2026-12-13 alneb  docs: history
* | f7158d4f 2026-12-13 alneb  feat(web): marks, song pages, editions, playlist sharing and folders, settings [G-155, G-202, G-200 part, G-203 part, G-205 part]
* | 191b2b27 2026-12-13 alneb  docs: history
* | 4b422dfb 2026-12-13 alneb  feat: recently and most played albums and songs, shown on the web's Home [G-116 part]
* | 18813de0 2026-12-13 alneb  docs: history
* | dc3be8ae 2026-12-13 alneb  test(phone): a Tauri app that plays through the core behind a foreground service [G-341]
* | 4aafc305 2026-12-13 alneb  feat(web): make and change playlists, rate songs
* | 0437ac08 2026-12-13 alneb  docs: history
* | 71a388b2 2026-12-13 alneb  feat(web): the shared rules in TypeScript, sorting on playlists, compressed files
* | 031146af 2026-12-12 alneb  docs: history
* | c8668fde 2026-12-12 alneb  feat(web): the web UI: library, player, queue, lyrics, history, command palette
* |   d0b6f546 2026-12-12 alneb  merge: metadata sources (genres, covers, artist information, fingerprints), and the server's side of the web UI
|\ \  
| * | d9cbc718 2026-12-12 alneb  feat(metadata): ask AcoustID what a song sounds like; fingerprints documented [G-017, G-195 done] (not compiled yet)
| * | 04c92059 2026-12-12 alneb  feat(scanner): audio checksums and fingerprints in the background, moved files keep their rows [G-195, G-017 part] (not compiled yet)
| * | 446afdbd 2026-12-12 alneb  feat(metadata): covers, portraits, artist and album information [G-102 done, G-247 part] (not compiled yet)
| * | de7cc52d 2026-12-12 alneb  feat(metadata): genres end to end [G-245 done, G-057 part] (not compiled yet)
* | | ce4e425d 2026-12-12 alneb  docs: history
* | | b1779dda 2026-12-12 alneb  docs: one UI for browser, desktop and phone, with the mockups so far [G-337–G-344]
* | | 3dbc0ae1 2026-12-12 alneb  feat: offline files, the sound chain, sorting, song details and streams for unmatched playlist songs
* | | f8ba6ca7 2026-12-12 alneb  fix(client-core): the song shown is the song heard after a shuffle the server orders otherwise
|/ /  
* | 06897fe1 2026-12-12 alneb  docs: history
* | 2ed4cbd6 2026-12-12 alneb  feat(tui): mark several rows and act on all of them [G-091 part]
* | 42dd280d 2026-12-12 alneb  docs: history
* | a9b4e4bc 2026-12-12 alneb  feat(tui,client-core): the general copy preference in Settings [G-212 done]
* | edc236d5 2026-12-12 alneb  docs: history
* | fb24630f 2026-12-12 alneb  feat(tui,client-core): pin a copy on its own edition [G-212 part]
* | 53b73f36 2026-12-12 alneb  docs: history
* | 2e4e4e2d 2026-12-12 alneb  feat(domain,server): chorusd shuffle-metrics [G-156 done]
* | c508dcc6 2026-12-12 alneb  docs: history
* | b0f4a79b 2026-12-12 alneb  feat(client-core): unconfirmed queue edits survive a restart [G-009 done]
* | 94c4206a 2026-12-12 alneb  docs: history
* | 895f9d53 2026-12-12 alneb  feat(domain,store): recency and play-through in the shuffle weights [G-152 part]
* | b068fb0c 2026-12-12 alneb  docs: history
* | d9e0fb91 2026-12-12 alneb  feat(client-core): the player moves on with the queue's Advance [G-151 done]
* | 8bfd2d6a 2026-12-12 alneb  docs: history
* | 0f603f6b 2026-12-12 alneb  feat(tui,client-core): the Queue view in sections [G-154 done]
* | 488f4e46 2026-12-12 alneb  docs: history
* |   91984503 2026-12-12 alneb  Merge the discovery lane into main (40 commits: B1–B3, SponsorBlock, the stream matcher)
|\ \  
| * | 25882ff2 2026-12-12 alneb  docs: history
| * | ce7f6f55 2026-12-12 alneb  feat(discovery): hits play, are kept and go in playlist files; skips in the player [G-165, G-166, G-178, G-256, G-007 part]
| * | 40e562e6 2026-12-12 alneb  docs: history
| * | e41965eb 2026-12-12 alneb  feat(discovery): SponsorBlock skips, server half, in chorus-providers::stream [G-256]
| * | 877cbeac 2026-12-11 alneb  docs: history
| * | 7e019808 2026-12-11 alneb  feat(discovery): the owner's three answers, soundtrack wrappers, the metadata ports [G-170]
| * | 93e5c767 2026-12-11 alneb  docs: history
| * |   60d91207 2026-12-11 alneb  Merge main into discovery (68 commits: G-215 scrobble accounts popup, G-244, G-246 random mixes, TUI song page, measurement scripts)
| |\ \  
| * | | e798931f 2026-12-11 alneb  docs: history
| * | | 043bc637 2026-12-11 alneb  feat(eval): search_eval profiles (stream/own), alias book, video-sourced labels, sure-and-right; docs: owner feedback on the misses recorded (research/19, DISCOVERY §10, REFACTOR-discovery-speed, G-170)
| * | | 7b68e48b 2026-12-11 alneb  docs: history
| * | | d40a56f5 2026-12-11 alneb  feat(domain): stream_match — MatchProfile {Stream, Own} with length tolerance max(3 s, 1 %) / max(6 s, 2.5 %); one Aliases evidence book (same artist / band member, any source); album weak evidence only; tests; eval: nearest-length dump, alias gathering script
| * | | da1beea0 2026-12-11 alneb  docs: history
| * | | 4b4b7722 2026-12-11 alneb  feat(discover): B2 — SoundCloud (its search API via yt-dlp's extractor, DRM/preview rows dropped, HLS resolve via resolve_item) and Bandcamp (native search, album pages and MP3 resolve from data-tralbum, yt-dlp fallback); Bandcamp album/artist refs; canary SoundCloud probe; breaker isolation test; provider_smoke; REFACTOR-discovery-b2
| * | | e345ffdf 2026-12-11 alneb  docs: history
| * | | cfba0bea 2026-12-11 alneb  feat(discover): the owner's answers — deno first with QuickJS fallback (deno shipped in the image); a fan upload is sure only on the strict match (exact title/artist, length within 3 s) and is marked fan_upload; tests
| * | | 169cd649 2026-12-11 alneb  docs: history
| * | | 1fac4bbb 2026-12-11 alneb  docs(index): REFACTOR-discovery-speed
| * | | 71c3e21d 2026-12-11 alneb  docs: history
| * | | 61fc8479 2026-12-11 alneb  feat(domain): stream_match — the stream matcher (G-170 partial) measured on 500 of the owner's songs: top-1 92.2 %, 99.8 % where YouTube Music has the song, 0 confident-wrong; search_capture/search_eval tools, sample script; DISCOVERY §10 target > 95 %; REFACTOR-discovery-speed
| * | | 971674a3 2026-12-11 alneb  docs: history
| * | | 4b7b1d91 2026-12-11 alneb  feat(discover): speed — native InnerTube search first (sidecar fallback), URL cache + in-flight dedup, pre-resolve of the top hit, boot warm-up, DNS cache; stream_bench; research/19 (Rust vs Python, wrappers and JS engines measured)
| * | | 02314ec9 2026-12-11 alneb  docs: history
| * | | 9349e7ab 2026-12-11 alneb  wip(discover speed): native YouTube Music search client (stream::innertube: the InnerTube search POST from Rust, rows parsed by shape, gzip), play counts carried as a popularity hint (sidecar + native), recorded fixtures (session 014)
| * | | c7f6d34a 2026-12-11 alneb  docs: history
| * | | dab2d5a7 2026-12-11 alneb  feat(discover): the owner's answers to B1 — extractor update state in the database (extractor_env, extractor_hold, extractor_step behind a StateStore port; chorusd extract works without a server; update.json gone); RecordingVersion gains Cover and Unknown; extractor alerts (new: broken) for every user; the image ships qjs, python3, bwrap, uv and a hash-pinned baseline extractor env (session 014)
| * | | 4f44c14c 2026-12-11 alneb  docs: history
| * | | d11874bd 2026-12-11 alneb  wip(discover B1): client-core test server — the admin-session mapping and the session itself as helpers (too_many_lines)
| * | | af3b6940 2026-12-11 alneb  wip(discover B1): debt paid back — the sidecar sends whole kbps and milliseconds (no float casts, two clippy allows gone); client-core admin_extractor/set_extractor_hold/check_extractor; the layers sweep also runs as an admin browser session so admin routes' 2xx bodies decode (layer exemptions 60 → 55)
| * | | ffbce599 2026-12-11 alneb  docs(discover B1): REFACTOR-discovery-b1.md (as built, findings, open questions), DISCOVERY.md B1 as-built notes, GAPS (G-160/G-189 done; G-161/G-162/G-186 partial with what is left), CREDITS (sidecar libraries, uv, bubblewrap, the coldstore ytm_helper port), ARCHITECTURE crate map, INDEX
| * | | 9be95f61 2026-12-11 alneb  docs: history
| * | | e51f9828 2026-12-11 alneb  wip(discover B1): YouTube URLs answer 403 until 'available_at' (yt-dlp sleeps for it): the sidecar returns it, Resolved carries it, the canary waits before its ranged GET; the canary shares the live cache and logs a per-probe summary with excused probes marked (found by a real update run)
| * | | 9004b39e 2026-12-11 alneb  docs: history
| * | | da56c44f 2026-12-11 alneb  wip(discover B1): extractor updates wired (G-161/G-189): chorusd serve runs the updater's background task (daily check, early on Broken, watch, follows an outside swap; --extract-updates/--extract-index/--extract-uv), chorusd extract status|hold|release|update, GET /api/admin/extractor + POST hold/check (admin, OpenAPI), extractor-update alerts for admins in /api/alerts, UpdateStage wire enum; parity/capability rows
| * | | 4afdda01 2026-12-11 alneb  docs: history
| * | | ae01e189 2026-12-11 alneb  wip(discover B1): extractor updater (G-161): PyPI newest + SHA-256-verified wheels (no digest = failure), uv venv per version set with hash-pinned deps, canary in a second sidecar (YTM search, YouTube Opus resolve + ranged GET, degrading warnings; a probe failing on the old set too is excused), atomic current/previous swap with drained relaunch, 30-min watch rolling back on Broken or 2x rates, failed-set memory, prune, hold; fake-PyPI tests
| * | | ec3c018e 2026-12-11 alneb  docs: history
| * | | eef2f546 2026-12-11 alneb  wip(discover B1): search surfaces (G-162): services discover::search (per-provider deadline, late answers fill a 10-min cache), GET /api/discover/search + /api/discover/providers (OpenAPI), chorus-wire DTOs, client-core discover_search/discover_providers + discover::search rows, TUI Discover view on key 5 (type, Enter, rows with source badge, kind, version, duration; a late provider is asked again once); chorusd --extract-* flags start the sidecar under bwrap; canned provider for tests; CAPABILITIES/CLIENT-CORE rows
| * | | a12e69d0 2026-12-11 alneb  wip(discover B1): chorus-domain stream types (ProviderId, StreamRef + validated ids, RemoteRef, ExtractorHealth, warning classes); chorus-providers extract supervisor (bwrap/systemd-run sandbox, deadlines, hang/crash restart with backoff, RSS memory cap, health) and StreamProvider with YouTube Music + YouTube adapters behind breaker + rate bucket; fake-extractor tests
| * | | 93424c2f 2026-12-11 alneb  wip(discover B1): chorus-extract sidecar — JSON-lines protocol (search/resolve/album/artist/watch/health/version), one ydl_options(), warnings as data, uv lockfile, offline tests
* | | | 73593bfe 2026-12-12 alneb  docs: history
* | | | c5be1545 2026-12-12 alneb  feat(tui,client-core): a source's record and the sources' status in the TUI [G-304 done]
* | | | 90a1112f 2026-12-12 alneb  docs: history
* | | | 931ed93c 2026-12-12 alneb  feat(subsonic,store): the play queue over Subsonic, with OpenSubsonic indexBasedQueue [G-153]
* | | | 499d5426 2026-12-12 alneb  docs: history
* | | | d855ef70 2026-12-12 alneb  feat(tui,client-core): match an unmatched playlist entry in the TUI [G-133 part 5]
* | | | 29a49694 2026-12-12 alneb  docs: history
* | | | b10052db 2026-12-12 alneb  feat(tui,client-core): playlist sharing in the TUI: members, roles, hand-over [G-133 part 4]
* | | | 49db9dbc 2026-12-12 alneb  docs: history
* | | | 036ba5df 2026-12-12 alneb  feat(tui,client-core): playlist history and undo in the TUI [G-133 part 3]
* | | | 94206003 2026-12-12 alneb  docs: history
* | | | 138268ac 2026-12-12 alneb  feat(tui): playlist editing, part 2: rename, save a copy, delete [G-133]
* | | | d968c964 2026-12-12 alneb  docs: history
* | | | b286be81 2026-12-12 alneb  feat(tui,client-core): playlist editing, part 1: add, new playlist, move, remove [G-133]
* | | | 6a466c7e 2026-12-12 alneb  docs: history
* | | | f70cb97b 2026-12-12 alneb  feat(tui,client-core): the Listens popup: history, unlinked texts, doubtful links [G-086 TUI part]
* | | | 778237c8 2026-12-12 alneb  docs: history
* | | | d141c0e8 2026-12-12 alneb  feat(tui,client-core): the Journal: my changes, library history, review inbox [G-132]
* | | | 3f48874c 2026-12-12 alneb  docs: history
* | | | 9d6054d9 2026-12-12 alneb  feat(tui,client-core): play one chosen copy, this once [G-213]
* | | | 184c18f6 2026-12-12 alneb  docs: history
* | | |   5d3adab6 2026-12-12 alneb  merge: metadata lane (MD1.1–MD1.9: claims, consensus, MusicBrainz and catalogue sources, sources API, TUI Sources popup, use-a-claim, metadata report)
|\ \ \ \  
| * | | | c27c481d 2026-12-12 alneb  docs: history
| * | | | 78dde845 2026-12-12 alneb  feat(metadata): "use this value": a source's claim becomes the field's manual edit [G-303 done]
| * | | | 4cfe9b92 2026-12-12 alneb  docs: history
| * | | | ccf95e8f 2026-12-12 alneb  feat(scripts): metadata-report.py: coverage, disagreements, decisions, lifted links, holdout audit [G-308 part, MD1.9]
| * | | | 385033c2 2026-12-12 alneb  docs: history
| * | | | e1daa8f3 2026-12-12 alneb  feat(tui): the Sources popup: where values came from, unlink, ask MusicBrainz, link [G-304 part, MD1.8c]
| * | | | 4acdf8eb 2026-12-12 alneb  docs: history
| * | | | 9427ea9d 2026-12-12 alneb  feat(metadata): a source's record and the on-demand lookup over the API [G-303 part, MD1.8b]
| * | | | b3af3b99 2026-12-12 alneb  docs: history
| * | | | 34f83a48 2026-12-12 alneb  feat(metadata): the sources explorer's routes, wire and client calls [G-303 part, MD1.8a]
| * | | | 4c23b873 2026-12-12 alneb  docs: history
| * | | | 3765f8dc 2026-12-12 alneb  feat(metadata): sources crate, MusicBrainz and catalogue sources, release matching, catalogue links [G-302, G-235 part, G-173 part, MD1.4–MD1.7]
| * | | |   c9581536 2026-12-12 alneb  Merge branch 'main' into metadata
| |\ \ \ \  
| * | | | | 3e5d8a9b 2026-12-12 alneb  feat(store): claims per source and consensus on commit [G-302, MD1.4 part]
| * | | | | 0fe02621 2026-12-11 alneb  feat(metadata): one fixture for every normal form, the Python ports checked in the docs gate [G-301, MD1.3]
| * | | | | 7796a13c 2026-12-11 alneb  docs: history
| * | | | | 6f50d26a 2026-12-11 alneb  feat(metadata): the chorus-metadata crate, rules only [G-300, MD1.2]
| * | | | | 392a2647 2026-12-11 alneb  docs: history
| * | | | |   9584a713 2026-12-11 alneb  merge: catalogue into metadata (MD1.1, owner session 016)
| |\ \ \ \ \  
| | * | | | | eeb25f68 2026-12-11 alneb  docs: history
| | * | | | | d0f33b85 2026-12-11 alneb  docs(catalogue): final files verified and benched — ≥ 10 5.20 GB, ≥ 1 18.80 GB (47.4M tracks, 2.19M rescued, extras merged), coverage 97.2 / 99.2 %, artist-first text search warm p95 0.73 / 2.4 ms; staging and schema-1 files deleted
| | * | | | | ca1fd530 2026-12-11 alneb  docs: history
| | * | | | | 8cdcd64b 2026-12-11 alneb  docs(research/17): schema 2 measured — ≥ 10 3.65 GB (−14 %), ≥ 1 13.24 GB with 2.19M rescued tracks; the rescue's extras round
| | * | | | | db8c4e04 2026-12-11 alneb  docs(research/17): the extras measured; the library songs ≥ 1 missed and why; the rescue as built (68 of 805 parts by footer stats, 2,185,573 tracks); sections for schema 2 and fast search
| | * | | | | d6051277 2026-12-11 alneb  docs(catalogue): CATALOGUE.md — the file format (schema 2, encodings, merged extras, meta) and the search paths with measured latency, for the lookup layer; notes for the future metadata API (member credits, ISRC fallback)
| | * | | | | 480c1359 2026-12-11 alneb  feat(catalogue): catalogue-bench.py — seek and text-candidate latency on a schema-2 file; artist-first (name key → index) beats FTS bm25 by ~100× at equal recall
| | * | | | | 7d122cd8 2026-12-11 alneb  docs(discovery): §8 schema 2 encodings, merged extras, the rescue of new releases, the ISRC-mismatch text fallback (G-172)
| | * | | | | 8f74cee3 2026-12-11 alneb  feat(catalogue): rescue new popularity-0 releases by known artists (owner, 2026-12-11) — ranking parts chosen from Parquet footer stats, rescue_* stages fetch only the new tracks/albums/credits/artists/genres, an extras round covers what joined the tier after the extras were staged; rule kept in the staging config and meta; 3 tests
| | * | | | | 55ac2a8e 2026-12-11 alneb  feat(catalogue): text fallback for library songs whose ISRC the catalogue lacks — identity::best_match over RecordingFacts generic in the artist identity (name keys against the catalogue); the owner's remaster rule checked on the 25 real misses (King Crimson 1999 vs 2014 merge, Jethro Tull and Adriian go to review); catalogue-link-cases.py gathers the fixture
| | * | | | | f98f45f2 2026-12-11 alneb  docs: history
| | * | | | | 4697d832 2026-12-11 alneb  wip: catalogue schema 2 — compact encodings (Spotify ids as 16-byte blobs, ISRC base-36 integers, UPC/date integers, type/label/genre dictionaries, FTS without columnsize), verbatim fallback counted; extras merged into the tier's catalogue in one transaction; tests
| | * | | | | 41e58045 2026-12-11 alneb  docs: history
| | * | | | | 709b3d1f 2026-12-11 alneb  docs: G-172 done — GAPS/ROADMAP status, INDEX entry for research/17, CREDITS for the preparation's libraries, DISCOVERY §8 trailer
| | * | | | | 17ed7755 2026-12-11 alneb  docs: history
| | * | | | | 7e73925b 2026-12-11 alneb  wip: research/17 — both catalogue tiers measured on the home server (rows, sizes, times, library ISRC coverage 97.2 % / 98.8 %, lookup latency); DISCOVERY §8 updated to the built script
| | * | | | | e80fa527 2026-12-11 alneb  docs: history
| | * | | | | 855d57e8 2026-12-11 alneb  wip: catalogue-prepare.py --extras (owner: Spotify for metadata and discovery): audio features, track info + roles, artist–album edges, images as separate compact SQLite files per tier, cut from one download; tests on the miniature
| | * | | | | 791b3202 2026-12-11 alneb  docs: history
| | * | | | | 3b5aa5fb 2026-12-11 alneb  wip: catalogue-prepare.py (G-172): Spotify metadata → catalogue.db by tier, resumable per part; name-key fixture shared by a Rust and a Python test; miniature-dataset tests
| | | |/ / /  
| | |/| | |   
| * | | | | 07f7a5f1 2026-12-11 alneb  docs: history
| * | | | | 2bd1abc4 2026-12-11 alneb  docs(metadata): owner's answers to METADATA.md §17 — two crates (rules + sources), catalogue reader in MD1, C-day after both merges, all claims stored, values-only offline, badges, MB auto-link when sure, band members only via MB membership (others to review); Q14 open
| * | | | | 22708375 2026-12-11 alneb  docs: history
| * | | | | ce035fca 2026-12-11 alneb  docs(metadata): MD0 — design/METADATA.md: metadata as the brain every inflow passes through; inventory of normalisers, parsers, judges and source vocabularies on main, catalogue and discovery; chorus-metadata crate, per-field claims and consensus, one judge with a policy per purpose, the general lookup API, the two-way discovery contract, facade-first/move-last order, MD1–MD8 steps, prior art, 14 owner questions; G-300–G-308 registered, G-173 re-homed
| | |_|/ /  
| |/| | |   
* | | | | 4130ac53 2026-12-12 alneb  docs: history
* | | | | 8d8020b0 2026-12-12 alneb  fix(scripts): prune-targets matches cargo 1.100's fingerprint file names (freed 0 MiB before)
| |_|/ /  
|/| | |   
* | | | 191d9e0b 2026-12-12 alneb  docs: history
* | | | 87a86624 2026-12-12 alneb  feat: gaps + debt batch 1 [G-218, G-138, G-066, G-065, G-216, G-217, G-212 part, G-221, G-115]
* | | | b47bbd04 2026-12-11 alneb  docs: history
* | | | 42304105 2026-12-11 alneb  feat(tui): play a mix, listen imports, library filter and sort [G-259, G-158, G-226, G-118 part]
|/ / /  
* | | 35d85327 2026-12-11 alneb  docs: history
* | | f4a930f6 2026-12-11 alneb  feat: random mixes [G-246] — getRandomSongs and GET /api/library/random-tracks pick by the user's shuffler (shuffle::mix over Store::mix_candidates; the taste SQL shared with the queue's facts via taste_columns!/taste_at); genre is a clear error until G-057 (owner); the seed is answered and repeats a mix; client-core random_tracks (online-only); TUI/client play-a-mix registered as G-259
* | | 224379cd 2026-12-11 alneb  docs: history
* | | d1cb5014 2026-12-11 alneb  feat(subsonic): getAlbumList, search2 and search, the non-ID3 forms [G-244] — same reads as the ID3 handlers, albums as directories (isDir, parent = album artist); search (1.0) lists songs from any or artist+album+title; Method::kind() is the one exhaustive method list (access and lists_media derive from it), list methods nested in Listing
* | | 52e52a2e 2026-12-11 alneb  docs: history
* | | 121b4cda 2026-12-11 alneb  feat(tui): scrobble accounts popup [G-215] — Settings row opens it; Enter toggles or connects, r retries, x twice removes; ListenBrainz token box (masked, bracketed paste), Last.fm link with typed NotApproved (client-core finish_lastfm); format::plural shared; test_only_pub_fns 28 → 24
* | | ac6f4a43 2026-12-11 alneb  docs: history
* | | 6da38cb7 2026-12-11 alneb  feat(tui): About sections on artist and album pages (client-core's about facts, built but never drawn) [G-258]; one fact_line for every page
* | | be746e31 2026-12-11 alneb  docs: history
* | | 8317ffb2 2026-12-11 alneb  feat(tui): the song page [G-258] — I opens the selected (else playing) track's facts, credits, editions (Enter opens one) and every copy with its facts, from client-core details::song_page; complexity kept at 42 (song_rows/song_row, Page::selected_album/shown_edition)
* | | fb9d2d8a 2026-12-11 alneb  docs: history
* | | 78317e03 2026-12-11 alneb  docs(gaps): G-257 — Pano Scrobbler sends no player/service/URL (measured on the owner's 2026-12-11 export)
* | | 1c28104e 2026-12-11 alneb  docs: history
* | | 7521087b 2026-12-11 alneb  docs: owner's stream-matching decisions; G-257 listens keep where they were played (ListenBrainz origin_url)
* | | c34c574c 2026-12-11 alneb  docs: history
* | | 46ebc432 2026-12-11 alneb  docs: owner decisions (deno + QuickJS fallback, fan uploads with strict matching, catalogue ≥ 1 default, Subsonic chat/avatar won't); G-256 SponsorBlock
* | | 48e4b838 2026-12-11 alneb  docs: history
* | | e832c751 2026-12-11 alneb  feat(subsonic): tokenInfo [G-242] and getUser for the caller's own user [G-250]; main's Rust gate green again (rustfmt 1.100 reformat, details.rs format_push_string, views::settings split under 100 lines, the settings test's shuffle_algorithm default, fetch_recording_lyrics in the client-core sweep and offline plan); G-172 done with the catalogue branch's final numbers
* | | 15504e67 2026-12-11 alneb  docs: history
* | | a6d09cb5 2026-12-11 alneb  docs(research): 18 — missing features and API inventory: all 87 OpenSubsonic endpoints vs the dispatcher (26 built, 58 missing, 3 proposed won't), comparable servers; gaps G-242–G-255
* | | 261d0625 2026-12-11 alneb  docs: history
* | | 0494f756 2026-12-11 alneb  fix(scripts): debt.py --accept names the metrics it raises; bare --accept only adds new metrics (it had silently raised duplicate_blocks with a new metric)
* | | c8956ed8 2026-12-11 alneb  docs: history
* | | 88292dfb 2026-12-11 alneb  refactor(scripts): one report_cli in rustscan for unused/complexity (their copied main() was jscpd clone #77); duplicate_blocks baseline back to 76
* | | d2ed2c2d 2026-12-11 alneb  docs: history
* | | 9674e5ac 2026-12-11 alneb  feat(scripts): complexity.py [G-241] — cyclomatic complexity per Rust function (lizard's rules) → docs/COMPLEXITY.md; 42 of 3173 over 15, ratcheted
* | | a88f83b4 2026-12-11 alneb  docs: history
* | | f490b314 2026-12-11 alneb  feat(scripts): unused.py [G-240] — bare-pub Rust fns nothing names (6) or only tests call (28) → docs/UNUSED.md; both ratcheted in debt.py
* | | 5e39954e 2026-12-11 alneb  docs: history
* | | d364b243 2026-12-11 alneb  feat(scripts): gaps.py --check covers source code — a TODO/FIXME/XXX/HACK comment needs a registered G-id (none today; keeps it at zero)
* | | 6501b958 2026-12-11 alneb  docs: history
* | | 02aba8f5 2026-12-11 alneb  ci: run the docs gate stage (gap registry + debt ratchet) as its own job; rustscan.scan_file accepts files outside the repo (the cohesion self-test failed in a clean clone with no target/)
* | | 66cc8bf0 2026-12-11 alneb  docs: history
* | | 88bdd1e2 2026-12-11 alneb  feat(scripts): gapburn.py [G-239] — the gap registry over time from git (per-version chart, closing commit per gap, open ages) → docs/GAPS-BURNDOWN.md; gaps.py --check requires a done row to name its evidence
* | | 625828cf 2026-12-11 alneb  docs: history
* | | 3f3313b9 2026-12-11 alneb  feat(scripts): coupling.py [G-238] — change coupling (code-maat's degree, reimplemented) and commits × lines hotspots from git history → docs/COUPLING.md; 32 coupled pairs, 11 across crates
* | | 4f67c414 2026-12-11 alneb  docs: history
* | | 6ab6df92 2026-12-11 alneb  feat(scripts): duplicates.py [G-237] — jscpd 5.4.3 pinned in docs/scripts/jscpd; generated files (by header) and migrations skipped; 76 production clones ratcheted in debt.py (duplicate_blocks), both places in docs/DUPLICATES.md; the docs gate installs jscpd when missing
* | | 3dea6e57 2026-12-11 alneb  docs: history
* | | b7dd4c1f 2026-12-11 alneb  feat(scripts): cohesion.py [G-236] — function groups per file (shared calls, self fields, file types, SQL tables; LCOM4 components + Louvain communities tested against a shuffled null model); 9 split candidates, ratcheted in debt.py and gated by a self-test; docs/COHESION.md; LISTEN-MERGE's stale TODO fixed; session 015 log
* | | c6bd7d56 2026-12-11 alneb  docs: history
* | | 646b3898 2026-12-11 alneb  refactor(scripts): rustscan.py, the Rust scan shared by the measurement scripts; bodies end at their closing brace (a small lexer skips strings, chars, comments), line spans, file items; a #[cfg(test)] on one fn now marks it test
* | | 28641cfd 2026-12-11 alneb  docs: history
* | | 50a24527 2026-12-11 alneb  feat(scripts): layers.py: receivers named api are Api (the syncer, outbox, player paths); TUI reach 31 certain / 51 upper of 151
* | | 0f72c713 2026-12-11 alneb  docs: history
* | | 48d4297f 2026-12-11 alneb  feat(scripts): layers.py resolves calls by impl type, module path and known receivers (.api(), .reads()); TUI reach 12 certain / 51 upper of 151 ops; client-core fns reached 136 certain / 250 upper of 365
* | | 1c2a816c 2026-12-11 alneb  docs: history
* | | 33ba0e3e 2026-12-11 alneb  feat(client-core): details — facts about songs, editions, artists and copies (credits with sources, ids, provenance, file, dates); song_page; album/artist pages carry their facts; UnixMs::date/iso8601 shared with Subsonic; docs/scripts/layers.py measures API → client-core → TUI/web reach (owner, session 014)
* | | d11aa5b3 2026-12-11 alneb  docs: history
* | | 2dbe5ec2 2026-12-11 alneb  docs(roadmap): two lines — A main line (TUI first) by the main session, B discovery + metadata + clean and complete by agents (owner, session 014)
* | | 0e90d5ff 2026-12-11 alneb  docs: history
* | | 1850ab74 2026-12-11 alneb  feat(imports): listen-merge rule 8 — same play reported twice (overlapping starts, renamed at the same second, start- vs end-stamped double scrobbles); Spotify skips no longer steal scrobbles; generic examples in comments (session 014)
* | | 5d4a26bd 2026-12-11 alneb  docs: history
* | | 71b1e414 2026-12-11 alneb  feat(imports): listen-merge second-chance merges (end-stamped scrobbles, version suffixes), Spotify duplicate rows, merges.txt for review; spotify-playlists-to-jspf.py converts every Spotify playlist export (Exportify, account data, SpotMyBackup) to JSPF (session 014)
* | | b909ccc7 2026-12-11 alneb  docs: history
* | | f9a76d6e 2026-12-11 alneb  feat(imports): listen-merge.py merges ListenBrainz + Last.fm CSV + Spotify extended history into one LB-format import zip; LISTEN-MERGE.md documents every export format met and the dedup rules (session 014)
* | | 33fb36d8 2026-12-11 alneb  docs: history
* | | 1587e9ab 2026-12-11 alneb  feat(lyrics): on-demand LRCLIB lookup done (G-220): services test for lookup_now (asks once, answers stand, transient failures store nothing); LYRICS.md §8 as built; capability row; G-220 done
* | | 00013c99 2026-12-11 alneb  test(store): name the new lyrics-candidate test files (G-220)
* | | ada81dbd 2026-12-11 alneb  wip(lyrics): Background::start takes the shared LRCLIB client and period (clippy)
* | | 7b4d03e8 2026-12-11 alneb  wip(lyrics): client-core LyricsStore asks the server to look a song up now when it has nothing synced, once per song per session (G-220); OpenAPI + web types for the fetch route
* | | 3fc98022 2026-12-11 alneb  wip(lyrics): on-demand LRCLIB lookup (G-220): POST /api/library/recordings/{id}/lyrics/fetch through an API port sharing the sweep's client; sweep gate now 'no synced version and no instrumental verdict' (plain-only songs asked after wordless ones); store lyrics_lookup reader — OpenAPI bless, client-core call, tests pending
* | | 39755064 2026-12-11 alneb  docs: history
* | | b02072e0 2026-12-11 alneb  feat(tui): Now view and help rework (G-222): the track named once (no caption, bar shows the queue place), Up next under the visualiser, bigger art, Settings as tab 6, help in purpose sections packed into columns; shuffle hints; docs for G-224
* | | 520049b4 2026-12-11 alneb  feat(shuffle): OpenAPI + web types for the shuffle_algorithm setting (G-224); tests green on domain, store, wire, client-core, tui
* | | 5b9f0c0c 2026-12-11 alneb  wip(shuffle): r toggles shuffle with the user's shuffler (new per-user setting shuffle_algorithm: domain, store, wire, API, client-core, TUI Settings row); g r shuffles the whole library (client-core playing::shuffle_all); Algorithm::cycle removed (G-224) — OpenAPI bless + web types pending
* | | cb76e41f 2026-12-11 alneb  docs: history
* | | d6e6a076 2026-12-11 alneb  docs: metadata as a parallel track (MD0–MD8, G-235 MusicBrainz matching of the owned library); roadmap tables regenerated
|/ /  
* | 9b860f76 2026-12-11 alneb  docs: history
* | f6c74322 2026-12-11 alneb  docs: the audit of all 13 sessions applied — session-013 decisions recorded (superseded entries marked), G-227–G-234 (Takeout import, Wrapped, organiser AI, slskd, web UI served, perf findings, real-client checks, Last.fm without Pro), stale gap statuses fixed, roadmap order: discovery in parallel, clean and complete after it
* | 9c2ac3cb 2026-12-11 alneb  docs: history
* | f92535fa 2026-12-11 alneb  docs: ROADMAP v6 — one order document from the history of every earlier roadmap; every open gap in exactly one stage; G-220–G-226 (owner's TUI feedback, server-held keys, core audit); old roadmap to plan-history
* | b5859ee5 2026-12-11 alneb  docs: history
* | 80cf2373 2026-12-11 alneb  fix(scan): plain .txt lyrics sidecars are read (stray .txt ignored); chorusd scan --root seeds the root and imports its playlist files, so a CLI-scanned library served without --scan has its playlists
* | 841efb89 2026-12-11 alneb  docs: history
* | 5c54df51 2026-12-11 alneb  docs: the owner's answers on the tag writer/renamer and discovery (portable names, ID3v2.4, chorus id in files, like_owns setting, strict matcher, LB opt-in, dial, retire-not-delete); G-219 Bandcamp purchases
| | * e8a5b2ee 2026-12-13 alneb  (backup/main-before-clean) docs: history
| | * 1b0c9840 2026-12-13 alneb  docs: shared songs measured on the real catalogue
| | * bd223ae3 2026-12-13 alneb  feat: artists who share songs in the catalogue, a third voice of the suggestions [G-181 part]
| | * 56243048 2026-12-13 alneb  docs: the blend as built; the API description by hand
| | * 5d49db9a 2026-12-13 alneb  feat: albums and songs to try on the Discover home [G-183, G-314]
| | * 13392d96 2026-12-13 alneb  feat: albums and songs to try are prepared daily
| | * 5d3cab9f 2026-12-13 alneb  feat(domain): one list from what several sources propose, by rank
| | * bbe4292e 2026-12-13 alneb  fix: a downloaded file is read by its contents, not its unfinished name
| | * 08027d0c 2026-12-13 alneb  chore: generated files
| | * 05676d7f 2026-12-13 alneb  fix(tui): the switches read the settings
| | * b988cb85 2026-12-13 alneb  feat: ListenBrainz's weekly playlists, and a love that downloads, both per person [G-180 part, G-168]
| | * 31ef1271 2026-12-13 alneb  fix(web): the quality menu opens at its button
| | * 13bf587d 2026-12-13 alneb  feat(web): a device's own sound quality [G-205]
| | * 35966523 2026-12-13 alneb  feat: streamed songs are kept on the server, and can be owned as files [G-167, G-168 part, G-175 part]
| | * ad5d1986 2026-12-13 alneb  fix: an artist nobody lists yet shows a provider's page of them; clippy; the saved filter in the story test
| | * 32d68db7 2026-12-13 alneb  feat: browse by year and by composer [G-120, G-119]
| | * c3183582 2026-12-13 alneb  fix: a saved album keeps its cover and its order; search keeps its words in the address
| | * fecd3afe 2026-12-13 alneb  feat(web): whole albums and artists, saving, a Saved filter, Discover's suggestions [G-366, G-187, G-314]
| | * ee355911 2026-12-13 alneb  fix: clippy, tests for owned, and songs nothing plays stay out of the queue
| | * 2b25e779 2026-12-13 alneb  feat: a saved album's songs are looked for in the background; hidden songs stay off album pages [G-366]
| | * 9f2e7e99 2026-12-13 alneb  fix(services): an artist's full page lists one edition per album; sqlx-prepare reports every crate's errors
| | * d9bcff07 2026-12-13 alneb  wip save
| | * 8469d133 2026-12-13 alneb  refactor(store): releases settle in their own step
| | * d920b632 2026-12-13 alneb  feat!: hidden is only what a person hid; owned says a file is here [G-363, G-310]
| | * 832b7ffb 2026-12-13 alneb  fix(tests): a bare payload is put as one; format
| | * 5ce7837e 2026-12-13 alneb  fix(providers): Bandcamp pictures by the art's number, at the size wanted
| | * 3a093f1c 2026-12-13 alneb  fix: a query says whether it is partial
| | * 2438f6cc 2026-12-13 alneb  feat: Discover from every service, whole albums and artists, saving [G-366, G-181, G-183, G-314 part]
| | * 27790645 2026-12-13 alneb  docs: the Last.fm installation key exists
| | * d62b2aa8 2026-12-13 alneb  docs: history
| | * 04e25054 2026-12-13 alneb  feat: covers on search rows before they play; an undated album shows its first year
| | * 63c11268 2026-12-13 alneb  docs: history
| | * 5f08d73f 2026-12-13 alneb  feat(web): statistics, scrobbling, genres, tidying up, server administration [G-050, G-200, G-204, G-206, G-131, G-086 part, G-203 part, G-205 part, G-305 part, G-092 part]
| | * 98a72755 2026-12-13 alneb  fix(scrobble): a web page with status 200 is not a delivered listen
| | | * e9a0430f 2026-12-13 alneb  docs: shared songs measured on the real catalogue
| | | * 55353a45 2026-12-13 alneb  feat: artists who share songs in the catalogue, a third voice of the suggestions [G-181 part]
| | | * ce1d437b 2026-12-13 alneb  docs: the blend as built; the API description by hand
| | | * 8bee959f 2026-12-13 alneb  feat: albums and songs to try on the Discover home [G-183, G-314]
| | | * 80ac9e22 2026-12-13 alneb  feat: albums and songs to try are prepared daily
| | | * 90554a49 2026-12-13 alneb  feat(domain): one list from what several sources propose, by rank
| | | * 8eb68834 2026-12-13 alneb  fix: a downloaded file is read by its contents, not its unfinished name
| | | * 0e9ba917 2026-12-13 alneb  chore: generated files
| | | * e70adfc3 2026-12-13 alneb  fix(tui): the switches read the settings
| | | * 7c58a4a6 2026-12-13 alneb  feat: ListenBrainz's weekly playlists, and a love that downloads, both per person [G-180 part, G-168]
| | | * a88abccf 2026-12-13 alneb  fix(web): the quality menu opens at its button
| | | * 6c9caea1 2026-12-13 alneb  feat(web): a device's own sound quality [G-205]
| | | * 36659521 2026-12-13 alneb  feat: streamed songs are kept on the server, and can be owned as files [G-167, G-168 part, G-175 part]
| | | * 744b60b7 2026-12-13 alneb  fix: an artist nobody lists yet shows a provider's page of them; clippy; the saved filter in the story test
| | | * 5d264585 2026-12-13 alneb  feat: browse by year and by composer [G-120, G-119]
| | | * 3938a93e 2026-12-13 alneb  fix: a saved album keeps its cover and its order; search keeps its words in the address
| | | * 932a7ab0 2026-12-13 alneb  feat(web): whole albums and artists, saving, a Saved filter, Discover's suggestions [G-366, G-187, G-314]
| | | * 18a4523b 2026-12-13 alneb  fix: clippy, tests for owned, and songs nothing plays stay out of the queue
| | | * e6246953 2026-12-13 alneb  feat: a saved album's songs are looked for in the background; hidden songs stay off album pages [G-366]
| | | * 5f5a9eb4 2026-12-13 alneb  fix(services): an artist's full page lists one edition per album; sqlx-prepare reports every crate's errors
| | | * c65b3b45 2026-12-13 alneb  wip save
| | | * 262a42b0 2026-12-13 alneb  refactor(store): releases settle in their own step
| | | * ec3d6a17 2026-12-13 alneb  feat!: hidden is only what a person hid; owned says a file is here [G-363, G-310]
| | | | * 883a1758 2026-12-13 alneb  (origin/work/blend) wip: shared songs and clippy fixes, round 2
| | | | * 14ff0fb9 2026-12-13 alneb  wip: the blend, round 1
| | | | | * 669c6b06 2026-12-13 alneb  (origin/work/owned) wip: downloads fixed, round 9
| | | | | * d9635f29 2026-12-13 alneb  Weekly playlists, round 8b
| | | | | * c213d594 2026-12-13 alneb  Weekly playlists, round 8
| | | | | * 33c5bcae 2026-12-13 alneb  Stream cache and downloads, round 7
| | | | | * ba322488 2026-12-13 alneb  Hidden and owned, years, composers, round 6
| | | | | * aabd7f2c 2026-12-13 alneb  Hidden and owned, years, composers, round 6
| | | | | * 41d70f4c 2026-12-13 alneb  Hidden and owned, round 5
| | | | | * 608514ee 2026-12-13 alneb  Hidden and owned, round 4
| | | | | * f643727a 2026-12-13 alneb  Hidden and owned, round 3
| | | | | * 610418ed 2026-12-13 alneb  Hidden and owned, round 2
| | | | | * 16081cfc 2026-12-13 alneb  Hidden and owned, round 1
| | | | |/  
| | | | | * 717df919 2026-12-13 alneb  chore: generated files
| | | | | * bedd6463 2026-12-13 alneb  fix(services): an artist's full page lists one edition per album; sqlx-prepare reports every crate's errors
| | | | |/  
| | | |/|   
| | | * | 112dc539 2026-12-13 alneb  fix(tests): a bare payload is put as one; format
| | | * | 7bad62a6 2026-12-13 alneb  fix(providers): Bandcamp pictures by the art's number, at the size wanted
| | | * | 4b17c3d6 2026-12-13 alneb  fix: a query says whether it is partial
| | | * |   2e3f8dda 2026-12-13 alneb  merge: discovery-unified onto main with covers
| | | |\ \  
| | | | * | e78f0195 2026-12-13 alneb  (discovery-unified) fix(client-core): an offer's badge is read before its album moves
| | | | * | c6f4b517 2026-12-13 alneb  feat(tui): albums and artists in full; fix(services): record_card borrows [G-366]
| | | | * | 31a6bede 2026-12-13 alneb  feat(matcher): other readings of a song help its names, never its version or length [G-170 part]
| | | | * | 8a6fdc1c 2026-12-13 alneb  feat: albums and artists in full, a song's stream on demand, one save [G-366]
| | | | * | 73321160 2026-12-13 alneb  feat(metadata): an album's tracks and an artist's albums, from the catalogue and MusicBrainz [G-173 part]
| | | | * | 9a442ab9 2026-12-13 alneb  refactor: the terminal's Discover screen in its own file; three copied blocks folded; web client types
| | | | * | ffb75417 2026-12-13 alneb  feat: artists' photos by name, only with an album of ours to tell namesakes apart [G-102]
| | | | * | 1d78a8d6 2026-12-13 alneb  docs(api): a malformed artist id in 'not interested' answers 422, as the server does
| | | | * | e8fac839 2026-12-13 alneb  feat: a Discover home from related artists and what a person plays [G-181, G-183, G-314 part]
| | | | * | 32668d7a 2026-12-13 alneb  feat: requests name the project's public address as their contact
| | | | * | bdcba37a 2026-12-13 alneb  test(server): a failed test no longer leaves its chorusd running
| | | | * | 5ea4151f 2026-12-13 alneb  docs: private figures out of the plan; what the blend test said. ci: work branches
| | | | * | a60836c6 2026-12-13 alneb  docs: how the catalogue helps to find media, and how that is judged [G-170 part]
| | | | * | 134622b3 2026-12-13 alneb  docs: the catalogue names streamed songs: measured, and first in its step [G-173 part]
| | | | * | deb9c0db 2026-12-13 alneb  docs: every recommender proposes, one algorithm picks [G-183 part]
| | | | * | c9001c4f 2026-12-13 alneb  docs: discovery, metadata and statistics as one plan, with the catalogue measured
| | | | * | fda1eaff 2026-12-13 alneb  fix(scrobble): a web page with status 200 is not a delivered listen
| | | |/ /  
| | |/| |   
| | | * | 9dc4e0d5 2026-12-13 alneb  base: main + covers
| | |/ /  
| | * | 71df5bf3 2026-12-13 alneb  docs: history
| | * | ddf489ed 2026-12-13 alneb  feat(web): marks, song pages, editions, playlist sharing and folders, settings [G-155, G-202, G-200 part, G-203 part, G-205 part]
| | * | a39a5546 2026-12-13 alneb  docs: history
| | * | 34f250ec 2026-12-13 alneb  feat: recently and most played albums and songs, shown on the web's Home [G-116 part]
| | * | c3cb2344 2026-12-13 alneb  docs: history
| | * | 44af8a4e 2026-12-13 alneb  test(phone): a Tauri app that plays through the core behind a foreground service [G-341]
| | * | 21a092d5 2026-12-13 alneb  feat(web): make and change playlists, rate songs
| | * | 5f5f5334 2026-12-13 alneb  docs: history
| | * | 4ae764e8 2026-12-13 alneb  feat(web): the shared rules in TypeScript, sorting on playlists, compressed files
| | * | 44ceef78 2026-12-12 alneb  docs: history
| | * | 46da77e8 2026-12-12 alneb  feat(web): the web UI: library, player, queue, lyrics, history, command palette
| | * |   1a59d645 2026-12-12 alneb  merge: metadata sources (genres, covers, artist information, fingerprints), and the server's side of the web UI
| | |\ \  
| | |/ /  
| |/| |   
| * | | ec3b97b5 2026-12-12 alneb  (metadata) feat(metadata): ask AcoustID what a song sounds like; fingerprints documented [G-017, G-195 done] (not compiled yet)
| * | | c489de7e 2026-12-12 alneb  feat(scanner): audio checksums and fingerprints in the background, moved files keep their rows [G-195, G-017 part] (not compiled yet)
| * | | 5e8985dd 2026-12-12 alneb  feat(metadata): covers, portraits, artist and album information [G-102 done, G-247 part] (not compiled yet)
| * | | c89b5d21 2026-12-12 alneb  feat(metadata): genres end to end [G-245 done, G-057 part] (not compiled yet)
| | * | cf493c60 2026-12-12 alneb  docs: history
| | * | da832b49 2026-12-12 alneb  docs: one UI for browser, desktop and phone, with the mockups so far [G-337–G-344]
| | * | 51a47280 2026-12-12 alneb  feat: offline files, the sound chain, sorting, song details and streams for unmatched playlist songs
| | * | 12cb00af 2026-12-12 alneb  fix(client-core): the song shown is the song heard after a shuffle the server orders otherwise
| |/ /  
| * | efad3c6b 2026-12-12 alneb  docs: history
| * | 2df7a5a8 2026-12-12 alneb  feat(tui): mark several rows and act on all of them [G-091 part]
| * | 6fad5f19 2026-12-12 alneb  docs: history
| * | bf946275 2026-12-12 alneb  feat(tui,client-core): the general copy preference in Settings [G-212 done]
| * | 48e727ca 2026-12-12 alneb  docs: history
| * | 9c8109ac 2026-12-12 alneb  feat(tui,client-core): pin a copy on its own edition [G-212 part]
| * | 1ec93f81 2026-12-12 alneb  docs: history
| * | 2a3f6b62 2026-12-12 alneb  feat(domain,server): chorusd shuffle-metrics [G-156 done]
| * | e4a0599a 2026-12-12 alneb  docs: history
| * | e8ea75f4 2026-12-12 alneb  feat(client-core): unconfirmed queue edits survive a restart [G-009 done]
| * | 70f228f5 2026-12-12 alneb  docs: history
| * | 7e8bf93c 2026-12-12 alneb  feat(domain,store): recency and play-through in the shuffle weights [G-152 part]
| * | 156a216a 2026-12-12 alneb  docs: history
| * | 029a0b57 2026-12-12 alneb  feat(client-core): the player moves on with the queue's Advance [G-151 done]
| * | a81817a3 2026-12-12 alneb  docs: history
| * | c6227c3f 2026-12-12 alneb  feat(tui,client-core): the Queue view in sections [G-154 done]
| * | 236487ac 2026-12-12 alneb  docs: history
| * |   6508584b 2026-12-12 alneb  Merge the discovery lane into main (40 commits: B1–B3, SponsorBlock, the stream matcher)
| |\ \  
| | * | 0bb45c65 2026-12-12 alneb  (discovery) docs: history
| | * | a9bdab6b 2026-12-12 alneb  feat(discovery): hits play, are kept and go in playlist files; skips in the player [G-165, G-166, G-178, G-256, G-007 part]
| | * | 9d9208c2 2026-12-12 alneb  docs: history
| | * | 9d60fe88 2026-12-12 alneb  feat(discovery): SponsorBlock skips, server half, in chorus-providers::stream [G-256]
| | * | c7c4a66e 2026-12-11 alneb  docs: history
| | * | 6637722b 2026-12-11 alneb  feat(discovery): the owner's three answers, soundtrack wrappers, the metadata ports [G-170]
| | * | 20f53c4b 2026-12-11 alneb  docs: history
| | * |   032d05ef 2026-12-11 alneb  Merge main into discovery (68 commits: G-215 scrobble accounts popup, G-244, G-246 random mixes, TUI song page, measurement scripts)
| | |\ \  
| | * | | b7d17a85 2026-12-11 alneb  docs: history
| | * | | b0a57428 2026-12-11 alneb  feat(eval): search_eval profiles (stream/own), alias book, video-sourced labels, sure-and-right; docs: owner feedback on the misses recorded (research/19, DISCOVERY §10, REFACTOR-discovery-speed, G-170)
| | * | | 2c4be982 2026-12-11 alneb  docs: history
| | * | | 297c20e6 2026-12-11 alneb  feat(domain): stream_match — MatchProfile {Stream, Own} with length tolerance max(3 s, 1 %) / max(6 s, 2.5 %); one Aliases evidence book (same artist / band member, any source); album weak evidence only; tests; eval: nearest-length dump, alias gathering script
| | * | | 3fc95995 2026-12-11 alneb  docs: history
| | * | | c0a1fa3c 2026-12-11 alneb  feat(discover): B2 — SoundCloud (its search API via yt-dlp's extractor, DRM/preview rows dropped, HLS resolve via resolve_item) and Bandcamp (native search, album pages and MP3 resolve from data-tralbum, yt-dlp fallback); Bandcamp album/artist refs; canary SoundCloud probe; breaker isolation test; provider_smoke; REFACTOR-discovery-b2
| | * | | fc8d9b0a 2026-12-11 alneb  docs: history
| | * | | dbfa578a 2026-12-11 alneb  feat(discover): the owner's answers — deno first with QuickJS fallback (deno shipped in the image); a fan upload is sure only on the strict match (exact title/artist, length within 3 s) and is marked fan_upload; tests
| | * | | 6c59b0b7 2026-12-11 alneb  docs: history
| | * | | 68844edb 2026-12-11 alneb  docs(index): REFACTOR-discovery-speed
| | * | | c4f1da0f 2026-12-11 alneb  docs: history
| | * | | 8aac6b86 2026-12-11 alneb  feat(domain): stream_match — the stream matcher (G-170 partial) measured on 500 of the owner's songs: top-1 92.2 %, 99.8 % where YouTube Music has the song, 0 confident-wrong; search_capture/search_eval tools, sample script; DISCOVERY §10 target > 95 %; REFACTOR-discovery-speed
| | * | | ab10edbf 2026-12-11 alneb  docs: history
| | * | | 60126d9b 2026-12-11 alneb  feat(discover): speed — native InnerTube search first (sidecar fallback), URL cache + in-flight dedup, pre-resolve of the top hit, boot warm-up, DNS cache; stream_bench; research/19 (Rust vs Python, wrappers and JS engines measured)
| | * | | c2d2d3ad 2026-12-11 alneb  docs: history
| | * | | cadf3733 2026-12-11 alneb  wip(discover speed): native YouTube Music search client (stream::innertube: the InnerTube search POST from Rust, rows parsed by shape, gzip), play counts carried as a popularity hint (sidecar + native), recorded fixtures (session 014)
| | * | | b0891422 2026-12-11 alneb  docs: history
| | * | | 035b4e87 2026-12-11 alneb  feat(discover): the owner's answers to B1 — extractor update state in the database (extractor_env, extractor_hold, extractor_step behind a StateStore port; chorusd extract works without a server; update.json gone); RecordingVersion gains Cover and Unknown; extractor alerts (new: broken) for every user; the image ships qjs, python3, bwrap, uv and a hash-pinned baseline extractor env (session 014)
| | * | | 238f0932 2026-12-11 alneb  docs: history
| | * | | 0cfbd958 2026-12-11 alneb  wip(discover B1): client-core test server — the admin-session mapping and the session itself as helpers (too_many_lines)
| | * | | 45106b7e 2026-12-11 alneb  wip(discover B1): debt paid back — the sidecar sends whole kbps and milliseconds (no float casts, two clippy allows gone); client-core admin_extractor/set_extractor_hold/check_extractor; the layers sweep also runs as an admin browser session so admin routes' 2xx bodies decode (layer exemptions 60 → 55)
| | * | | 9e4a1e55 2026-12-11 alneb  docs(discover B1): REFACTOR-discovery-b1.md (as built, findings, open questions), DISCOVERY.md B1 as-built notes, GAPS (G-160/G-189 done; G-161/G-162/G-186 partial with what is left), CREDITS (sidecar libraries, uv, bubblewrap, the coldstore ytm_helper port), ARCHITECTURE crate map, INDEX
| | * | | 079b5864 2026-12-11 alneb  docs: history
| | * | | e33b9730 2026-12-11 alneb  wip(discover B1): YouTube URLs answer 403 until 'available_at' (yt-dlp sleeps for it): the sidecar returns it, Resolved carries it, the canary waits before its ranged GET; the canary shares the live cache and logs a per-probe summary with excused probes marked (found by a real update run)
| | * | | 18e2cfc4 2026-12-11 alneb  docs: history
| | * | | 7ebdc7f6 2026-12-11 alneb  wip(discover B1): extractor updates wired (G-161/G-189): chorusd serve runs the updater's background task (daily check, early on Broken, watch, follows an outside swap; --extract-updates/--extract-index/--extract-uv), chorusd extract status|hold|release|update, GET /api/admin/extractor + POST hold/check (admin, OpenAPI), extractor-update alerts for admins in /api/alerts, UpdateStage wire enum; parity/capability rows
| | * | | 24f6ad62 2026-12-11 alneb  docs: history
| | * | | 2407fd03 2026-12-11 alneb  wip(discover B1): extractor updater (G-161): PyPI newest + SHA-256-verified wheels (no digest = failure), uv venv per version set with hash-pinned deps, canary in a second sidecar (YTM search, YouTube Opus resolve + ranged GET, degrading warnings; a probe failing on the old set too is excused), atomic current/previous swap with drained relaunch, 30-min watch rolling back on Broken or 2x rates, failed-set memory, prune, hold; fake-PyPI tests
| | * | | c5ed7473 2026-12-11 alneb  docs: history
| | * | | 1e717d62 2026-12-11 alneb  wip(discover B1): search surfaces (G-162): services discover::search (per-provider deadline, late answers fill a 10-min cache), GET /api/discover/search + /api/discover/providers (OpenAPI), chorus-wire DTOs, client-core discover_search/discover_providers + discover::search rows, TUI Discover view on key 5 (type, Enter, rows with source badge, kind, version, duration; a late provider is asked again once); chorusd --extract-* flags start the sidecar under bwrap; canned provider for tests; CAPABILITIES/CLIENT-CORE rows
| | * | | 88408906 2026-12-11 alneb  wip(discover B1): chorus-domain stream types (ProviderId, StreamRef + validated ids, RemoteRef, ExtractorHealth, warning classes); chorus-providers extract supervisor (bwrap/systemd-run sandbox, deadlines, hang/crash restart with backoff, RSS memory cap, health) and StreamProvider with YouTube Music + YouTube adapters behind breaker + rate bucket; fake-extractor tests
| | * | | 9095f418 2026-12-11 alneb  wip(discover B1): chorus-extract sidecar — JSON-lines protocol (search/resolve/album/artist/watch/health/version), one ydl_options(), warnings as data, uv lockfile, offline tests
| * | | | 766f4c0c 2026-12-12 alneb  docs: history
| * | | | 196bc8c6 2026-12-12 alneb  feat(tui,client-core): a source's record and the sources' status in the TUI [G-304 done]
| * | | | 00b4bee5 2026-12-12 alneb  docs: history
| * | | | 924b0066 2026-12-12 alneb  feat(subsonic,store): the play queue over Subsonic, with OpenSubsonic indexBasedQueue [G-153]
| * | | | 3e1bb23e 2026-12-12 alneb  docs: history
| * | | | 01766ce4 2026-12-12 alneb  feat(tui,client-core): match an unmatched playlist entry in the TUI [G-133 part 5]
| * | | | ab8b7dd2 2026-12-12 alneb  docs: history
| * | | | 314b4a35 2026-12-12 alneb  feat(tui,client-core): playlist sharing in the TUI: members, roles, hand-over [G-133 part 4]
| * | | | 0e00d9f7 2026-12-12 alneb  docs: history
| * | | | f1d93d48 2026-12-12 alneb  feat(tui,client-core): playlist history and undo in the TUI [G-133 part 3]
| * | | | d32261a8 2026-12-12 alneb  docs: history
| * | | | 934efb74 2026-12-12 alneb  feat(tui): playlist editing, part 2: rename, save a copy, delete [G-133]
| * | | | 7b11a1bf 2026-12-12 alneb  docs: history
| * | | | f40f446f 2026-12-12 alneb  feat(tui,client-core): playlist editing, part 1: add, new playlist, move, remove [G-133]
| * | | | 4d7b2a9c 2026-12-12 alneb  docs: history
| * | | | 54e0d34f 2026-12-12 alneb  feat(tui,client-core): the Listens popup: history, unlinked texts, doubtful links [G-086 TUI part]
| * | | | 370edb01 2026-12-12 alneb  docs: history
| * | | | 97719049 2026-12-12 alneb  feat(tui,client-core): the Journal: my changes, library history, review inbox [G-132]
| * | | | cbb73070 2026-12-12 alneb  docs: history
| * | | | 5085c9fa 2026-12-12 alneb  feat(tui,client-core): play one chosen copy, this once [G-213]
| * | | | 3a1a5f2a 2026-12-12 alneb  docs: history
| * | | |   d422d560 2026-12-12 alneb  merge: metadata lane (MD1.1–MD1.9: claims, consensus, MusicBrainz and catalogue sources, sources API, TUI Sources popup, use-a-claim, metadata report)
| |\ \ \ \  
| | * | | | 489713be 2026-12-12 alneb  docs: history
| | * | | | 6ab11ca0 2026-12-12 alneb  feat(metadata): "use this value": a source's claim becomes the field's manual edit [G-303 done]
| | * | | | c936e256 2026-12-12 alneb  docs: history
| | * | | | d97a799b 2026-12-12 alneb  feat(scripts): metadata-report.py: coverage, disagreements, decisions, lifted links, holdout audit [G-308 part, MD1.9]
| | * | | | db594ecc 2026-12-12 alneb  docs: history
| | * | | | a5b4dab5 2026-12-12 alneb  feat(tui): the Sources popup: where values came from, unlink, ask MusicBrainz, link [G-304 part, MD1.8c]
| | * | | | ea560ed4 2026-12-12 alneb  docs: history
| | * | | | b8f97e8c 2026-12-12 alneb  feat(metadata): a source's record and the on-demand lookup over the API [G-303 part, MD1.8b]
| | * | | | 42f97350 2026-12-12 alneb  docs: history
| | * | | | d96d322d 2026-12-12 alneb  feat(metadata): the sources explorer's routes, wire and client calls [G-303 part, MD1.8a]
| | * | | | ac846162 2026-12-12 alneb  docs: history
| | * | | | ba836571 2026-12-12 alneb  feat(metadata): sources crate, MusicBrainz and catalogue sources, release matching, catalogue links [G-302, G-235 part, G-173 part, MD1.4–MD1.7]
| | * | | |   e2570235 2026-12-12 alneb  Merge branch 'main' into metadata
| | |\ \ \ \  
| | * | | | | c54fdc70 2026-12-12 alneb  feat(store): claims per source and consensus on commit [G-302, MD1.4 part]
| | * | | | | 4a791cfe 2026-12-11 alneb  feat(metadata): one fixture for every normal form, the Python ports checked in the docs gate [G-301, MD1.3]
| | * | | | | fbf2d310 2026-12-11 alneb  docs: history
| | * | | | | d1ad6c44 2026-12-11 alneb  feat(metadata): the chorus-metadata crate, rules only [G-300, MD1.2]
| | * | | | | a66ca539 2026-12-11 alneb  docs: history
| | * | | | |   a6c31bec 2026-12-11 alneb  merge: catalogue into metadata (MD1.1, owner session 016)
| | |\ \ \ \ \  
| | | * | | | | f9c38406 2026-12-11 alneb  (catalogue) docs: history
| | | * | | | | c2432a66 2026-12-11 alneb  docs(catalogue): final files verified and benched — ≥ 10 5.20 GB, ≥ 1 18.80 GB (47.4M tracks, 2.19M rescued, extras merged), coverage 97.2 / 99.2 %, artist-first text search warm p95 0.73 / 2.4 ms; staging and schema-1 files deleted
| | | * | | | | 8b1a3021 2026-12-11 alneb  docs: history
| | | * | | | | 784b4103 2026-12-11 alneb  docs(research/17): schema 2 measured — ≥ 10 3.65 GB (−14 %), ≥ 1 13.24 GB with 2.19M rescued tracks; the rescue's extras round
| | | * | | | | e66969ac 2026-12-11 alneb  docs(research/17): the extras measured; the library songs ≥ 1 missed and why; the rescue as built (68 of 805 parts by footer stats, 2,185,573 tracks); sections for schema 2 and fast search
| | | * | | | | 23ed3dc4 2026-12-11 alneb  docs(catalogue): CATALOGUE.md — the file format (schema 2, encodings, merged extras, meta) and the search paths with measured latency, for the lookup layer; notes for the future metadata API (member credits, ISRC fallback)
| | | * | | | | c32eaca3 2026-12-11 alneb  feat(catalogue): catalogue-bench.py — seek and text-candidate latency on a schema-2 file; artist-first (name key → index) beats FTS bm25 by ~100× at equal recall
| | | * | | | | 3c81e166 2026-12-11 alneb  docs(discovery): §8 schema 2 encodings, merged extras, the rescue of new releases, the ISRC-mismatch text fallback (G-172)
| | | * | | | | 4fe26d13 2026-12-11 alneb  feat(catalogue): rescue new popularity-0 releases by known artists (owner, 2026-12-11) — ranking parts chosen from Parquet footer stats, rescue_* stages fetch only the new tracks/albums/credits/artists/genres, an extras round covers what joined the tier after the extras were staged; rule kept in the staging config and meta; 3 tests
| | | * | | | | 2b7c0fa7 2026-12-11 alneb  feat(catalogue): text fallback for library songs whose ISRC the catalogue lacks — identity::best_match over RecordingFacts generic in the artist identity (name keys against the catalogue); the owner's remaster rule checked on the 25 real misses (King Crimson 1999 vs 2014 merge, Jethro Tull and Adriian go to review); catalogue-link-cases.py gathers the fixture
| | | * | | | | 0a972764 2026-12-11 alneb  docs: history
| | | * | | | | a3caf314 2026-12-11 alneb  wip: catalogue schema 2 — compact encodings (Spotify ids as 16-byte blobs, ISRC base-36 integers, UPC/date integers, type/label/genre dictionaries, FTS without columnsize), verbatim fallback counted; extras merged into the tier's catalogue in one transaction; tests
| | | * | | | | 98d4e5f7 2026-12-11 alneb  docs: history
| | | * | | | | a039bccd 2026-12-11 alneb  docs: G-172 done — GAPS/ROADMAP status, INDEX entry for research/17, CREDITS for the preparation's libraries, DISCOVERY §8 trailer
| | | * | | | | d9169d42 2026-12-11 alneb  docs: history
| | | * | | | | 7de5ba74 2026-12-11 alneb  wip: research/17 — both catalogue tiers measured on the home server (rows, sizes, times, library ISRC coverage 97.2 % / 98.8 %, lookup latency); DISCOVERY §8 updated to the built script
| | | * | | | | aafc2294 2026-12-11 alneb  docs: history
| | | * | | | | 785095bd 2026-12-11 alneb  wip: catalogue-prepare.py --extras (owner: Spotify for metadata and discovery): audio features, track info + roles, artist–album edges, images as separate compact SQLite files per tier, cut from one download; tests on the miniature
| | | * | | | | 2720fbbe 2026-12-11 alneb  docs: history
| | | * | | | | 39ffbb1f 2026-12-11 alneb  wip: catalogue-prepare.py (G-172): Spotify metadata → catalogue.db by tier, resumable per part; name-key fixture shared by a Rust and a Python test; miniature-dataset tests
| | | | |/ / /  
| | | |/| | |   
| | * | | | | 6987b229 2026-12-11 alneb  docs: history
| | * | | | | 905e9288 2026-12-11 alneb  docs(metadata): owner's answers to METADATA.md §17 — two crates (rules + sources), catalogue reader in MD1, C-day after both merges, all claims stored, values-only offline, badges, MB auto-link when sure, band members only via MB membership (others to review); Q14 open
| | * | | | | f5f8e4af 2026-12-11 alneb  docs: history
| | * | | | | 2d96453d 2026-12-11 alneb  docs(metadata): MD0 — design/METADATA.md: metadata as the brain every inflow passes through; inventory of normalisers, parsers, judges and source vocabularies on main, catalogue and discovery; chorus-metadata crate, per-field claims and consensus, one judge with a policy per purpose, the general lookup API, the two-way discovery contract, facade-first/move-last order, MD1–MD8 steps, prior art, 14 owner questions; G-300–G-308 registered, G-173 re-homed
| | | |_|/ /  
| | |/| | |   
| * | | | | 41a88862 2026-12-12 alneb  docs: history
| * | | | | 88dc224c 2026-12-12 alneb  fix(scripts): prune-targets matches cargo 1.100's fingerprint file names (freed 0 MiB before)
| | |_|/ /  
| |/| | |   
| * | | | 27df4d57 2026-12-12 alneb  docs: history
| * | | | 63ac413f 2026-12-12 alneb  feat: gaps + debt batch 1 [G-218, G-138, G-066, G-065, G-216, G-217, G-212 part, G-221, G-115]
| * | | | 37bf3a60 2026-12-11 alneb  docs: history
| * | | | c0946f5b 2026-12-11 alneb  feat(tui): play a mix, listen imports, library filter and sort [G-259, G-158, G-226, G-118 part]
| |/ / /  
| * | | f86e23eb 2026-12-11 alneb  docs: history
| * | | a99d1bd7 2026-12-11 alneb  feat: random mixes [G-246] — getRandomSongs and GET /api/library/random-tracks pick by the user's shuffler (shuffle::mix over Store::mix_candidates; the taste SQL shared with the queue's facts via taste_columns!/taste_at); genre is a clear error until G-057 (owner); the seed is answered and repeats a mix; client-core random_tracks (online-only); TUI/client play-a-mix registered as G-259
| * | | 4a071785 2026-12-11 alneb  docs: history
| * | | b40d5312 2026-12-11 alneb  feat(subsonic): getAlbumList, search2 and search, the non-ID3 forms [G-244] — same reads as the ID3 handlers, albums as directories (isDir, parent = album artist); search (1.0) lists songs from any or artist+album+title; Method::kind() is the one exhaustive method list (access and lists_media derive from it), list methods nested in Listing
| * | | d04132ef 2026-12-11 alneb  docs: history
| * | | fe050f9f 2026-12-11 alneb  feat(tui): scrobble accounts popup [G-215] — Settings row opens it; Enter toggles or connects, r retries, x twice removes; ListenBrainz token box (masked, bracketed paste), Last.fm link with typed NotApproved (client-core finish_lastfm); format::plural shared; test_only_pub_fns 28 → 24
| * | | 52b15a9f 2026-12-11 alneb  docs: history
| * | | fa9cd0f1 2026-12-11 alneb  feat(tui): About sections on artist and album pages (client-core's about facts, built but never drawn) [G-258]; one fact_line for every page
| * | | ff81ecbb 2026-12-11 alneb  docs: history
| * | | c5872279 2026-12-11 alneb  feat(tui): the song page [G-258] — I opens the selected (else playing) track's facts, credits, editions (Enter opens one) and every copy with its facts, from client-core details::song_page; complexity kept at 42 (song_rows/song_row, Page::selected_album/shown_edition)
| * | | 8dfc5859 2026-12-11 alneb  docs: history
| * | | 456d5a12 2026-12-11 alneb  docs(gaps): G-257 — Pano Scrobbler sends no player/service/URL (measured on the owner's 2026-12-11 export)
| * | | af34ec13 2026-12-11 alneb  docs: history
| * | | f9a384be 2026-12-11 alneb  docs: owner's stream-matching decisions; G-257 listens keep where they were played (ListenBrainz origin_url)
| * | | 874b2826 2026-12-11 alneb  docs: history
| * | | 4b8056db 2026-12-11 alneb  docs: owner decisions (deno + QuickJS fallback, fan uploads with strict matching, catalogue ≥ 1 default, Subsonic chat/avatar won't); G-256 SponsorBlock
| * | | 103b3ec4 2026-12-11 alneb  docs: history
| * | | a17fc08c 2026-12-11 alneb  feat(subsonic): tokenInfo [G-242] and getUser for the caller's own user [G-250]; main's Rust gate green again (rustfmt 1.100 reformat, details.rs format_push_string, views::settings split under 100 lines, the settings test's shuffle_algorithm default, fetch_recording_lyrics in the client-core sweep and offline plan); G-172 done with the catalogue branch's final numbers
| * | | 27f0e5cd 2026-12-11 alneb  docs: history
| * | | 524775eb 2026-12-11 alneb  docs(research): 18 — missing features and API inventory: all 87 OpenSubsonic endpoints vs the dispatcher (26 built, 58 missing, 3 proposed won't), comparable servers; gaps G-242–G-255
| * | | c56d0f03 2026-12-11 alneb  docs: history
| * | | edc07741 2026-12-11 alneb  fix(scripts): debt.py --accept names the metrics it raises; bare --accept only adds new metrics (it had silently raised duplicate_blocks with a new metric)
| * | | 843d32d0 2026-12-11 alneb  docs: history
| * | | 7cc95424 2026-12-11 alneb  refactor(scripts): one report_cli in rustscan for unused/complexity (their copied main() was jscpd clone #77); duplicate_blocks baseline back to 76
| * | | 4e3f3581 2026-12-11 alneb  docs: history
| * | | c5af3256 2026-12-11 alneb  feat(scripts): complexity.py [G-241] — cyclomatic complexity per Rust function (lizard's rules) → docs/COMPLEXITY.md; 42 of 3173 over 15, ratcheted
| * | | 9c0b549a 2026-12-11 alneb  docs: history
| * | | b8601f9e 2026-12-11 alneb  feat(scripts): unused.py [G-240] — bare-pub Rust fns nothing names (6) or only tests call (28) → docs/UNUSED.md; both ratcheted in debt.py
| * | | a5883142 2026-12-11 alneb  docs: history
| * | | 1997ab55 2026-12-11 alneb  feat(scripts): gaps.py --check covers source code — a TODO/FIXME/XXX/HACK comment needs a registered G-id (none today; keeps it at zero)
| * | | 5cf78f6a 2026-12-11 alneb  docs: history
| * | | bb4a9636 2026-12-11 alneb  ci: run the docs gate stage (gap registry + debt ratchet) as its own job; rustscan.scan_file accepts files outside the repo (the cohesion self-test failed in a clean clone with no target/)
| * | | 664992c4 2026-12-11 alneb  docs: history
| * | | d657ae63 2026-12-11 alneb  feat(scripts): gapburn.py [G-239] — the gap registry over time from git (per-version chart, closing commit per gap, open ages) → docs/GAPS-BURNDOWN.md; gaps.py --check requires a done row to name its evidence
| * | | d01bad92 2026-12-11 alneb  docs: history
| * | | a42b35b3 2026-12-11 alneb  feat(scripts): coupling.py [G-238] — change coupling (code-maat's degree, reimplemented) and commits × lines hotspots from git history → docs/COUPLING.md; 32 coupled pairs, 11 across crates
| * | | 22967c3a 2026-12-11 alneb  docs: history
| * | | afee44ff 2026-12-11 alneb  feat(scripts): duplicates.py [G-237] — jscpd 5.4.3 pinned in docs/scripts/jscpd; generated files (by header) and migrations skipped; 76 production clones ratcheted in debt.py (duplicate_blocks), both places in docs/DUPLICATES.md; the docs gate installs jscpd when missing
| * | | db9c5de4 2026-12-11 alneb  docs: history
| * | | d4328a26 2026-12-11 alneb  feat(scripts): cohesion.py [G-236] — function groups per file (shared calls, self fields, file types, SQL tables; LCOM4 components + Louvain communities tested against a shuffled null model); 9 split candidates, ratcheted in debt.py and gated by a self-test; docs/COHESION.md; LISTEN-MERGE's stale TODO fixed; session 015 log
| * | | b071b587 2026-12-11 alneb  docs: history
| * | | 9c6fa827 2026-12-11 alneb  refactor(scripts): rustscan.py, the Rust scan shared by the measurement scripts; bodies end at their closing brace (a small lexer skips strings, chars, comments), line spans, file items; a #[cfg(test)] on one fn now marks it test
| * | | b962e49d 2026-12-11 alneb  docs: history
| * | | 05e1d5c4 2026-12-11 alneb  feat(scripts): layers.py: receivers named api are Api (the syncer, outbox, player paths); TUI reach 31 certain / 51 upper of 151
| * | | 90fbdcf8 2026-12-11 alneb  docs: history
| * | | 308c4d6a 2026-12-11 alneb  feat(scripts): layers.py resolves calls by impl type, module path and known receivers (.api(), .reads()); TUI reach 12 certain / 51 upper of 151 ops; client-core fns reached 136 certain / 250 upper of 365
| * | | 4f67b564 2026-12-11 alneb  docs: history
| * | | 49c4edab 2026-12-11 alneb  feat(client-core): details — facts about songs, editions, artists and copies (credits with sources, ids, provenance, file, dates); song_page; album/artist pages carry their facts; UnixMs::date/iso8601 shared with Subsonic; docs/scripts/layers.py measures API → client-core → TUI/web reach (owner, session 014)
| * | | 182a22ef 2026-12-11 alneb  docs: history
| * | | c5c3aea4 2026-12-11 alneb  docs(roadmap): two lines — A main line (TUI first) by the main session, B discovery + metadata + clean and complete by agents (owner, session 014)
| * | | 4e446b71 2026-12-11 alneb  docs: history
| * | | 418abdfc 2026-12-11 alneb  feat(imports): listen-merge rule 8 — same play reported twice (overlapping starts, renamed at the same second, start- vs end-stamped double scrobbles); Spotify skips no longer steal scrobbles; generic examples in comments (session 014)
| * | | 3bb0db7d 2026-12-11 alneb  docs: history
| * | | d7b209d6 2026-12-11 alneb  feat(imports): listen-merge second-chance merges (end-stamped scrobbles, version suffixes), Spotify duplicate rows, merges.txt for review; spotify-playlists-to-jspf.py converts every Spotify playlist export (Exportify, account data, SpotMyBackup) to JSPF (session 014)
| * | | db3bb672 2026-12-11 alneb  docs: history
| * | | 64147366 2026-12-11 alneb  feat(imports): listen-merge.py merges ListenBrainz + Last.fm CSV + Spotify extended history into one LB-format import zip; LISTEN-MERGE.md documents every export format met and the dedup rules (session 014)
| * | | 45fd86e1 2026-12-11 alneb  docs: history
| * | | 7ef4281a 2026-12-11 alneb  feat(lyrics): on-demand LRCLIB lookup done (G-220): services test for lookup_now (asks once, answers stand, transient failures store nothing); LYRICS.md §8 as built; capability row; G-220 done
| * | | a17e3f9e 2026-12-11 alneb  test(store): name the new lyrics-candidate test files (G-220)
| * | | 07b6e47a 2026-12-11 alneb  wip(lyrics): Background::start takes the shared LRCLIB client and period (clippy)
| * | | c3be792b 2026-12-11 alneb  wip(lyrics): client-core LyricsStore asks the server to look a song up now when it has nothing synced, once per song per session (G-220); OpenAPI + web types for the fetch route
| * | | d725a7bc 2026-12-11 alneb  wip(lyrics): on-demand LRCLIB lookup (G-220): POST /api/library/recordings/{id}/lyrics/fetch through an API port sharing the sweep's client; sweep gate now 'no synced version and no instrumental verdict' (plain-only songs asked after wordless ones); store lyrics_lookup reader — OpenAPI bless, client-core call, tests pending
| * | | 0d4d619b 2026-12-11 alneb  docs: history
| * | | 542d0026 2026-12-11 alneb  feat(tui): Now view and help rework (G-222): the track named once (no caption, bar shows the queue place), Up next under the visualiser, bigger art, Settings as tab 6, help in purpose sections packed into columns; shuffle hints; docs for G-224
| * | | cefa9f10 2026-12-11 alneb  feat(shuffle): OpenAPI + web types for the shuffle_algorithm setting (G-224); tests green on domain, store, wire, client-core, tui
| * | | 06361385 2026-12-11 alneb  wip(shuffle): r toggles shuffle with the user's shuffler (new per-user setting shuffle_algorithm: domain, store, wire, API, client-core, TUI Settings row); g r shuffles the whole library (client-core playing::shuffle_all); Algorithm::cycle removed (G-224) — OpenAPI bless + web types pending
| * | | c9ae3e67 2026-12-11 alneb  docs: history
| * | | fd0dee0d 2026-12-11 alneb  docs: metadata as a parallel track (MD0–MD8, G-235 MusicBrainz matching of the owned library); roadmap tables regenerated
| |/ /  
| * | e43e1bf4 2026-12-11 alneb  docs: history
| * | f31e957d 2026-12-11 alneb  docs: the audit of all 13 sessions applied — session-013 decisions recorded (superseded entries marked), G-227–G-234 (Takeout import, Wrapped, organiser AI, slskd, web UI served, perf findings, real-client checks, Last.fm without Pro), stale gap statuses fixed, roadmap order: discovery in parallel, clean and complete after it
| * | d291a95e 2026-12-11 alneb  docs: history
| * | 394a0aaf 2026-12-11 alneb  docs: ROADMAP v6 — one order document from the history of every earlier roadmap; every open gap in exactly one stage; G-220–G-226 (owner's TUI feedback, server-held keys, core audit); old roadmap to plan-history
| * | c295e604 2026-12-11 alneb  docs: history
| * | e9484ede 2026-12-11 alneb  fix(scan): plain .txt lyrics sidecars are read (stray .txt ignored); chorusd scan --root seeds the root and imports its playlist files, so a CLI-scanned library served without --scan has its playlists
| * | 069517b1 2026-12-11 alneb  docs: history
| * | 0685e24a 2026-12-11 alneb  docs: the owner's answers on the tag writer/renamer and discovery (portable names, ID3v2.4, chorus id in files, like_owns setting, strict matcher, LB opt-in, dial, retire-not-delete); G-219 Bandcamp purchases
|/ /  
* | 21ca956d 2026-12-11 alneb  docs: history
* | a6bd588d 2026-12-11 alneb  feat(shuffle): the server reads each track's artist, album and the user's taste for a shuffle (love/hate, ratings with √ inheritance, stars, shuffle exclusions); Taste::weight (G-152 partial: recency and play-through left)
* | cbaf00e8 2026-12-11 alneb  docs: history
* | c63a38c5 2026-12-11 alneb  feat(tui): r cycles shuffle (off → spread → weighted → random), ⇄ in the player bar, + marks the user queue in the Queue view (G-154 partial)
* | 8c1d0297 2026-12-11 alneb  docs(connect): gap ids on the two-layer note
* | adad9e95 2026-12-11 alneb  docs: history
* | cda810d7 2026-12-11 alneb  feat(queue): Spotify's two-layer queue (context + user queue) with stored shuffle orders; QueueDto.state; tests adapted to the new semantics (G-113, G-151 partial)
* | 045ffe1e 2026-12-11 alneb  wip(queue): workspace compiles on the two-layer queue; 4 tests to adapt (TUI reorder within the user queue, v1 dangling current, the DTO must carry the layers, openapi)
* | 6c714c62 2026-12-11 alneb  wip(queue): the two-layer queue in chorus-domain (context + user queue, shuffle order, Advance/Previous, v1 read path); 16 tests incl. a 5000-case proptest (G-113, G-151)
* | 846da297 2026-12-11 alneb  docs: history
* | 78182ec1 2026-12-11 alneb  feat(shuffle): chorus-domain::shuffle — pure, spread and weighted shufflers as seeded pure functions, the no-adjacent pass, the repeat-all boundary rule, Weight; golden vector + property and seeded statistical tests (G-150)
* | 30c837ae 2026-12-11 alneb  feat(tui): library totals on Settings (G-214)
* | 93f20341 2026-12-11 alneb  refactor(tui): App::run dispatches to named methods (repeat, enqueue mode, remove, search, settings, cover); long functions back to 26
* | 5f28803f 2026-12-11 alneb  docs: history
* | afd76235 2026-12-11 alneb  feat(tui): rate (s1–s5, s0), star the album (S), hide from shuffle (H) — G-157, G-210, G-211; client-core Library marks + rate/toggle ops
* | d90551de 2026-12-11 alneb  docs: history
* |   f7161837 2026-12-11 alneb  Merge branch 'worktree-agent-a0e0518cb83ece16f'
|\ \  
| * | 7ccdddb6 2026-12-11 alneb  docs: history
| * | 5782e6d8 2026-12-11 alneb  docs(capabilities): a matrix row for every API operation (capability_gaps 137 → 0), gaps G-200–G-218 for the missing layers, what the matrix shows; G-112 done
* | | df3deee4 2026-12-11 alneb  perf(client-core): read a whole document kind in one ordered query, not OFFSET pages (research/16 #7.2)
* | | ea44b3a3 2026-12-11 alneb  perf(subsonic): cache each user's marks, keyed by their newest private change and the library generation (research/16 #6); SubsonicState::new
* | | 55b4edd6 2026-12-11 alneb  perf(caches): keep a cache's size in memory and walk only when over budget (art and transcode; research/16 #9: filling the cache was O(N²))
|/ /  
* | 5b2eca21 2026-12-11 alneb  test(capabilities): the feature-propagation matrix (G-112): CAPABILITIES.md's table checked by a test, capability_gaps ratcheted in debt.py (137), TUI gaps G-157/G-158
* | 94e974bb 2026-12-11 alneb  docs(perf): the search p99 tail is the first index build after start-up (by design)
* | fb96a9fd 2026-12-11 alneb  perf(harness): sample public uuids from the run DB (integer ids 404ed since the public-ids refactor), synthetic rows under the real library root (v3); A7 100k rerun recorded in PERF.md: all budgets met but PSS 282 MiB, search p99 tail ~790 ms
* | e5efeed4 2026-12-11 alneb  docs(capabilities): the feature-propagation matrix design (G-112)
* | a3b892fe 2026-12-11 alneb  perf: the profile is perf-release (target/perf/ is the harness work dir); capped.sh starts sccache.service before a build
* | 5df381b1 2026-12-11 alneb  docs(build): sccache as its own service (a build-spawned server holds the build lock forever)
* | f2e023c1 2026-12-11 alneb  docs: history
* | 135075cd 2026-12-11 alneb  feat(imports): resumable listen imports (G-002): jobs and file reports in the database, the spool kept per job, imports::resume at chorusd serve start-up, public ImportJobUid ids
* | f7db8e93 2026-12-11 alneb  wip(imports): store layer for resumable imports (G-002): import_job + import_file tables, ImportJobRow, create/finish/end, running jobs for the start-up resume
* | 9c3b7999 2026-12-11 alneb  docs(api-admin): resumable imports: where the loop lives
* | beac4578 2026-12-11 alneb  docs(api-admin): resumable imports designed (G-002, owner 2026-12-11)
* | b80c5352 2026-12-11 alneb  docs: history
* | b1636942 2026-12-11 alneb  perf: change_library and review_item_by_subjects indexes; skip the relink sweep after a scan that didn't change the library; the TUI reloads only when mirrored documents changed; [profile.perf] for perf.sh (research/16 #2, #3, #5, #7, B3)
* | 0862ae52 2026-12-11 alneb  debt: layer exemptions count only the excuse lists (EXEMPT, NO_2XX_*), not ONLINE_ONLY decisions: 57
* | 48a846d0 2026-12-11 alneb  docs: history
* | 347c0ee4 2026-12-11 alneb  feat(alerts): the server raises alerts (G-033): GET /api/alerts (a scrobble account needing new credentials), an 'alerts' sync change from sink writes, client-core Api::alerts + SyncView::alerts, the TUI shows them
* | 2f0953cd 2026-12-11 alneb  feat(client-core, tui): this device's own stream quality: Api::{device_stream_quality, set_device_stream_quality}, account_settings::{device_quality, set_device_quality, step_device}, a cycling TUI Settings row; two layer exemptions gone
* | 5661ab84 2026-12-11 alneb  docs: history
* | b877c84e 2026-12-11 alneb  feat(playlists): admins may hand over any user's playlist (browser session); store TransferBy::{Owner, Admin}; the previous owner stays an editor
* | c2e706cb 2026-12-11 alneb  docs(gaps): G-128 done
* | f085da78 2026-12-11 alneb  docs(build): one test binary per crate measured: edit loop 162 s → 26 s, build dir 16 → 7.7 GB
* | 7529d220 2026-12-11 alneb  debt: drop 47 per-file unwrap/expect allows (the tests/it crate root allows them once); accept ignored_tests 5 → 6: lyrics' real-data test needs a folder of real .lrc files (run by hand)
* | 241a2915 2026-12-11 alneb  docs: history
* | 2b2e452a 2026-12-11 alneb  test: one integration-test binary per crate (tests/it/main.rs) for api, client-core, providers, server, subsonic, lb; snapshot_queries stays separate (process-wide tracing subscriber)
* |   e75a40e5 2026-12-11 alneb  Merge synced lyrics (C2): scanner, services, LRCLIB, native + Subsonic routes, client-core, TUI
|\ \  
| * | 1867a7f3 2026-12-11 alneb  fix(tui): clippy match_same_arms in the lyrics test helper
| * |   4272692f 2026-12-11 alneb  Merge main into lyrics (doc conflicts: kept both sides; GAPS tables regenerated)
| |\ \  
| * | | 5627aef1 2026-12-11 alneb  test(api,subsonic): HTTP tests for the lyrics route, getLyricsBySongId and getLyrics
| * | | 60799600 2026-12-11 alneb  test: assert_eq on empty lyrics (clippy assert_is_empty)
| * | | 09e7c7ba 2026-12-11 alneb  feat(api): lyrics in the OpenAPI snapshot and the web client types
| * | | 7a9c14bf 2026-12-11 alneb  fix(services): clippy pedantic on the lyrics scan (LyricsKey enum, let-else, scanner stage doc)
| * | | fa0aa9bd 2026-12-10 alneb  test(services): the scan's lyrics fixture uses the test store with a library dir
| * | | 54695650 2026-12-10 alneb  style: rustfmt the lyrics changes
| * | | 548447ac 2026-12-10 alneb  wip(docs): lyrics as built
| * | | d16374fd 2026-12-10 alneb  wip(tui): synced lyrics on Now playing
| * | | c94b5d69 2026-12-10 alneb  wip(server): lyrics wiring (LRCLIB task, --lrclib)
| * | | e094019a 2026-12-10 alneb  wip(client-core): lyrics cache and current line
| * | | 16088ec3 2026-12-10 alneb  wip(api,subsonic): lyrics routes, getLyricsBySongId and getLyrics
| * | | dded6b61 2026-12-10 alneb  wip(services): scan embedded lyrics and .lrc sidecars; lyrics service and LRCLIB fetch
| * | | c0f016d3 2026-12-10 alneb  wip(providers): LRCLIB client
| * | | 9a3a35f3 2026-12-10 alneb  wip(store): lyrics storage (embedded, sidecar, fetched versions; lyrics_lookup), audio-only file counts
| * | |   6c662956 2026-12-10 alneb  Merge branch 'main' into worktree-agent-ae19dc76045fd97d7 (cover-art and adapter follow-ups, before the TUI lyrics view)
| |\ \ \  
| * | | | 011589fd 2026-12-10 alneb  feat(domain): lyrics parser and model: LRC (stamps in every shape, headers incl. bracketed values, offset, enhanced word timing, BOM/CRLF), plain, instrumental verdict; Version, precedence, sidecar name matching
| * | | | 4dcddf5a 2026-12-10 alneb  docs(lyrics): design: the owner's library measured, prior art, data model, parse rules, scan, precedence, API, LRCLIB, clients; gaps G-093–G-097
* | | | | fcf99286 2026-12-11 alneb  perf(store): WriteTx::record dedups with a HashSet (was Vec::contains, quadratic in changes per transaction; research/16 #1)
* | | | | da375764 2026-12-11 alneb  docs(index): research/16
* | | | | 32c3934f 2026-12-11 alneb  docs: history
* | | | | c450066e 2026-12-11 alneb  feat(ratings): a song's star rating wins over love/hate (G-143): 5★ love, 1★ hate, 2–4★ clear; native API and Subsonic share Scrobbles::rate_recording
* | | | | b32e11c3 2026-12-11 alneb  docs(perf): cold static performance review
* | | | | 27c8d1aa 2026-12-11 alneb  fix(domain): drop orphan combining marks in name keys (key::tests::idempotent failed on "I.¯A["); regression test
* | | | | 5db73ee3 2026-12-11 alneb  debt: docs/scripts/debt.py measures the debt into a generated docs/DEBT.md; the gate ratchets it (G-110, first slice)
* | | | | fb3290d1 2026-12-11 alneb  docs(build): measured before/after; the bottleneck is 28 test crates, not linking
* | | | | 09b8cc69 2026-12-11 alneb  docs: history
* | | | |   4e5a94df 2026-12-11 alneb  Merge the phase B discovery design (research/13, DISCOVERY.md, G-160–G-189)
|\ \ \ \ \  
| * | | | | 7b14cbbd 2026-12-11 alneb  docs: history
| * | | | | 534c4637 2026-12-11 alneb  docs(discovery): DISCOVERY.md (phase B design applying the owner's answers: extractor sidecar with canary + rollback, remote hits, 25 GB cache, owning = library file, local catalogue, merged search and the search-quality target, real discovery without charts, LB playlists, B0–B12); G-160–G-189 registered, G-142 done; ROADMAP §B, INDEX, CREDITS
| * | | | | 817a9243 2026-12-11 alneb  docs(discovery): B0 survey (research/13): discovery methods, LB playlists and tuna's F8, sources, yt-dlp updates, remote-query measurement of the Spotify Parquet mirror, search-quality baseline
* | | | | |   ffdaae1d 2026-12-11 alneb  Merge the tag writer / renamer / reorganiser design (TAGS-AND-RENAMER.md, research/15, G-190–G-199)
|\ \ \ \ \ \  
| |_|_|_|/ /  
|/| | | | |   
| * | | | | b2abebec 2026-12-11 alneb  docs: history
| * | | | | 63205315 2026-12-11 alneb  docs: ROADMAP, INDEX and CREDITS for the tag writer and reorganiser design (manual tag writes, G-196 playlist toggle)
| * | | | | d6bb3b48 2026-12-11 alneb  docs(design): TAGS-AND-RENAMER, the tag writer, renamer and reorganiser; gaps G-190–G-199
| * | | | | f4f1a15e 2026-12-11 alneb  docs(research): 15, prior art for the tag writer, renamer and reorganiser; the owner's layout measured
| |/ / / /  
* | | | | 54652aa1 2026-12-11 alneb  docs: history
* | | | | 697f32fa 2026-12-11 alneb  docs(shuffle): owner's answers in SHUFFLE.md (skip/completion factor, main-artist exclusion, all-excluded plays in order); link from ROADMAP, INDEX, CONNECT; credits
|/ / / /  
* | | | 054fd650 2026-12-11 alneb  docs: history
* | | | 18b592dc 2026-12-11 alneb  docs(gaps): register the shuffle design's G-150–G-156
* | | | deb52ce8 2026-12-11 alneb  docs: history
* | | | e9e3918a 2026-12-11 alneb  docs(shuffle): SHUFFLE.md draft as written when the agent was stopped (registry/ROADMAP/INDEX left)
* | | | 6a06b9c6 2026-12-11 alneb  docs: history
* | | | 266cd26c 2026-12-11 alneb  docs(shuffle): prior-art survey for the shuffle algorithms (research/14)
* | | |   89400ef0 2026-12-11 alneb  merge: fast first sync (batched snapshot pages, pipelined 500-row pages, put_many, progressive TUI library) (session 012)
|\ \ \ \  
| * | | | 58a4cfe3 2026-12-11 alneb  docs(perf): first sync before/after (snapshot pages, whole sync, first albums on screen, second start)
| * | | | 4da0bf2b 2026-12-11 alneb  docs: first sync speed and progressive display (MIRROR), credits, tui-demo --work keeps the mirror
| * | | | 573926a0 2026-12-11 alneb  perf(client-core): put_many writes a snapshot page in three statements
| * | | | cf16fa8b 2026-12-11 alneb  wip(tui): syncing line in the Library header, progressive reload, render test
| * | | | 42bd7230 2026-12-11 alneb  style: rustfmt the snapshot batching
| * | | | fec92e41 2026-12-10 alneb  wip(client-core): SyncView::synced (generation moves mid-snapshot now); progress test
| * | | | 6b955a87 2026-12-10 alneb  wip(client-core): pipelined 500-row snapshot pages, one-statement refs, SnapshotProgress per page
| * | | | 55676154 2026-12-10 alneb  wip(api): openapi and web types for SnapshotPage
| * | | | 72040798 2026-12-10 alneb  wip(api): snapshot pages built in one batch per page, SnapshotPage with a total, cap 500, statement-count test
| * | | | 4fddaab8 2026-12-10 alneb  wip(store): batched detail reads for the snapshot pages (fixed statements per page)
* | | | |   b5ca2046 2026-12-11 alneb  merge: owner answers (read-only flag locks the setting, playlist ownership transfer, deleted-before display text; G-093 → G-129–G-131) (session 012)
|\ \ \ \ \  
| * | | | | 5b455a81 2026-12-11 alneb  docs(scrobbles): how a client shows an import's "deleted before" count; the web import page is G-093
| * | | | | 7fb20554 2026-12-11 alneb  feat(playlists): the owner hands a playlist over (PUT /api/playlists/{id}/owner); scanned playlists stay the oldest admin's
| * | | | | d5c935a7 2026-12-10 alneb  wip: playlist ownership transfer (store, services, API, client-core); gates pending
| * | | | | 20d9e018 2026-12-10 alneb  wip: --read-only-library locks the mode (server_setting_lock, 409, settings.locked); gates pending
| | |_|/ /  
| |/| | |   
* | | | | d1dbff2c 2026-12-11 alneb  docs: history
* | | | | 734f0043 2026-12-11 alneb  docs(audit): ROADMAP carries the owner's order (debt first, shuffle + queue, offline, sort, recent/most played, smart playlists; B designed in parallel) and the vanilla parity list
* | | | | 9f0d7f9a 2026-12-11 alneb  docs: history
* | | | | a5679a53 2026-12-11 alneb  docs(audit): owner-request audit; G-110–G-143 registered; answers written back (MIRROR, SCROBBLES, API-LIBRARY-MODEL, SCHEMA-AUDIT, TUI)
* | | | | 2446dfb9 2026-12-11 alneb  docs: history
* | | | | f0536a32 2026-12-11 alneb  docs(art): owner decided embedded cover always wins, even over a larger sidecar
* | | | | f48ee080 2026-12-11 alneb  docs: history
* | | | |   24041c42 2026-12-11 alneb  merge: embedded cover art + server art cache, ?size= thumbnails (session 012)
|\ \ \ \ \  
| |/ / / /  
|/| | | |   
| * | | | 1706a36b 2026-12-11 alneb  style: rustfmt the files main brought in unformatted (settings, chorus-lb, scrobble likes, tests)
| * | | |   f5c89720 2026-12-10 alneb  merge: main into the cover-art branch (GAPS status table regenerated, both doc trailers kept)
| |\ \ \ \  
| |/ / / /  
|/| | | |   
* | | | | 300c991c 2026-12-10 alneb  docs: history
* | | | |   bf704dc5 2026-12-10 alneb  merge: adapter follow-ups (read-only settings, 409, setRating feelings, deleted_before, chorus-lb behind services) (session 012)
|\ \ \ \ \  
| |_|/ / /  
|/| | | |   
| * | | |   5d552cd1 2026-12-10 alneb  Merge branch 'main' into worktree-agent-ad3605bc848e49473
| |\ \ \ \  
| |/ / / /  
|/| | | |   
| * | | | 3f9c75c3 2026-12-10 alneb  docs: the follow-ups as built (settings API flags, 409, setRating feeling, deleted_before, chorus-lb behind services)
| * | | | 84898ce9 2026-12-10 alneb  test(client-core): the stream-quality exemptions state the real reason
| * | | | 090e427b 2026-12-10 alneb  refactor(lb): chorus-lb reaches the store only through chorus-services
| * | | | 7b7b1125 2026-12-10 alneb  feat(wire): the listen import report carries deleted_before (tombstoned listens)
| * | | | 13c17d4a 2026-12-10 alneb  feat(subsonic): setRating of a song applies Stars::feeling (5 loves, 1 hates)
| * | | | 9354e485 2026-12-10 alneb  fix(api): a playlist-file sync refused by read-only mode is a 409 naming the setting
| * | | | 7aeae6ad 2026-12-10 alneb  feat(api): the admin settings carry library_read_only and playlist_import_at_scan
| | |/ /  
| |/| |   
| | * | 8e7cdd25 2026-12-10 alneb  refactor(server): forwarded_for and open_caches helpers keep serve() under clippy's line limit
| | * | e9f36b28 2026-12-10 alneb  chore(api): openapi + TS client for the cover size parameter
| | * | a5362b82 2026-12-10 alneb  docs(art): COVER-ART.md (precedence, cache, thumbnails, prior art, real-library numbers); API, SUBSONIC, DEPLOY, SETTINGS, ARCHITECTURE, TUI, CREDITS, GAPS G-101/G-102
| | * | 68afb337 2026-12-10 alneb  feat(art): serve cover art embedded in audio files, from a server-side art cache
| |/ /  
|/| |   
* | | d4b4e0e7 2026-12-10 alneb  docs: history
* | | c2d64b04 2026-12-10 alneb  docs: history, session 012 continuation
* | | 3f18d08e 2026-12-10 alneb  style(tui): last clippy semicolon and rustfmt after the art merge
* | | 96a78065 2026-12-10 alneb  style(tui): clippy semicolons after the art merge
* | |   2385a794 2026-12-10 alneb  merge: TUI cover art fixes (Konsole sixel, fast decode/encode, MPRIS art), lyrics + visualiser space (session 012)
|\ \ \  
| |/ /  
|/| |   
| * | d5ddcb1f 2026-12-10 alneb  docs: history
| * | 06becf30 2026-12-10 alneb  docs(tui): cover art - what was wrong (Konsole blacklist, opt-level 0, unbounded work, MPRIS), timings before/after, detection rules; Now playing keeps lyrics and visualiser space; credits
| * | 1f3b3ae6 2026-12-10 alneb  fix(tui): sixel on Konsole with the reason shown, bounded cover work, MPRIS gets the playing cover; lyrics and visualiser space kept on Now playing
| * | d5f85feb 2026-12-10 alneb  build: opt-level 3 for the image/sixel crates in dev builds (cover decode+encode 1.6 s -> ~0.1 s per 1000 px cover in the debug chorus)
| * | 181530a6 2026-12-10 alneb  fix(client-core): covers decoded at most 1024 px, cached with their real extension, load timings logged; MPRIS art as an encoded file:// URL
| * | febd5134 2026-12-10 alneb  style: rustfmt chorus-tui and chorus-client-core (main wasn't fmt-clean after session 012; the gate checks it)
* | | 9ce3031f 2026-12-10 alneb  docs: history
* | | 3c4f5941 2026-12-10 alneb  refactor(subsonic): getAlbumList2 in its own function (dispatch over clippy's 100-line limit after the merge)
* | |   34ac2bca 2026-12-10 alneb  merge: services refactor (adapters reach the store only through chorus-services) + device keys set their own stream quality (session 012)
|\ \ \  
| |/ /  
|/| |   
| * | d43ee627 2026-12-10 alneb  docs: history
| * | d3367a49 2026-12-10 alneb  feat(api): a device key may read and set its own device's stream quality (owner, session 012)
| * |   93324785 2026-12-10 alneb  Merge branch 'main' into services-refactor
| |\ \  
| * | | 573bfd19 2026-12-10 alneb  test(layers): adapters reach the store only through chorus-services; docs: REFACTOR-services as built, ARCHITECTURE, INDEX
| * | | fb049bf4 2026-12-10 alneb  refactor(subsonic): browse, ids, stars and ratings, playlists, stream and cover go through SubsonicState::svc()
| * | | db080424 2026-12-10 alneb  refactor(api): playlists, imports, per-user marks, likes, plays, links, copy pins and rules, sinks, queue and sync go through their services
| * | | e75b6a00 2026-12-10 alneb  refactor(services): playlists (file mirror and imports), per_user, copies, sinks, sync and queue areas; library's Subsonic reads; model re-exports for them
| * | | cdfca1b9 2026-12-10 alneb  refactor(api): curation and manual edits go through their services; batch decisions and multi-field edits stay one transaction each
| * | | 2b0fd845 2026-12-10 alneb  refactor(api): settings and library directories go through the settings service
| * | | d621d3ee 2026-12-10 alneb  refactor(api): library, catalogue and snapshot reads go through the library and catalog services
| * | | 52d094cf 2026-12-10 alneb  refactor(api): accounts, login and pairing go through the accounts service (users, devices, sessions, chorus-auth's store checks)
| * | | 1309a8a0 2026-12-10 alneb  refactor(services): one Services handle with an area per module, ServiceError, the model re-exports; chorus-api reads the store only through ApiState::svc() and maps service errors in one place
* | | | c7338790 2026-12-10 alneb  docs: history
* | | |   431e3c3a 2026-12-10 alneb  merge: gap registry, read-only library mode + scan-time import, new checks, scrobble answers (session 012)
|\ \ \ \  
| |_|/ /  
|/| | |   
| * | | 2a0ea8d9 2026-12-10 alneb  docs: history
| * | | 43ab4950 2026-12-10 alneb  feat(scrobbles): listen tombstones (Q15), MusicBrainz lookups on by default (Q17), text links upgraded by a later MBID/ISRC (Q28), the 5-love/1-hate rating rule (Q16, adapter wiring pending)
| * | | f85db05e 2026-12-10 alneb  test(client-core): the TUI depends only on client-core/domain/wire; every 2xx body decodes (OpenAPI-driven sweep); the offline plan in CLIENT-CORE.md enforced against the parity table
| * | | 7daeadf6 2026-12-10 alneb  feat(library): read-only library mode (one setting + --read-only-library, enforced by a LibraryWrite token every library writer takes) and playlist import at scan time; byte-identical tree test
| * | | d06a731f 2026-12-10 alneb  docs: gap registry (GAPS.md, 91 ids) with a shape-based gate check and generated status table; stale not-built items corrected
| |/ /  
* | | df851994 2026-12-10 alneb  docs: history
* | | 6e65e689 2026-12-10 alneb  feat(tui): cover column hides itself below 90 columns; c shows or hides it (owner, session 012)
* | | ac3b79a6 2026-12-10 alneb  docs: history
* | |   319253c6 2026-12-10 alneb  merge: TUI redesign (session 012): cover column, player bar, hints, popups, touch, explore, settings, MPRIS
|\ \ \  
| |/ /  
|/| |   
| * | 35bfa9aa 2026-12-10 alneb  docs: history
| * | 5d8a84e5 2026-12-10 alneb  docs(tui): the session-012 redesign (cover column, player bar, hints per view, popups, touch, explore, settings, MPRIS), open questions 6 and 8 settled; client-core's new modules; credits
| * | 9945bd13 2026-12-10 alneb  test(client-core): search test builds its Library in one initializer (clippy pedantic)
| * | ba9b0fe2 2026-12-10 alneb  feat(tui): cover column in every view, one player bar, contextual hints, rounded popups, touch and mouse, explore pages, settings, MPRIS
| * | 22a6be25 2026-12-10 alneb  feat(client-core): covers (disk cache, signed fetch), accent from a cover, search online/offline choice, explore pages, account settings, prefs files, MPRIS media keys
|/ /  
* | 2fbf0a8e 2026-12-10 alneb  docs(roadmap): shuffle gets its own design pass
* | 57134cc9 2026-12-10 alneb  docs: history
* | d4cadc2c 2026-12-10 alneb  docs(manual-edits): a playlist's history and undo
* | aafd63f0 2026-12-10 alneb  docs: history
* | 168f6b15 2026-12-10 alneb  feat(playlists): per-playlist history of entry edits with undo (and redo)
* | 4b43b1ba 2026-12-10 alneb  docs: history
* | fdc9783e 2026-12-10 alneb  feat(curation): split what the scanner joined — a recording, an edition or an album (undoable, kept apart)
* |   50f3f28d 2026-12-10 alneb  Merge branch 'worktree-agent-a4a66ddbae0ad62a6'
|\ \  
| * | 1ed0df06 2026-12-10 alneb  (worktree-agent-a4a66ddbae0ad62a6) docs: TUI first slice as built (layout, client-core split, prior art taken, open questions 6-8), client-core session/library/playing, tui-demo.sh in the index, credits
| * | 48c10c9a 2026-12-10 alneb  refactor(client-core,tui): move everything not TUI-specific into client-core
| * | e5562dc4 2026-12-10 alneb  feat(tui): first usable slice: frame, library/queue/now/search views, transport via the player actor, help and devices overlays, tui-demo.sh
| |/  
* | 362fb009 2026-12-10 alneb  docs: history
* | df8fccb3 2026-12-10 alneb  feat(playback): stream quality per person (Wi-Fi and mobile presets) and per-device overrides; Subsonic apps get the mobile preset
* |   0b689306 2026-12-10 alneb  Merge branch 'worktree-agent-aa94c3f916347b84b'
|\ \  
| * | 8ca1ae60 2026-12-10 alneb  (worktree-agent-aa94c3f916347b84b) docs(index): every doc listed (the four API design docs, the plan history files), three scripts added, entries updated to their state (A7)
| * | 36c50429 2026-12-10 alneb  docs(architecture): crate map, diagram and data flows as built (A7); the hexagonal rule as built; perf section corrected
| * | 54103a9b 2026-12-10 alneb  docs(identity): IDENTITY.md marked built / tables only / design only per section (A7); REFACTOR-base-schema §13 corrections applied; private host name removed
| * | 8b061fae 2026-12-10 alneb  docs(store): STORE.md rewritten as built (A7): table groups, keys, journal and undo, hidden rows, library directories, settings, scrobble accounts, playlists, the one-file rule; private paths removed
* | | 4ae3839a 2026-12-10 alneb  docs: history
* | | 1de7196b 2026-12-10 alneb  docs(roadmap): A1–A6 and the schema phase done; A7 started; TUI started early
|/ /  
* | bac9ba48 2026-12-10 alneb  docs: history
* | 7623adaf 2026-12-10 alneb  feat(api): POST /api/playlists/{id}/copy (save a copy); generated playlists answer 403 on entry changes; client-core copy_playlist
* | da379ccd 2026-12-10 alneb  docs: history
* | f2049c0a 2026-12-10 alneb  feat(playlists): deleting a user hands shared playlists to the first editor; generated playlists are read-only, with copy_playlist (store)
* | bcfa51db 2026-12-10 alneb  docs: history
* | 5dcac28d 2026-12-10 alneb  feat(scrobble,playlists): several scrobble accounts per person; playlist files keyed by place
* | 1fba7be8 2026-12-10 alneb  feat(api): listens are named by uuid; Connect names devices by uuid
* | 6b37dfe8 2026-12-10 alneb  feat(schema): apply the schema audit's lists, keys and indexes
|/  
| * fd666c7e 2026-12-13 alneb  (origin/work/merge) Merged tree, round 4
| * fe6358ba 2026-12-13 alneb  Merged tree, round 3
| * 1342aece 2026-12-13 alneb  wip: discovery merged, round 2
| * 3af23515 2026-12-13 alneb  wip: discovery merged onto main
|/  
| * 261d3f22 2026-12-13 alneb  (origin/work/streams) wip: covers on search rows, an album's first year (round 6)
| * 56a1dfeb 2026-12-13 alneb  wip: covers on search rows
| * cdf02a72 2026-12-13 alneb  wip: covers on search rows; an album's first year
| * ee5e6678 2026-12-13 alneb  wip: the gate reports every stage on work branches
| * d87c6041 2026-12-13 alneb  wip: compile fix
| * c268b371 2026-12-13 alneb  wip: compile fixes; CI builds chorusd for work branches
| * 5328cf41 2026-12-13 alneb  wip: web pages, one song whatever its source, albums once
|/  
| * c883bffa 2026-12-13 alneb  (origin/work/discovery) wip: discovery unified, round 4
| * 7eda4ccb 2026-12-13 alneb  wip: whole albums and artists, for CI
| * e3850b80 2026-12-13 alneb  wip: artist photos by name, ratchets paid, for CI
| * 0e965bfe 2026-12-13 alneb  wip: the Discover home, for CI
|/  
| * 4be56623 2026-12-10 dependabot[bot]  (origin/dependabot/cargo/cargo-3e18b63c0e) build(deps): bump the cargo group with 2 updates
|/  
* d65233ac 2026-12-10 alneb  docs: history
* fda26333 2026-12-10 alneb  ci: Atlas's cache design (sccache per crate, cached apt packages, registry layer cache), gate.sh in CI with annotations, thin LTO on main, x86-64-v3 image, Dependabot
* 55bc30a9 2026-12-10 alneb  docs: history
* 87ce4fc9 2026-12-10 alneb  chore: public repository: README, deploy guide, contributing and security notes, CI and container image, private notes split out
* 52ca9cbe 2026-12-10 alneb  feat(playlists): moving the playlist folder moves the playlist files; song paths in playlist files are always relative
* 9d36ec92 2026-12-10 alneb  feat(personal): per-edition copy pins (copy_preference.release_id; PUT/DELETE /api/copy-pins/{recording} take an edition; copy lists say pinned_on)
* d1728b8d 2026-12-10 alneb  docs: history, session 009 log
* b739c98a 2026-12-10 alneb  feat: copy rules; several library directories; the playlist folder setting
* 86703b4e 2026-12-10 alneb  docs: history
* ccec1fcd 2026-12-10 alneb  test: CLI <-> API and API <-> wire parity, mechanized; chorusd settings, jobs, user admin|curate (A6 closed)
* 6ae58a21 2026-12-10 alneb  docs: history
* 820802dd 2026-12-10 alneb  test(client-core): API <-> client layer parity, mechanized; the client methods it found missing
* b5fd0703 2026-12-10 alneb  feat(accounts): disable a user (PUT /api/admin/users/{user}/disabled, chorusd user disable|enable|list)
* 92949eb8 2026-12-10 alneb  docs: history
* 3b175150 2026-12-10 alneb  feat(accounts): users and devices are named by public uuids in the API (UserUid, DeviceUid)
* 95e16dfb 2026-12-10 alneb  docs: history
* 3504f26d 2026-12-10 alneb  docs: history
* d03cf6fb 2026-12-10 alneb  docs: API-FINISH (copy pins); session log
* 773a0c7e 2026-12-10 alneb  feat(personal): copy pins, a user's choice of which copy plays (GET /api/copy-pins, PUT/DELETE /api/copy-pins/{recording})
* 35f09a66 2026-12-10 alneb  docs: history
* 3b7ae439 2026-12-10 alneb  docs: API-FINISH progress (copy pick); session log
* 41014c11 2026-12-10 alneb  feat(store): lossless-first default copy pick (copy.pick_rank)
* 47435612 2026-12-10 alneb  docs: history
* 261c2bf5 2026-12-10 alneb  docs: API-FINISH progress; session log
* 39ebbf1c 2026-12-10 alneb  feat(personal): ratings carry rated_at and are listed by it
* 22ef863a 2026-12-10 alneb  docs: history
* 8e194a97 2026-12-10 alneb  docs: API-FINISH progress; session log
* 6ab1dc4a 2026-12-10 alneb  feat(server): hourly housekeeping (expired sessions purged, unmatched playlist entries re-matched)
* ffdfa1ac 2026-12-10 alneb  docs: history
* 29b84648 2026-12-10 alneb  docs: REFACTOR-library-dirs, the two traps (global missing sweep, relative playlist paths); session log
* 208abf6c 2026-12-10 alneb  docs: history
* 620447e6 2026-12-10 alneb  docs: REFACTOR-library-dirs (settings slice 3 plan, defaults); INDEX; session log
* e6bcc301 2026-12-10 alneb  docs: history
* 7ebdbcf7 2026-12-10 alneb  docs: MIRROR offline search; session log
* 9a041ea6 2026-12-10 alneb  feat(mirror): offline search (Mirror::search), SQLite FTS5 over mirrored albums, recordings and artists
* c47dd6ee 2026-12-10 alneb  docs: history
* 0d2e4fe8 2026-12-10 alneb  docs: SETTINGS slice 2 built; session log
* 58d938b5 2026-12-10 alneb  feat(settings): server settings in the DB (GET/PATCH /api/admin/settings, undo), journaled, applied live
* eb65e2d0 2026-12-10 alneb  docs: history
* dc0f1292 2026-12-10 alneb  docs: INDEX trailer
* 598f2448 2026-12-10 alneb  docs: history
* 48dc8bb6 2026-12-10 alneb  docs: SETTINGS (slice 1 built, the bugs it found); INDEX
* d7a3e6ec 2026-12-10 alneb  docs: history
* e900ca6b 2026-12-10 alneb  docs: session log
* 0ef16902 2026-12-10 alneb  fix(store,mirror): settle never deletes a recording a user touched; a moved default edition is synced; artist profiles follow their albums
* 5b702bc5 2026-12-10 alneb  docs: history
* 1a79fdb1 2026-12-10 alneb  feat(settings): per-user settings (GET/PATCH /api/me/settings), mirrored; "show hidden" honoured by the catalogue reads
* 327bbe21 2026-12-10 alneb  docs: history
* 674c31e3 2026-12-10 alneb  docs: per-user journal (MANUAL-EDITS); session log
* eb066e8e 2026-12-10 alneb  feat(personal): a private journal of a user's own mark changes, each undoable (GET /api/me/journal, POST /api/me/journal/{id}/undo)
* e281fda5 2026-12-10 alneb  docs: history
* 6a0d14fd 2026-12-10 alneb  docs: move a track, credit rules, settle fix (MANUAL-EDITS); session log
* e3452c9e 2026-12-10 alneb  fix(store): settle keeps an uncredited artist a user starred, rated or excluded (hidden), instead of deleting it with the marks
* 2585f734 2026-12-10 alneb  feat(curation): credit rules, splitting or joining printed credits (PUT/GET /api/library/credit-rules), undoable
* 569be7ea 2026-12-10 alneb  feat(curation): move a track to another edition or disc (POST /api/library/tracks/{id}/move), locked and undoable
* 59c99cc5 2026-12-10 alneb  docs: history
* 0e737a58 2026-12-10 alneb  docs: artist merge as built (MANUAL-EDITS, API-CURATION); session log
* a235fff8 2026-12-10 alneb  feat(curation): merge artists by hand (POST /api/merges kind artist), undoable
* 6da475b4 2026-12-10 alneb  docs: history
* 3a156a59 2026-12-10 alneb  feat(curation): pin an album's default edition (PATCH release-groups default_edition), undoable
* dff15198 2026-12-10 alneb  docs: manual edits slice 1 as built; index; session log
* 99ddeb8e 2026-12-10 alneb  feat(curation): manual edits, slice 1 (renames, field overrides, hide lock, copy provenance), each an undoable journal event
* e6e2e8c4 2026-12-10 alneb  docs: mirror outbox and client as built; CLIENT-CORE and ROADMAP point at MIRROR.md
* 4cc8fa0e 2026-12-10 alneb  feat(client-core): Client facade (mirror-first reads, outbox-then-pull sync, freshness); the mirror records when it last synced
* edfb0386 2026-12-10 alneb  feat(mirror): the write outbox (safe offline writes, optimistic, rebased after each sync); client-chosen playlist entry ids
* 0a5b9a79 2026-12-10 alneb  docs: mirror as built; session 008 log
* 366691c4 2026-12-10 alneb  feat(mirror): documents + reference index, bulk snapshot routes, Reads trait, API/mirror parity test
* 2e3baa37 2026-12-10 alneb  style: cargo fmt (drift from the A6 merges)
* 95a33e81 2026-12-09 alneb  docs: mirror redesign (MIRROR.md), with open questions
* a0c923fd 2026-12-09 alneb  docs(roadmap): status per milestone after session 007
* 35a8a0db 2026-12-09 alneb  docs: A6 close-out audit (API-FINISH.md)
* 6b402fe4 2026-12-09 alneb  feat(api): router-wide scope and ownership sweeps; admin browser-only; JSON extractor rejections; survivor uuid in 308; playlist folder import is admin
*   edc2b2ed 2026-12-09 alneb  merge: A6 accounts, devices, sinks, imports and admin routes
|\  
| * 2e35e5f5 2026-12-09 alneb  fix(api): admin routes clippy-clean after rebase; per_user uses store_call; chorusd serve split (ports helper, beside_db)
| * a935d2a3 2026-12-09 alneb  feat(api): accounts, devices, sinks, imports and admin routes (A6): /api/me password+logout, /api/devices, /api/admin/{users,devices,sinks,playlist-files/sync}, /api/sinks (LB token, Last.fm web-auth, enable/disable/remove/retry), /api/imports (multipart, background), /api/playlists/imports; ports seam; client-core calls; web client regenerated
* | 623e724e 2026-12-09 alneb  docs: session log (three A6 merges, owner answers)
* |   dbc19b41 2026-12-09 alneb  merge: A6 curation routes (reviews, history/undo, merges, scans, stats, jobs, curate grant)
|\ \  
| * | 2b6a20f2 2026-12-09 alneb  feat(api): curation routes green: admin test credential, clippy fixes, prior-art credits
| * | 38979473 2026-12-09 alneb  feat(api): curation openapi (LibraryEntity component, snapshot), web client regenerated, API-CURATION.md
| * |   26d5de06 2026-12-09 alneb  merge main into curation branch
| |\ \  
| * | | b8e3ec48 2026-12-09 alneb  test(store): journal reads, undo refusals, inbox and job counts; sqlx data
| * | | ab870b96 2026-12-09 alneb  wip(api): curation routes, curate grant, journal reads, scan handle (unverified checkpoint)
* | | |   048b229b 2026-12-09 alneb  merge: A6 library reads on the new model (release groups, editions, copies, credits, artist profile, /stream/copies)
|\ \ \ \  
| |_|_|/  
|/| | |   
| * | | b436e240 2026-12-09 alneb  feat(web): regenerated client for the library-model routes; docs: API-LIBRARY-MODEL.md, credits; clippy fixes
| * | | 16b0b53f 2026-12-09 alneb  feat(api): library-model routes (release groups, editions, recordings, copies, artist profiles), /stream/copies/{id}, client-core calls, tests
| * | | 978bc79c 2026-12-09 alneb  feat(store): library-model catalog reads; sqlx data
| * | |   f55f44e0 2026-12-09 alneb  Merge branch 'main' into worktree-agent-a8fc14d692e9a0eb1
| |\ \ \  
| | | |/  
| | |/|   
| * | | 555caa59 2026-12-09 alneb  wip(api): library model catalog reads (domain, store, wire, api draft)
| * | | 1d5d29a3 2026-12-09 alneb  feat(domain): Copy entity marker with CopyId/CopyUid and HasUid (copies never merge)
* | | | e12344ca 2026-12-09 alneb  docs: owner answers on Subsonic createPlaylist, user settings table, stars ids-only
* | | |   8e385847 2026-12-09 alneb  merge: A6 per-user marks (stars, ratings, exclusions) and Subsonic playlists
|\ \ \ \  
| * | | | 7e0b9390 2026-12-09 alneb  feat(api): unique operation ids (playlist handlers use main's explicit ids); web client regenerated with uuid branding (generator and client.ts as on main); subsonic: need_device helper, clippy clean; per-user doc: clients and OpenAPI section
| * | | | 478fb191 2026-12-09 alneb  feat(client-core): stars, ratings, exclusions calls (StarOn, MarkOn); openapi: path enums as components, personal tag; per-user design doc
| * | | | ac305f6f 2026-12-09 alneb  feat(api): per-user marks (A6): /api/stars, /api/ratings, /api/exclusions by {kind}/{uuid}; Subsonic playlists (getPlaylists, getPlaylist, createPlaylist, updatePlaylist, deletePlaylist; pl-<uuid> ids); store: stars list, star_release_group, playlist created_at, EntryFacts::hints
| | |_|/  
| |/| |   
* | | | b7f242f5 2026-12-09 alneb  build: capped.sh caps the build cache on disk (CAP_TARGET_GB, default 40); owner decisions: mirror covers all reads, safe offline writes, post-merge order
| |_|/  
|/| |   
* | | cc2901f4 2026-12-09 alneb  docs: session log (client parity, mirror decision, agents resumed)
* | | 27d16c26 2026-12-09 alneb  feat(client): client-core playlist calls; web client regenerated with branded uuid ids; unique operationIds (test); owner decisions: clients updated per feature, mirror parity by test
| |/  
|/|   
* | feeec250 2026-12-09 alneb  docs: history
* | b809f4cd 2026-12-09 alneb  feat(api): deleting a playlist folder keeps or deletes its contents (?contents=keep|delete, keep by default); standing rule: every feature ships with its API
|/  
* a142d7e9 2026-12-09 alneb  docs: history
* d3d588e5 2026-12-09 alneb  feat(api): playlist routes (A6 step 2): list/create/get/patch/delete, entries add/move/remove/match, members, folders, deleted imports; NotAllowed (403) for role refusals; folder names unique at the top level too; shared playable-track lookup
* 378ab57b 2026-12-09 alneb  docs: history
* 5393ce4e 2026-12-09 alneb  feat(store): playlist reads and folder edits the routes need: one playlist with its owner's name, members, move a playlist, rename/move/delete folders (contents move up, cycles refused, files below re-revisioned); typed uids on playlist and entry rows
* 998efa7e 2026-12-09 alneb  docs: history
* 439e87d5 2026-12-09 alneb  feat(api): public uuids for every library entity and playlist (A6 step 1): Uid<T> beside Id<T>, merged-away ids answer 308 or follow silently, retired uuids for deletes, Subsonic ar-/al-/tr-<uuid>, client mirror keyed by uuid; coverage audit and playlist route plan in API-SURFACE
* 2da2f30b 2026-12-09 alneb  docs: history
* 4205997e 2026-12-09 alneb  fix(playlists): files other players read right (no #EXTINF for file-less entries, locations re-based per file), Jellyfin-style rewrites keep ids and file-less entries; research/12 players
* 17b47a7c 2026-12-09 alneb  docs: history
* 53336945 2026-12-09 alneb  feat(playlists): a deleted import stays deleted (tombstones per source path and URI), chorusd playlist deleted|restore
* 83176927 2026-12-09 alneb  docs: history
* b80550b0 2026-12-09 alneb  feat(playlists): import playlists where they are (JSPF/XSPF/M3U8, ListenBrainz lists as external), chorusd playlist import|sync, the mirror in serve; entries paired by identity; FAT-folded path and name fixes from the owner's files (A5 done)
* 1ace249f 2026-12-09 alneb  docs: history
* 856081f8 2026-12-09 alneb  feat(services): two-way playlist file sync: atomic M3U8/XSPF writes, outside edits read back, conflicts keep every entry, renames move files (A5 exit test)
* 3b776235 2026-12-09 alneb  docs: history
* 96f0283f 2026-12-09 alneb  feat(store): playlist mirror bookkeeping: entry facts, file rows with hash+revision, apply an outside file edit (A5 slice 3); Tree::Playlists
* b555f66f 2026-12-09 alneb  docs: history
* d269a225 2026-12-09 alneb  test(services): read the owner's real ListenBrainz playlists (54 files, opt-in); research/11 measured
* 714be0da 2026-12-09 alneb  docs: history
* 2ba115a3 2026-12-09 alneb  feat(services): playlist file formats: M3U8 with #EXTCHORUS ids, XSPF via the xspf crate, JSPF (ListenBrainz shapes) (A5 slice 2)
* b9508fd8 2026-12-09 alneb  docs: history
* 61d3daa6 2026-12-09 alneb  feat(store): playlists in the DB: folders, ordered entries (fractional keys), members with viewer/editor roles, unmatched entries kept (A5 slice 1); MBID/ISRC lookups read external_id
* f0c94cde 2026-12-09 alneb  docs: history
* d6987fe5 2026-12-09 alneb  docs: inherit + review measured on homeserver (folder splits 3 -> 1); A5 crate survey (research/11); shared playlists answered
* 11d73597 2026-12-09 alneb  docs: history
* 84fb1b49 2026-12-09 alneb  feat(store): tagless files join their folder's album (release merge) with a review item to confirm; reject undoes it (owner: inherit + review)
* d55340e6 2026-12-09 alneb  docs: history
* 9dd15765 2026-12-09 alneb  feat: A4: stars on release groups, plays on the copy heard + recording, ratings and exclusions (Subsonic setRating/userRating); merges move them; the folder rule re-measured
* 144f448b 2026-12-09 alneb  docs: history
* 728f3d42 2026-12-09 alneb  docs: A3 measured on the real library; the A6 API surface and its scopes (curate: admins, grantable)
* ced2cfda 2026-12-09 alneb  docs: history
* 81367a29 2026-12-09 alneb  feat(store): decide a review item: accept merges as the owner (undoable), reject keeps the pair apart; both become match labels (A3)
* 3c147b47 2026-12-09 alneb  docs: history
* e891a91f 2026-12-09 alneb  feat(store): the folder rule never replaces a title someone chose; plan the curation API in A6
* 23b7531e 2026-12-09 alneb  docs: history
* f34effce 2026-12-09 alneb  feat(store): one folder, one album: titles that differ by a leading [year] or 'Album Artist - ' are one release (A3)
* 3fc0effe 2026-12-09 alneb  docs: history
* 4203f816 2026-12-09 alneb  feat(identity): differing ISRCs merge by name and length only with a remaster word in the song or album title (A3)
* b39f33e9 2026-12-09 alneb  docs: history
* b8773540 2026-12-09 alneb  feat(store): merges with journal, redirects and undo; ISRC evidence; the identify stage (A3 slice 2)
* 610edaee 2026-12-09 alneb  docs: history
* 34c8de62 2026-12-09 alneb  feat(domain): title decorations, merge rules, provenance from the path (A3 slice 1)
* 4689fac7 2026-12-09 alneb  docs: history
* 8daaae38 2026-12-09 alneb  feat(store): the remaining base tables, no behaviour yet (A2 slice 6)
* b7fb155c 2026-12-09 alneb  docs: history
* bb49b9b4 2026-12-09 alneb  feat(store): release groups, media and printed tracks (A2 slice 5)
* 0c1994f2 2026-12-09 alneb  docs: history
* bf82f8e8 2026-12-09 alneb  fix(scanner): raw tags keep unknown keys in WavPack/APE/MPC/WAV/AIFF and iTunes © keys
* 162014ad 2026-12-09 alneb  docs: history
* 15e4798a 2026-12-09 alneb  refactor(store): shared artist credits (A2 slice 4)
* fe8d2393 2026-12-09 alneb  docs: history
* 6c3d2c1f 2026-12-09 alneb  feat(scanner): keep every version of every file's raw tags (A2 slice 3c)
* 3ee67d16 2026-12-09 alneb  docs: history
* 0759bcc1 2026-12-09 alneb  feat(store): missing files hide their recordings instead of deleting them (A2 slice 3b)
* e4384491 2026-12-09 alneb  docs: history
* 9aae1f40 2026-12-09 alneb  refactor(store): local_file becomes library_root + file + copy (A2 slice 3a)
* 4c59d11a 2026-12-09 alneb  docs: history
* 395aae96 2026-12-09 alneb  feat(store): public uuids, name-keyed artist aliases, tag_key as evidence (A2 slice 2)
* 843e283c 2026-12-09 alneb  docs: history
* 21e1be92 2026-12-09 alneb  refactor(store): fold migrations 0002–0006 into 0001 (A2 slice 1)
* f471eff0 2026-12-09 alneb  docs(refactor): A2 slice plan
* 3e6e3fe4 2026-12-09 alneb  docs: history
* 0f80ca0c 2026-12-09 alneb  feat(domain): name keys and artist-credit splitter; scanner reads every tag value (A1)
* ec6e3cfb 2026-12-09 alneb  docs: Kaggle Spotify metadata layout, on-the-fly use, non-commercial licences
* 46515269 2026-12-09 alneb  docs: history
* c3c18061 2026-12-09 alneb  docs(research/10): local models for the organiser on the N100
* a3971e3a 2026-12-09 alneb  docs: history
* 60d68de1 2026-12-09 alneb  docs(roadmap): what others already did with the Spotify scrape
* 8d1145f7 2026-12-09 alneb  docs: history
* 1265c08e 2026-12-09 alneb  docs(roadmap): Spotify scrape, training (grey area) vs runtime lookup
* e5c1714c 2026-12-09 alneb  docs: history
* 03f8aa97 2026-12-09 alneb  docs(roadmap): owner's answers (deploy after TUI, PWA phone client), Spotify scrape note
* 3b9093d8 2026-12-09 alneb  docs: history
* 998f3b27 2026-12-09 alneb  docs: ROADMAP.md, the working order after session 005's decisions
* 05d8e381 2026-12-09 alneb  docs(refactor): scorer hooks (features, scorer version, match_label)
* 99a51624 2026-12-09 alneb  docs: owner's answers to the base schema's open questions
* f4a1de8b 2026-12-09 alneb  docs: history
* 0c3b2b08 2026-12-09 alneb  docs: base schema refactor design for review; INDEX; session log
* 3102354b 2026-12-09 alneb  docs(research/09): part A (MusicBrainz, Discogs, AcoustID, ISRC; measured on real data)
* 4797cbf5 2026-12-09 alneb  docs(research/09): part B (beets, Picard, Lidarr, Navidrome, Roon, playlist formats)
* 56aa22a2 2026-12-09 alneb  docs(research/09): identity prior art, part C (owner code, chorus today, crates)
* a4c29aa7 2026-12-09 alneb  docs: session-005 crash recovery, build memory note
* d3146345 2026-12-09 alneb  fix(audio): clamp decoder output to full scale and survive a decoder panic
* 6923d821 2026-12-09 alneb  docs(research): real-library identity measurements (read-only scan of homeserver)
* d0d98caf 2026-12-09 alneb  docs(plan): owner reorders: base schema, server discovery, TUI, then the rest
* 069dc95b 2026-12-09 alneb  docs(identity): versions grouped in the UI, counted separately
* 61853476 2026-12-09 alneb  docs: identity proposal (formats, editions, artist graph), M5 tagger requirements
* f64c4565 2026-12-09 alneb  fix(client-core): read only device_login from /api/auth/methods
* 254b6197 2026-12-09 alneb  refactor: chorus-wire crate shares the API's DTOs between server and client-core
* 8ef5238c 2026-12-09 alneb  docs: session 005 answers (opus, terminal, lyrics, order)
* b276af2f 2026-12-09 alneb  docs: owner answers every M2 open question (session 005)
* de00b81c 2026-12-09 alneb  docs: owner answers M3 and M2 open questions (session 005)
* 26fc263b 2026-12-09 alneb  feat(client-core): symphonia + libopus + cpal audio engine
* 0bb27cd7 2026-12-09 alneb  docs: update HISTORY.md
* 8b9b24d9 2026-12-09 alneb  docs: update HISTORY.md
* e7ea81d7 2026-12-09 alneb  docs(plan): M3 progress
* 6e0d3c2d 2026-12-09 alneb  docs: update HISTORY.md
* bd7f3015 2026-12-09 alneb  docs(m3): Opus decision (bundled libopus behind the decoder seam), pure-Rust candidates; audio backend status
* 190a8f61 2026-12-09 alneb  docs: update HISTORY.md
* 1de9199a 2026-12-09 alneb  feat(client-core): queue sync with intent replay (provisional) and the Chorus Connect client
* f03606bf 2026-12-09 alneb  docs: update HISTORY.md
* b8a95d87 2026-12-09 alneb  test(api): keyset assertions in their own helper (clippy too_many_lines)
* 838549a4 2026-12-09 alneb  docs: update HISTORY.md
* b4ab3ac4 2026-12-09 alneb  feat(api,client-core): keyset paging for full copies (after/next on artists, albums, tracks)
* 157062ef 2026-12-09 alneb  docs: update HISTORY.md
* ffaf2909 2026-12-09 alneb  docs: update HISTORY.md
* 5730fe0a 2026-12-09 alneb  docs: update HISTORY.md
* 3b456e9d 2026-12-09 alneb  docs: update HISTORY.md
* 6abd3211 2026-12-09 alneb  feat(client-core): API client, SQLite mirror + sync engine, player actor with fake backend, play-event outbox
* 8ed56c08 2026-12-09 alneb  fix(store,api): log Release changes when a surviving release's track list changes; TrackDto.recording
* c3463755 2026-12-09 alneb  docs: update HISTORY.md
* f8b11b60 2026-12-09 alneb  docs(m3): prior art (research/07), CLIENT-CORE.md and TUI.md designs with open questions
* 11c42b3b 2026-12-09 alneb  docs: update HISTORY.md
* a9700c99 2026-12-09 alneb  docs: update HISTORY.md
* b3df283b 2026-12-09 alneb  docs: M2 night hardening (commit table, FindCache in Linking, status, session log)
* 46698f49 2026-12-09 alneb  docs: update HISTORY.md
* f918678e 2026-12-09 alneb  perf(harness): chorus-perf --mode scrobbles; M2 measured at 100k
* 40917248 2026-12-09 alneb  perf(store): migration 0006 and a cheaper unlinked report
* 0ff2066f 2026-12-09 alneb  fix(outbox): pass again at once while a pass is full
* e73bbbfa 2026-12-09 alneb  docs: update HISTORY.md
* 9f42b62d 2026-12-09 alneb  perf(import): resolve each distinct text once per import (FindCache)
* 37fa4e29 2026-12-09 alneb  fix(plays): a play holds at most 1000 events across requests
* 0a0f9aa0 2026-12-09 alneb  docs: update HISTORY.md
* 6c3b672f 2026-12-09 alneb  fix(musicbrainz): a long Retry-After pauses lookups (clamped to 1 h) instead of holding the gate
* b040cf67 2026-12-09 alneb  docs: update HISTORY.md
* cd3d739a 2026-12-09 alneb  fix(providers): bounded answers and capped import items
* 2e94e367 2026-12-09 alneb  docs: update HISTORY.md
* 5b6dd5c1 2026-12-09 alneb  docs: update HISTORY.md
* ef4e9eeb 2026-12-09 alneb  docs: M2 night review — findings table, ingress time rule, open questions 21–26
* 5557703a 2026-12-09 alneb  docs: update HISTORY.md
* fcb11d07 2026-12-09 alneb  fix(listenbrainz): a huge X-RateLimit-Reset-In saturates instead of overflowing
* e94b7899 2026-12-09 alneb  docs: update HISTORY.md
* ed72cbbb 2026-12-09 alneb  fix(outbox): one failed request settles the user's other batches without sending them
* 3b260eb4 2026-12-09 alneb  docs: update HISTORY.md
* 2af525c8 2026-12-09 alneb  fix(scrobbles): refuse listen times a clock can't have at every ingress; no overflow on huge heard or duration
* a828172d 2026-12-09 alneb  docs: update HISTORY.md
* 72da0282 2026-12-09 alneb  fix(likes): the relink sweep respects a person's "keep unlinked"
* 07dea608 2026-12-09 alneb  fix(musicbrainz): space requests from the previous answer, not the previous send
* a5f1f1f3 2026-12-09 alneb  docs: update HISTORY.md
* 23f5c7f9 2026-12-09 alneb  docs: update HISTORY.md
* 6e2469c7 2026-12-09 alneb  docs: update HISTORY.md
* 7a807697 2026-12-09 alneb  docs: MusicBrainz matching and link management (SCROBBLES prior art, scoring, cache, link tools, failure modes, open questions 17-20; API, STORE, SINKS-IMPORTS, PLAN, CREDITS, INDEX, memory)
* aa2cf75d 2026-12-09 alneb  feat(scrobbles): MusicBrainz resolver step (off by default) and link management
* eaf8960e 2026-12-09 alneb  docs: update HISTORY.md
* 46f76175 2026-12-09 alneb  docs: update HISTORY.md
* 95b7223d 2026-12-09 alneb  docs: likes and deletes (SCROBBLES.md prior art, model, typed outbox jobs, ingress, failure modes, open questions 12-16; SUBSONIC, SINKS-IMPORTS, API, PLAN, ARCHITECTURE, CREDITS, INDEX, project memory)
* d81c7463 2026-12-08 alneb  docs: update HISTORY.md
* f114749e 2026-12-08 alneb  test: likes and deletes end to end: native API test; e2e with the real chorusd (star → one LB feedback + one Last.fm love, unstar → removed, deleted listen → one LB delete-listen, Last.fm untouched)
* d0d4e599 2026-12-08 alneb  docs: update HISTORY.md
* ec455fc7 2026-12-08 alneb  scrobbles: likes and deletes ingress: LB recording-feedback, get-feedback and delete-listen; Last.fm track.love/unlove; native /api/likes and DELETE /api/listens/{id} (OpenAPI blessed, TS regenerated)
* 6721a63d 2026-12-08 alneb  docs: update HISTORY.md
* 06e0da4f 2026-12-08 alneb  scrobbles: likes (love/hate per recording, migration 0004), Subsonic star/unstar/getStarred2 and starred fields, likes and listen deletes mirrored through the outbox as typed jobs (LB feedback, Last.fm love/unlove, LB delete-listen)
* 808e5cca 2026-12-08 alneb  docs: update HISTORY.md
* 4a51f178 2026-12-08 alneb  docs: update HISTORY.md
* f4051f2d 2026-12-08 alneb  docs: sink accounts and forwarding (SCROBBLES.md), SINKS-IMPORTS open questions trimmed, DEPLOY (LB token, Last.fm API account), CREDITS, INDEX, ARCHITECTURE, PLAN, project memory; session log
* c671bbac 2026-12-08 alneb  docs: update HISTORY.md
* e32fd774 2026-12-08 alneb  test: end-to-end chorusd against mock ListenBrainz and Last.fm (forwarding once, outage and retry, revoked token held without requests, idempotent import, clean shutdown)
* b5519af2 2026-12-08 alneb  docs: update HISTORY.md
* 79b63652 2026-12-08 alneb  server: forward listens to each user's ListenBrainz/Last.fm account (AccountSink over the core's ScrobbleSink), outbox and now-playing tasks, chorusd sink and import commands, relink after scans
* 9c2802c6 2026-12-08 alneb  docs: update HISTORY.md
* ce3a7f43 2026-12-08 alneb  store+auth: sink accounts (migration 0003) with credentials sealed under the server key; claim only enabled sinks; outbox wake, now-playing forwarding seam, relink sweep; Last.fm poll_session
* 3d5450a9 2026-12-08 alneb  docs: update HISTORY.md
*   f0c00bc4 2026-12-08 alneb  merge: auth follow-ups (forwarded-for from trusted proxies, OIDC return_to), LB/Last.fm sinks, history importers
|\  
| * 2fe79edd 2026-12-08 alneb  docs: SINKS-IMPORTS.md — how the per-account clients meet the core's per-service ScrobbleSink (adapter in chorus-server; owner question)
| * d4aa6faa 2026-12-08 alneb  test: oidc-e2e.sh checks return_to against Dex (login from /pair lands back on /pair?code=…); PASS
| * bdd9a3cd 2026-12-08 alneb  providers: ListenBrainz and Last.fm scrobble sinks, streaming history importers
| * ab02d63a 2026-12-08 alneb  auth: client address behind trusted proxies (--forwarded-for-from) and OIDC return_to
* | 99b1d171 2026-12-08 alneb  docs: update HISTORY.md
* | a68b82e4 2026-12-08 alneb  docs: M2 scrobbles core in ARCHITECTURE, PLAN status, CREDITS, INDEX, SUBSONIC, project memory; session log
|/  
* 32b7dd86 2026-12-08 alneb  docs: update HISTORY.md
* 399d988d 2026-12-08 alneb  ingress: ListenBrainz /1/ (submit-listens, validate-token, user listens + playing-now) and Last.fm 2.0 (getMobileSession, track.scrobble, updateNowPlaying) in chorus-lb, mounted by chorusd; Subsonic scrobble records listens and now playing; POST /api/plays + GET /api/listens (OpenAPI blessed, TS regenerated); device_for_api_key shared; SCROBBLES.md ingress, setup, failure modes, open questions
* c32092e1 2026-12-08 alneb  docs: update HISTORY.md
* e2e4e6f9 2026-12-08 alneb  services: scrobble use cases (submit, library_listen, play_events with split listens, now playing), resolver v1 (MBID, ISRC, normalised text; MusicBrainz seam), outbox worker over a ScrobbleSink trait; dedup also by artist+title and by pre-resolved links; store test-util fixtures
* 50ce1b44 2026-12-08 alneb  docs: update HISTORY.md
* 02e79365 2026-12-08 alneb  store: migration 0002_scrobbles (play, play_event, listen, listen_link, scrobble_sink, outbox, sink_ack); play events judged in the write tx, listens deduped by same_listen, per-key links with change log, outbox claim/settle/release with acks
* d64b3e3a 2026-12-08 alneb  docs: update HISTORY.md
* e67c511b 2026-12-08 alneb  domain: M2 scrobble model: PlayEvent/PlayId/EventSeq, judge (heard-time rule + Maloja split), ListenText/ListenOrigin/NewListen, same_listen dedup, LinkMethod/Link, outbox Delivery state machine; property tests; SCROBBLES.md prior art + model
* a74781f8 2026-12-08 alneb  docs: update HISTORY.md
* c0ec92d1 2026-12-08 alneb  docs: update HISTORY.md
* e574ba3a 2026-12-08 alneb  docs: update HISTORY.md
* 312d80bd 2026-12-08 alneb  docs: M1 wrap-up: real-library scan and OIDC e2e on the squashed schema
* 7301c69d 2026-12-08 alneb  docs: update HISTORY.md
* 1378778e 2026-12-08 alneb  store: squash M1 migrations 0001-0010 into 0001_schema.sql (verified identical schema, 37 objects); perf rerun after auth: all budgets met
* 6b09648d 2026-12-08 alneb  docs: update HISTORY.md
* 7378ff69 2026-12-08 alneb  docs: session 004 (agents resumed, device logins merged); web UI milestone references M7→M6
* b64d30b0 2026-12-08 alneb  auth: device logins after rebase onto main: Identity claims, UserRow.generation, --auth-mode in the e2e, a deterministic forged-signature test; gate and oidc-device-e2e PASS
* ed048983 2026-12-08 alneb  auth: device logins: native pairing (RFC 8628 shape), IdP device flow + ID-token exchange, chorus login
* cdc734ca 2026-12-08 alneb  docs: update HISTORY.md
* 7697a36e 2026-12-08 alneb  docs: auth deployment modes built, password login, review fixes, failure modes and prior art (AUTH, DEPLOY, ARCHITECTURE, ADR 0006, PLAN, CREDITS)
* 3928ad89 2026-12-08 alneb  docs: update HISTORY.md
* 019470b3 2026-12-08 alneb  auth: security review fixes 2-9 and hardening (OIDC state cookie, link by preferred_username only behind --oidc-link-existing in one tx, absolute session lifetime, user logout + user generation for signed URLs, WebSocket Origin check, logout wakes sockets, generic errors, constant /rest work, loopback-only insecure cookies)
* 624bf51b 2026-12-08 alneb  docs: update HISTORY.md
* b8a1ced5 2026-12-08 alneb  auth: password login for --auth-mode local (argon2id, dummy-hash verify, per-user+peer limit), POST /auth/login, POST /api/auth/token, chorusd user passwd, web login form
* a2611136 2026-12-08 alneb  docs: update HISTORY.md
* c228586b 2026-12-08 alneb  docs: update HISTORY.md
* a1193992 2026-12-08 alneb  docs: update HISTORY.md
* d24eee1d 2026-12-08 alneb  docs: update HISTORY.md
* 28760361 2026-12-08 alneb  plan: M5 designed from scratch (coldstore as inspiration); swap M6 (web UI) and M7 (Atlas plugin)
* fd6080ce 2026-12-08 alneb  docs: update HISTORY.md
* 8629c084 2026-12-08 alneb  auth: deployment modes (--auth-mode local|oidc|oidc-gated|proxy-header) replace --gate; GET /api/auth/methods; web entry asks it
* 8eb14568 2026-12-08 alneb  docs: update HISTORY.md
* 3dabe3cd 2026-12-08 alneb  docs: update HISTORY.md
* 3fe02876 2026-12-08 alneb  auth: device last_seen_at on every device auth path (bearer, Subsonic apiKey/legacy, signed URLs), at most one write a minute; shown in device list
* c1a40ebb 2026-12-08 alneb  docs: update HISTORY.md
* c71a1885 2026-12-08 alneb  docs: auth deployment modes (local, oidc, oidc-gated, proxy-header) and session 004 log
* efbe5128 2026-12-08 alneb  docs: update HISTORY.md
* 2fad2f94 2026-12-08 alneb  search: read the library as packed JSON rows (sqlx fetch 550 -> 110 ms); memory budget 256 MiB PSS (owner)
* 1468be26 2026-12-08 alneb  docs: update HISTORY.md
* 7e83fc5d 2026-12-08 alneb  M1: exact importance-ranked search in memory (chorus-search), FTS5 dropped
* 1b031a87 2026-12-08 alneb  docs: update HISTORY.md
* 830ed2ed 2026-12-08 alneb  build: fat LTO release profile (22.6 -> 15.0 MB, latency unchanged)
* f8ecd813 2026-12-08 alneb  docs: update HISTORY.md
* 19b4f6a9 2026-12-08 alneb  perf: meet every 100k budget (ids-first browse, sync PK walk, PSS memory)
* bd3a9f87 2026-12-08 alneb  docs: HISTORY.md
* 3f8dcf9c 2026-12-08 alneb  M1: perf harness — synthetic 100k library + budget runner against the real chorusd binary
* bf9b287b 2026-12-08 alneb  docs: HISTORY.md
* 72aa3a40 2026-12-08 alneb  M1: OpenAPI 3.1 for the native API + generated TypeScript client with branded ids
| * c45d27a2 2026-12-09 alneb  (worktree-agent-adacff18f3b4140cc, worktree-agent-a5bfdf9ed11e4b854) docs: A6 close-out audit (API-FINISH.md)
| * 2ec8521a 2026-12-09 alneb  feat(api): router-wide scope and ownership sweeps; admin browser-only; JSON extractor rejections; survivor uuid in 308; playlist folder import is admin
| *   c5a358f3 2026-12-09 alneb  merge: A6 accounts, devices, sinks, imports and admin routes
| |\  
| | * 75c43d5d 2026-12-09 alneb  fix(api): admin routes clippy-clean after rebase; per_user uses store_call; chorusd serve split (ports helper, beside_db)
| | * 36325055 2026-12-09 alneb  feat(api): accounts, devices, sinks, imports and admin routes (A6): /api/me password+logout, /api/devices, /api/admin/{users,devices,sinks,playlist-files/sync}, /api/sinks (LB token, Last.fm web-auth, enable/disable/remove/retry), /api/imports (multipart, background), /api/playlists/imports; ports seam; client-core calls; web client regenerated
| * | 7981d6dc 2026-12-09 alneb  docs: session log (three A6 merges, owner answers)
| * |   8285b73d 2026-12-09 alneb  merge: A6 curation routes (reviews, history/undo, merges, scans, stats, jobs, curate grant)
| |\ \  
| | * | bee4d6bd 2026-12-09 alneb  feat(api): curation routes green: admin test credential, clippy fixes, prior-art credits
| | * | 416f2e26 2026-12-09 alneb  feat(api): curation openapi (LibraryEntity component, snapshot), web client regenerated, API-CURATION.md
| | * |   18f1b9de 2026-12-09 alneb  merge main into curation branch
| | |\ \  
| | * | | 0d86a685 2026-12-09 alneb  test(store): journal reads, undo refusals, inbox and job counts; sqlx data
| | * | | 5176cacd 2026-12-09 alneb  wip(api): curation routes, curate grant, journal reads, scan handle (unverified checkpoint)
| * | | |   ceaf2888 2026-12-09 alneb  merge: A6 library reads on the new model (release groups, editions, copies, credits, artist profile, /stream/copies)
| |\ \ \ \  
| | |_|_|/  
| |/| | |   
| | * | | 8a9d9464 2026-12-09 alneb  feat(web): regenerated client for the library-model routes; docs: API-LIBRARY-MODEL.md, credits; clippy fixes
| | * | | 44d08e59 2026-12-09 alneb  feat(api): library-model routes (release groups, editions, recordings, copies, artist profiles), /stream/copies/{id}, client-core calls, tests
| | * | | 7d13b695 2026-12-09 alneb  feat(store): library-model catalog reads; sqlx data
| | * | |   ab1b9af3 2026-12-09 alneb  Merge branch 'main' into worktree-agent-a8fc14d692e9a0eb1
| | |\ \ \  
| | | | |/  
| | | |/|   
| | * | | 8ff3a882 2026-12-09 alneb  wip(api): library model catalog reads (domain, store, wire, api draft)
| | * | | b19835bc 2026-12-09 alneb  feat(domain): Copy entity marker with CopyId/CopyUid and HasUid (copies never merge)
| * | | | b70e0ef9 2026-12-09 alneb  docs: owner answers on Subsonic createPlaylist, user settings table, stars ids-only
| * | | |   c0868803 2026-12-09 alneb  merge: A6 per-user marks (stars, ratings, exclusions) and Subsonic playlists
| |\ \ \ \  
| | * | | | 1b606695 2026-12-09 alneb  feat(api): unique operation ids (playlist handlers use main's explicit ids); web client regenerated with uuid branding (generator and client.ts as on main); subsonic: need_device helper, clippy clean; per-user doc: clients and OpenAPI section
| | * | | | 7e8d718a 2026-12-09 alneb  feat(client-core): stars, ratings, exclusions calls (StarOn, MarkOn); openapi: path enums as components, personal tag; per-user design doc
| | * | | | 8d3bd95d 2026-12-09 alneb  feat(api): per-user marks (A6): /api/stars, /api/ratings, /api/exclusions by {kind}/{uuid}; Subsonic playlists (getPlaylists, getPlaylist, createPlaylist, updatePlaylist, deletePlaylist; pl-<uuid> ids); store: stars list, star_release_group, playlist created_at, EntryFacts::hints
| | | |_|/  
| | |/| |   
| * | | | 56c0f788 2026-12-09 alneb  build: capped.sh caps the build cache on disk (CAP_TARGET_GB, default 40); owner decisions: mirror covers all reads, safe offline writes, post-merge order
| | |_|/  
| |/| |   
| * | | f847486f 2026-12-09 alneb  docs: session log (client parity, mirror decision, agents resumed)
| * | | abe8f537 2026-12-09 alneb  feat(client): client-core playlist calls; web client regenerated with branded uuid ids; unique operationIds (test); owner decisions: clients updated per feature, mirror parity by test
| | |/  
| |/|   
| * | e9ff05ac 2026-12-09 alneb  docs: history
| * | c9da99b6 2026-12-09 alneb  feat(api): deleting a playlist folder keeps or deletes its contents (?contents=keep|delete, keep by default); standing rule: every feature ships with its API
| |/  
| * e7d25d8b 2026-12-09 alneb  docs: history
| * b26b7b13 2026-12-09 alneb  feat(api): playlist routes (A6 step 2): list/create/get/patch/delete, entries add/move/remove/match, members, folders, deleted imports; NotAllowed (403) for role refusals; folder names unique at the top level too; shared playable-track lookup
| * 66596ae2 2026-12-09 alneb  docs: history
| * 93510fd0 2026-12-09 alneb  feat(store): playlist reads and folder edits the routes need: one playlist with its owner's name, members, move a playlist, rename/move/delete folders (contents move up, cycles refused, files below re-revisioned); typed uids on playlist and entry rows
| * 2ec64b52 2026-12-09 alneb  docs: history
| * a426ad7a 2026-12-09 alneb  feat(api): public uuids for every library entity and playlist (A6 step 1): Uid<T> beside Id<T>, merged-away ids answer 308 or follow silently, retired uuids for deletes, Subsonic ar-/al-/tr-<uuid>, client mirror keyed by uuid; coverage audit and playlist route plan in API-SURFACE
| * 29bfa83c 2026-12-09 alneb  docs: history
| * 6662c8ac 2026-12-09 alneb  fix(playlists): files other players read right (no #EXTINF for file-less entries, locations re-based per file), Jellyfin-style rewrites keep ids and file-less entries; research/12 players
| * 34cba601 2026-12-09 alneb  docs: history
| * fd6f760b 2026-12-09 alneb  feat(playlists): a deleted import stays deleted (tombstones per source path and URI), chorusd playlist deleted|restore
| * f89c7a80 2026-12-09 alneb  docs: history
| * a071e39d 2026-12-09 alneb  feat(playlists): import playlists where they are (JSPF/XSPF/M3U8, ListenBrainz lists as external), chorusd playlist import|sync, the mirror in serve; entries paired by identity; FAT-folded path and name fixes from the owner's files (A5 done)
| * b90b106c 2026-12-09 alneb  docs: history
| * eba3719a 2026-12-09 alneb  feat(services): two-way playlist file sync: atomic M3U8/XSPF writes, outside edits read back, conflicts keep every entry, renames move files (A5 exit test)
| * 7bf4fdb9 2026-12-09 alneb  docs: history
| * b78e1b9d 2026-12-09 alneb  feat(store): playlist mirror bookkeeping: entry facts, file rows with hash+revision, apply an outside file edit (A5 slice 3); Tree::Playlists
| * b76d9e2d 2026-12-09 alneb  docs: history
| * 7a2a6619 2026-12-09 alneb  test(services): read the owner's real ListenBrainz playlists (54 files, opt-in); research/11 measured
| * 1424b29e 2026-12-09 alneb  docs: history
| * 40560aac 2026-12-09 alneb  feat(services): playlist file formats: M3U8 with #EXTCHORUS ids, XSPF via the xspf crate, JSPF (ListenBrainz shapes) (A5 slice 2)
| * 346c97ab 2026-12-09 alneb  docs: history
| * e2c57110 2026-12-09 alneb  feat(store): playlists in the DB: folders, ordered entries (fractional keys), members with viewer/editor roles, unmatched entries kept (A5 slice 1); MBID/ISRC lookups read external_id
| * 03b167d9 2026-12-09 alneb  docs: history
| * ff172f9b 2026-12-09 alneb  docs: inherit + review measured on homeserver (folder splits 3 -> 1); A5 crate survey (research/11); shared playlists answered
| * 043a597c 2026-12-09 alneb  docs: history
| * 0435b467 2026-12-09 alneb  feat(store): tagless files join their folder's album (release merge) with a review item to confirm; reject undoes it (owner: inherit + review)
| * f32ea951 2026-12-09 alneb  docs: history
| * 46daec0f 2026-12-09 alneb  feat: A4: stars on release groups, plays on the copy heard + recording, ratings and exclusions (Subsonic setRating/userRating); merges move them; the folder rule re-measured
| * 5148ed43 2026-12-09 alneb  docs: history
| * a0c6bbf1 2026-12-09 alneb  docs: A3 measured on the real library; the A6 API surface and its scopes (curate: admins, grantable)
| * 42b85d5a 2026-12-09 alneb  docs: history
| * 2f50e6c6 2026-12-09 alneb  feat(store): decide a review item: accept merges as the owner (undoable), reject keeps the pair apart; both become match labels (A3)
| * 7988e4c0 2026-12-09 alneb  docs: history
| * 8a34e224 2026-12-09 alneb  feat(store): the folder rule never replaces a title someone chose; plan the curation API in A6
| * f2cf1392 2026-12-09 alneb  docs: history
| * 851bdb6a 2026-12-09 alneb  feat(store): one folder, one album: titles that differ by a leading [year] or 'Album Artist - ' are one release (A3)
| * a6a5bb33 2026-12-09 alneb  docs: history
| * 303c9442 2026-12-09 alneb  feat(identity): differing ISRCs merge by name and length only with a remaster word in the song or album title (A3)
| * 6156552a 2026-12-09 alneb  docs: history
| * 478ff7ac 2026-12-09 alneb  feat(store): merges with journal, redirects and undo; ISRC evidence; the identify stage (A3 slice 2)
| * ad62479d 2026-12-09 alneb  docs: history
| * ed0f3e97 2026-12-09 alneb  feat(domain): title decorations, merge rules, provenance from the path (A3 slice 1)
| * 4e850dfc 2026-12-09 alneb  docs: history
| * 4a233f02 2026-12-09 alneb  feat(store): the remaining base tables, no behaviour yet (A2 slice 6)
| * 76e54e00 2026-12-09 alneb  docs: history
| * ba9a3e3d 2026-12-09 alneb  feat(store): release groups, media and printed tracks (A2 slice 5)
| * 63df2910 2026-12-09 alneb  docs: history
| * e56d9ad7 2026-12-09 alneb  fix(scanner): raw tags keep unknown keys in WavPack/APE/MPC/WAV/AIFF and iTunes © keys
| * 895fc064 2026-12-09 alneb  docs: history
| * 10bf74ff 2026-12-09 alneb  refactor(store): shared artist credits (A2 slice 4)
| * f6de1681 2026-12-09 alneb  docs: history
| * 96d9124c 2026-12-09 alneb  feat(scanner): keep every version of every file's raw tags (A2 slice 3c)
| * afef252e 2026-12-09 alneb  docs: history
| * 0a4088db 2026-12-09 alneb  feat(store): missing files hide their recordings instead of deleting them (A2 slice 3b)
| * 3cb18944 2026-12-09 alneb  docs: history
| * 32caddad 2026-12-09 alneb  refactor(store): local_file becomes library_root + file + copy (A2 slice 3a)
| * 3a6d5b3d 2026-12-09 alneb  docs: history
| * bb8ca680 2026-12-09 alneb  feat(store): public uuids, name-keyed artist aliases, tag_key as evidence (A2 slice 2)
| * c13c26ed 2026-12-09 alneb  docs: history
| * f832d43d 2026-12-09 alneb  refactor(store): fold migrations 0002–0006 into 0001 (A2 slice 1)
| * 98da40b9 2026-12-09 alneb  docs(refactor): A2 slice plan
| * 07519205 2026-12-09 alneb  docs: history
| * 0ea56c53 2026-12-09 alneb  feat(domain): name keys and artist-credit splitter; scanner reads every tag value (A1)
| * 4586d008 2026-12-09 alneb  docs: Kaggle Spotify metadata layout, on-the-fly use, non-commercial licences
| * 030d4ed9 2026-12-09 alneb  docs: history
| * edcbad35 2026-12-09 alneb  docs(research/10): local models for the organiser on the N100
| * cff98fa2 2026-12-09 alneb  docs: history
| * ab4a0eb4 2026-12-09 alneb  docs(roadmap): what others already did with the Spotify scrape
| * e212dfbe 2026-12-09 alneb  docs: history
| * d6b2b2e2 2026-12-09 alneb  docs(roadmap): Spotify scrape, training (grey area) vs runtime lookup
| * 43d55879 2026-12-09 alneb  docs: history
| * e3b1d541 2026-12-09 alneb  docs(roadmap): owner's answers (deploy after TUI, PWA phone client), Spotify scrape note
| * ee177498 2026-12-09 alneb  docs: history
| * 2343ab55 2026-12-09 alneb  docs: ROADMAP.md, the working order after session 005's decisions
| * f6c6e594 2026-12-09 alneb  docs(refactor): scorer hooks (features, scorer version, match_label)
| * 123193da 2026-12-09 alneb  docs: owner's answers to the base schema's open questions
| * 583e75bc 2026-12-09 alneb  docs: history
| * 572b67ba 2026-12-09 alneb  docs: base schema refactor design for review; INDEX; session log
| * baa45bef 2026-12-09 alneb  docs(research/09): part A (MusicBrainz, Discogs, AcoustID, ISRC; measured on real data)
| * 0a1d34a8 2026-12-09 alneb  docs(research/09): part B (beets, Picard, Lidarr, Navidrome, Roon, playlist formats)
| * 45539d9b 2026-12-09 alneb  docs(research/09): identity prior art, part C (owner code, chorus today, crates)
| * 842a68cd 2026-12-09 alneb  docs: session-005 crash recovery, build memory note
| * dca0d740 2026-12-09 alneb  fix(audio): clamp decoder output to full scale and survive a decoder panic
| * d9d4548c 2026-12-09 alneb  docs(research): real-library identity measurements (read-only scan of homeserver)
| * 7f1a2c70 2026-12-09 alneb  docs(plan): owner reorders: base schema, server discovery, TUI, then the rest
| * fd45572f 2026-12-09 alneb  docs(identity): versions grouped in the UI, counted separately
| * 2ba90494 2026-12-09 alneb  docs: identity proposal (formats, editions, artist graph), M5 tagger requirements
| * e0476464 2026-12-09 alneb  fix(client-core): read only device_login from /api/auth/methods
| * f6bacc07 2026-12-09 alneb  refactor: chorus-wire crate shares the API's DTOs between server and client-core
| * c449ea91 2026-12-09 alneb  docs: session 005 answers (opus, terminal, lyrics, order)
| * c7e65d21 2026-12-09 alneb  docs: owner answers every M2 open question (session 005)
| * 0b497eaf 2026-12-09 alneb  docs: owner answers M3 and M2 open questions (session 005)
| * f47c6511 2026-12-09 alneb  feat(client-core): symphonia + libopus + cpal audio engine
| * d1bc2e46 2026-12-09 alneb  docs: update HISTORY.md
| * bd2627a6 2026-12-09 alneb  docs: update HISTORY.md
| * cb2e17bf 2026-12-09 alneb  docs(plan): M3 progress
| * ada3844c 2026-12-09 alneb  docs: update HISTORY.md
| * 6ef26907 2026-12-09 alneb  docs(m3): Opus decision (bundled libopus behind the decoder seam), pure-Rust candidates; audio backend status
| * 1c57c10f 2026-12-09 alneb  docs: update HISTORY.md
| * 1f719e7c 2026-12-09 alneb  feat(client-core): queue sync with intent replay (provisional) and the Chorus Connect client
| * 023c85f1 2026-12-09 alneb  docs: update HISTORY.md
| * b55ab239 2026-12-09 alneb  test(api): keyset assertions in their own helper (clippy too_many_lines)
| * 6f90ea8d 2026-12-09 alneb  docs: update HISTORY.md
| * 264a5106 2026-12-09 alneb  feat(api,client-core): keyset paging for full copies (after/next on artists, albums, tracks)
| * c56e34ba 2026-12-09 alneb  docs: update HISTORY.md
| * 164d466b 2026-12-09 alneb  docs: update HISTORY.md
| * 6ed52060 2026-12-09 alneb  docs: update HISTORY.md
| * d1ab6041 2026-12-09 alneb  docs: update HISTORY.md
| * b686a5b5 2026-12-09 alneb  feat(client-core): API client, SQLite mirror + sync engine, player actor with fake backend, play-event outbox
| * 7dedd0db 2026-12-09 alneb  fix(store,api): log Release changes when a surviving release's track list changes; TrackDto.recording
| * 42562da4 2026-12-09 alneb  docs: update HISTORY.md
| * f426bad6 2026-12-09 alneb  docs(m3): prior art (research/07), CLIENT-CORE.md and TUI.md designs with open questions
| * 271f3fe6 2026-12-09 alneb  docs: update HISTORY.md
| * 336bd58f 2026-12-09 alneb  docs: update HISTORY.md
| * 47e8d363 2026-12-09 alneb  docs: M2 night hardening (commit table, FindCache in Linking, status, session log)
| * 4495f5bb 2026-12-09 alneb  docs: update HISTORY.md
| * f4aa185e 2026-12-09 alneb  perf(harness): chorus-perf --mode scrobbles; M2 measured at 100k
| * 1f395107 2026-12-09 alneb  perf(store): migration 0006 and a cheaper unlinked report
| * 54c7b4bc 2026-12-09 alneb  fix(outbox): pass again at once while a pass is full
| * 9de3ec9b 2026-12-09 alneb  docs: update HISTORY.md
| * 87f277c9 2026-12-09 alneb  perf(import): resolve each distinct text once per import (FindCache)
| * 3a3bf686 2026-12-09 alneb  fix(plays): a play holds at most 1000 events across requests
| * e30cbbb3 2026-12-09 alneb  docs: update HISTORY.md
| * cf821070 2026-12-09 alneb  fix(musicbrainz): a long Retry-After pauses lookups (clamped to 1 h) instead of holding the gate
| * de541303 2026-12-09 alneb  docs: update HISTORY.md
| * 0954f4c8 2026-12-09 alneb  fix(providers): bounded answers and capped import items
| * 197e3892 2026-12-09 alneb  docs: update HISTORY.md
| * 8d22f8cd 2026-12-09 alneb  docs: update HISTORY.md
| * 064161f8 2026-12-09 alneb  docs: M2 night review — findings table, ingress time rule, open questions 21–26
| * 69a0eb80 2026-12-09 alneb  docs: update HISTORY.md
| * 8075abfa 2026-12-09 alneb  fix(listenbrainz): a huge X-RateLimit-Reset-In saturates instead of overflowing
| * a00ebaad 2026-12-09 alneb  docs: update HISTORY.md
| * f4d05b24 2026-12-09 alneb  fix(outbox): one failed request settles the user's other batches without sending them
| * caa61aaf 2026-12-09 alneb  docs: update HISTORY.md
| * 491a3a3e 2026-12-09 alneb  fix(scrobbles): refuse listen times a clock can't have at every ingress; no overflow on huge heard or duration
| * f97b2dd2 2026-12-09 alneb  docs: update HISTORY.md
| * 6a3c978e 2026-12-09 alneb  fix(likes): the relink sweep respects a person's "keep unlinked"
| * 7f19421c 2026-12-09 alneb  fix(musicbrainz): space requests from the previous answer, not the previous send
| * 17a7f1f1 2026-12-09 alneb  docs: update HISTORY.md
| * b5bb1ccb 2026-12-09 alneb  docs: update HISTORY.md
| * d801b712 2026-12-09 alneb  docs: update HISTORY.md
| * 6e3f176b 2026-12-09 alneb  docs: MusicBrainz matching and link management (SCROBBLES prior art, scoring, cache, link tools, failure modes, open questions 17-20; API, STORE, SINKS-IMPORTS, PLAN, CREDITS, INDEX, memory)
| * 91409511 2026-12-09 alneb  feat(scrobbles): MusicBrainz resolver step (off by default) and link management
| * fc97dc06 2026-12-09 alneb  docs: update HISTORY.md
| * 870591b7 2026-12-09 alneb  docs: update HISTORY.md
| * e7558b43 2026-12-09 alneb  docs: likes and deletes (SCROBBLES.md prior art, model, typed outbox jobs, ingress, failure modes, open questions 12-16; SUBSONIC, SINKS-IMPORTS, API, PLAN, ARCHITECTURE, CREDITS, INDEX, project memory)
| * ec7ddcf2 2026-12-08 alneb  docs: update HISTORY.md
| * 87e10010 2026-12-08 alneb  test: likes and deletes end to end: native API test; e2e with the real chorusd (star → one LB feedback + one Last.fm love, unstar → removed, deleted listen → one LB delete-listen, Last.fm untouched)
| * c6525146 2026-12-08 alneb  docs: update HISTORY.md
| * aad63541 2026-12-08 alneb  scrobbles: likes and deletes ingress: LB recording-feedback, get-feedback and delete-listen; Last.fm track.love/unlove; native /api/likes and DELETE /api/listens/{id} (OpenAPI blessed, TS regenerated)
| * 7ddb3f8e 2026-12-08 alneb  docs: update HISTORY.md
| * 84d35b5f 2026-12-08 alneb  scrobbles: likes (love/hate per recording, migration 0004), Subsonic star/unstar/getStarred2 and starred fields, likes and listen deletes mirrored through the outbox as typed jobs (LB feedback, Last.fm love/unlove, LB delete-listen)
| * e4d0320a 2026-12-08 alneb  docs: update HISTORY.md
| * 29a5302c 2026-12-08 alneb  docs: update HISTORY.md
| * c738db03 2026-12-08 alneb  docs: sink accounts and forwarding (SCROBBLES.md), SINKS-IMPORTS open questions trimmed, DEPLOY (LB token, Last.fm API account), CREDITS, INDEX, ARCHITECTURE, PLAN, project memory; session log
| * 3776b8dc 2026-12-08 alneb  docs: update HISTORY.md
| * 9b9209d7 2026-12-08 alneb  test: end-to-end chorusd against mock ListenBrainz and Last.fm (forwarding once, outage and retry, revoked token held without requests, idempotent import, clean shutdown)
| * 363b0a68 2026-12-08 alneb  docs: update HISTORY.md
| * ce709ae5 2026-12-08 alneb  server: forward listens to each user's ListenBrainz/Last.fm account (AccountSink over the core's ScrobbleSink), outbox and now-playing tasks, chorusd sink and import commands, relink after scans
| * 6eac25da 2026-12-08 alneb  docs: update HISTORY.md
| * 7f4d6bed 2026-12-08 alneb  store+auth: sink accounts (migration 0003) with credentials sealed under the server key; claim only enabled sinks; outbox wake, now-playing forwarding seam, relink sweep; Last.fm poll_session
| * 8f544301 2026-12-08 alneb  docs: update HISTORY.md
| *   43195a7d 2026-12-08 alneb  merge: auth follow-ups (forwarded-for from trusted proxies, OIDC return_to), LB/Last.fm sinks, history importers
| |\  
| | * 8614e324 2026-12-08 alneb  docs: SINKS-IMPORTS.md — how the per-account clients meet the core's per-service ScrobbleSink (adapter in chorus-server; owner question)
| | * 22102580 2026-12-08 alneb  test: oidc-e2e.sh checks return_to against Dex (login from /pair lands back on /pair?code=…); PASS
| | * 83a08929 2026-12-08 alneb  providers: ListenBrainz and Last.fm scrobble sinks, streaming history importers
| | * 8e291af1 2026-12-08 alneb  auth: client address behind trusted proxies (--forwarded-for-from) and OIDC return_to
| * | b77edfbe 2026-12-08 alneb  docs: update HISTORY.md
| * | d21759a6 2026-12-08 alneb  docs: M2 scrobbles core in ARCHITECTURE, PLAN status, CREDITS, INDEX, SUBSONIC, project memory; session log
| |/  
| * bf45e219 2026-12-08 alneb  docs: update HISTORY.md
| * be194c10 2026-12-08 alneb  ingress: ListenBrainz /1/ (submit-listens, validate-token, user listens + playing-now) and Last.fm 2.0 (getMobileSession, track.scrobble, updateNowPlaying) in chorus-lb, mounted by chorusd; Subsonic scrobble records listens and now playing; POST /api/plays + GET /api/listens (OpenAPI blessed, TS regenerated); device_for_api_key shared; SCROBBLES.md ingress, setup, failure modes, open questions
| * eb8df94d 2026-12-08 alneb  docs: update HISTORY.md
| * 37e27a30 2026-12-08 alneb  services: scrobble use cases (submit, library_listen, play_events with split listens, now playing), resolver v1 (MBID, ISRC, normalised text; MusicBrainz seam), outbox worker over a ScrobbleSink trait; dedup also by artist+title and by pre-resolved links; store test-util fixtures
| * 6d4c2901 2026-12-08 alneb  docs: update HISTORY.md
| * 687245ad 2026-12-08 alneb  store: migration 0002_scrobbles (play, play_event, listen, listen_link, scrobble_sink, outbox, sink_ack); play events judged in the write tx, listens deduped by same_listen, per-key links with change log, outbox claim/settle/release with acks
| * 0ef15798 2026-12-08 alneb  docs: update HISTORY.md
| * 777fe157 2026-12-08 alneb  domain: M2 scrobble model: PlayEvent/PlayId/EventSeq, judge (heard-time rule + Maloja split), ListenText/ListenOrigin/NewListen, same_listen dedup, LinkMethod/Link, outbox Delivery state machine; property tests; SCROBBLES.md prior art + model
| * 6259b5d6 2026-12-08 alneb  docs: update HISTORY.md
| * e84f2bc0 2026-12-08 alneb  docs: update HISTORY.md
| * 32e310f7 2026-12-08 alneb  docs: update HISTORY.md
| * 9e605270 2026-12-08 alneb  docs: M1 wrap-up: real-library scan and OIDC e2e on the squashed schema
| * 9aa24b5a 2026-12-08 alneb  docs: update HISTORY.md
| * 44ec6d32 2026-12-08 alneb  store: squash M1 migrations 0001-0010 into 0001_schema.sql (verified identical schema, 37 objects); perf rerun after auth: all budgets met
| * 2fef0b78 2026-12-08 alneb  docs: update HISTORY.md
| * 9afe2143 2026-12-08 alneb  docs: session 004 (agents resumed, device logins merged); web UI milestone references M7→M6
| * 00594676 2026-12-08 alneb  auth: device logins after rebase onto main: Identity claims, UserRow.generation, --auth-mode in the e2e, a deterministic forged-signature test; gate and oidc-device-e2e PASS
| * e7d9d915 2026-12-08 alneb  auth: device logins: native pairing (RFC 8628 shape), IdP device flow + ID-token exchange, chorus login
| * f3761c74 2026-12-08 alneb  docs: update HISTORY.md
| * ec8a2bd9 2026-12-08 alneb  docs: auth deployment modes built, password login, review fixes, failure modes and prior art (AUTH, DEPLOY, ARCHITECTURE, ADR 0006, PLAN, CREDITS)
| * a49949fd 2026-12-08 alneb  docs: update HISTORY.md
| * 1790c8f7 2026-12-08 alneb  auth: security review fixes 2-9 and hardening (OIDC state cookie, link by preferred_username only behind --oidc-link-existing in one tx, absolute session lifetime, user logout + user generation for signed URLs, WebSocket Origin check, logout wakes sockets, generic errors, constant /rest work, loopback-only insecure cookies)
| * 6c3b6d1c 2026-12-08 alneb  docs: update HISTORY.md
| * 36f9cd15 2026-12-08 alneb  auth: password login for --auth-mode local (argon2id, dummy-hash verify, per-user+peer limit), POST /auth/login, POST /api/auth/token, chorusd user passwd, web login form
| * 288bcbb5 2026-12-08 alneb  docs: update HISTORY.md
| * eb9f8fd1 2026-12-08 alneb  docs: update HISTORY.md
| * c36cfa8e 2026-12-08 alneb  docs: update HISTORY.md
| * 15459901 2026-12-08 alneb  docs: update HISTORY.md
| * 99a3f77d 2026-12-08 alneb  plan: M5 designed from scratch (coldstore as inspiration); swap M6 (web UI) and M7 (Atlas plugin)
| * de3af599 2026-12-08 alneb  docs: update HISTORY.md
| * df93cf29 2026-12-08 alneb  auth: deployment modes (--auth-mode local|oidc|oidc-gated|proxy-header) replace --gate; GET /api/auth/methods; web entry asks it
| * c7ab476a 2026-12-08 alneb  docs: update HISTORY.md
| * cbc8fcf5 2026-12-08 alneb  docs: update HISTORY.md
| * e0ac8f97 2026-12-08 alneb  auth: device last_seen_at on every device auth path (bearer, Subsonic apiKey/legacy, signed URLs), at most one write a minute; shown in device list
| * 5473df1c 2026-12-08 alneb  docs: update HISTORY.md
| * 06160828 2026-12-08 alneb  docs: auth deployment modes (local, oidc, oidc-gated, proxy-header) and session 004 log
| * 5a8e63ee 2026-12-08 alneb  docs: update HISTORY.md
| * ba688bb1 2026-12-08 alneb  search: read the library as packed JSON rows (sqlx fetch 550 -> 110 ms); memory budget 256 MiB PSS (owner)
| * 29773082 2026-12-08 alneb  docs: update HISTORY.md
| * 7436cd0b 2026-12-08 alneb  M1: exact importance-ranked search in memory (chorus-search), FTS5 dropped
| * 3d34a248 2026-12-08 alneb  docs: update HISTORY.md
| * 2a03c73d 2026-12-08 alneb  build: fat LTO release profile (22.6 -> 15.0 MB, latency unchanged)
| * 31716b35 2026-12-08 alneb  docs: update HISTORY.md
| * cb2c8268 2026-12-08 alneb  perf: meet every 100k budget (ids-first browse, sync PK walk, PSS memory)
| * e0403d36 2026-12-08 alneb  docs: HISTORY.md
| * 4c618041 2026-12-08 alneb  M1: perf harness — synthetic 100k library + budget runner against the real chorusd binary
| * 06825110 2026-12-08 alneb  docs: HISTORY.md
| * ed60e56c 2026-12-08 alneb  M1: OpenAPI 3.1 for the native API + generated TypeScript client with branded ids
|/  
* 168a40e5 2026-12-08 alneb  docs: HISTORY.md
* 3c483299 2026-12-08 alneb  M1: Chorus Connect — versioned per-user queue (REST, 409 on stale) and live hub on the events socket
* 71abd4ad 2026-12-08 alneb  docs: HISTORY.md
* 31950a73 2026-12-08 alneb  M1: sync — /api/sync cursors over the change log, /api/events WebSocket push
* 4e2c348b 2026-12-08 alneb  docs: HISTORY.md
* eac8e1be 2026-12-08 alneb  M1: native library API with signed stream/cover URLs; shared playback; cold start fixed
* 98a3bd92 2026-12-08 alneb  docs: HISTORY.md
* 75703cca 2026-12-08 alneb  M1: Authelia gate modes (Remote-User only from a trusted proxy, never cross-site)
* 8bc42b74 2026-12-08 alneb  docs: HISTORY.md
* 644bba7b 2026-12-08 alneb  M1: OIDC login, sessions, chorus-api with typed Authed<S> extractor
* f54aa172 2026-12-08 alneb  docs: HISTORY.md
* 245f7c90 2026-12-08 alneb  M1: device auth (hashed API keys, derived app passwords, signed URLs, scopes)
* 7d3db396 2026-12-08 alneb  docs: HISTORY.md
* 29e75641 2026-12-08 alneb  M1: stream transcoding with a disk cache (Opus/MP3, maxBitRate, format, timeOffset)
* e97fb1be 2026-12-08 alneb  docs: HISTORY.md
* f529103d 2026-12-08 alneb  M1: FTS5 search (accents ignored, prefix-as-you-type, trigger-maintained)
* aaff5121 2026-12-08 alneb  docs: HISTORY.md
* f4c79fe9 2026-12-08 alneb  M1: OpenSubsonic first cut (chorusd serve)
* f19477cf 2026-12-08 alneb  docs: HISTORY.md
* 44e2a88c 2026-12-08 alneb  M1: browse read models (artists, albums, tracks, search, best file, cover folder)
* 53baff41 2026-12-08 alneb  docs: HISTORY.md
* ebd37ced 2026-12-08 alneb  docs: HISTORY.md
* 39634329 2026-12-08 alneb  M1: store + scanner
* 5f49854e 2026-12-08 alneb  docs: HISTORY.md
* 352f71c2 2026-12-08 alneb  M0 complete: owner's design decisions recorded (server-side album colour, Inter only, ambient on Now Playing + album, 4 presets)
* e140d474 2026-12-08 alneb  docs: HISTORY.md
* 5b5bb616 2026-12-08 alneb  M0: deploy survey, design study (DESIGN-UI + research 06), strict web skeleton in the gate
* 62a42e54 2026-12-08 alneb  docs: HISTORY.md
* 1cbbd17b 2026-12-08 alneb  M0: chorus foundations: workspace, chorus-domain types, gate, merged plan, research, ADRs
```

## Commits with stats

### 9cc4456f — fix: a picture that can't be fetched now is asked for again, an empty library folder keeps its songs, a new list replaces the whole queue; the queue shows what played before; the browser starts songs on the device that plays

- Author: alneb
- Date: 2026-12-16

 crates/chorus-domain/src/queue.rs                  | 24 ++++++--
 crates/chorus-domain/src/queue/tests.rs            | 21 ++++++-
 crates/chorus-services/src/metadata/pictures.rs    | 69 ++++++++++++++--------
 .../chorus-services/src/metadata/pictures_tests.rs | 22 +++++++
 crates/chorus-services/src/scanner.rs              | 11 +++-
 crates/chorus-services/src/scans.rs                |  5 ++
 docs/GAPS.md                                       | 10 ++--
 docs/api/openapi.json                              |  4 +-
 docs/design/API-CURATION.md                        | 13 ++--
 docs/design/CONNECT.md                             |  2 +-
 docs/design/SHUFFLE.md                             | 11 ++--
 web/src/lib/player/browser.svelte.ts               | 17 +++++-
 web/src/lib/player/queue.ts                        |  5 +-
 web/src/lib/player/queued.svelte.ts                |  1 +
 web/src/lib/player/types.ts                        |  3 +
 web/src/lib/ui/Cover.svelte                        | 17 +++++-
 web/src/lib/ui/UpNext.svelte                       | 37 +++++++++++-
 17 files changed, 210 insertions(+), 62 deletions(-)

### 4d80d1d6 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 28 +++++++++++++++++++++++-----
 1 file changed, 23 insertions(+), 5 deletions(-)

### 4f91ceb0 — fix(app): a song picked for another, paused device always starts there, also when it is the song it stood on

- Author: alneb
- Date: 2026-12-15

 apps/chorus/src/player.rs | 13 ++++++++-----
 1 file changed, 8 insertions(+), 5 deletions(-)

### 70c7f2c8 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 2133 ++++++++++++++++++++++++++++++++++++++-----------------
 1 file changed, 1476 insertions(+), 657 deletions(-)

### 6a760e5d — Merge main: identification and Tidy up

- Author: alneb
- Date: 2026-12-15

### 605000bf — ci: one version of the cache action

- Author: alneb
- Date: 2026-12-15

 .github/workflows/app.yml | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)

### a4dc63cb — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 267 ++++++++++++++++++++++++++++++++++++++++++++++++--------
 1 file changed, 232 insertions(+), 35 deletions(-)

### 0839f1f7 — fix(client-core): albums listed without the server also before a default edition is settled; clippy; ci: the phone build keeps Gradle's downloads

- Author: alneb
- Date: 2026-12-15

 .github/workflows/app.yml             |  7 +++++++
 crates/chorus-api/src/sync.rs         | 11 +++++------
 crates/chorus-client-core/src/flat.rs | 16 +++++++++-------
 3 files changed, 21 insertions(+), 13 deletions(-)

### 29da7e82 — test(api): a replaced connection is still the player

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/tests/it/connect.rs | 16 ++++++++++++++++
 1 file changed, 16 insertions(+)

### e54d5522 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 279 +++++++++++++++++++++++++++++++++++++++-----------------
 1 file changed, 195 insertions(+), 84 deletions(-)

### 6533c520 — Merge main: the watcher, the extractor and the covers after their review

- Author: alneb
- Date: 2026-12-15

### f07e0e27 — fix(identity): a concert is never merged with a studio take by length; an expired question can be asked again, and one nobody judged stays open

- Author: alneb
- Date: 2026-12-15

 ...a6c09cae0fba199e43b3f0410dcf24a2cd5209248d.json |  38 +++++
 ...abf3508b6bac576d69614d49b07114039cadf523a.json} |   4 +-
 ...95de2c3956dee1bc5f438ff8dd04d4f5fe8e9e44f2.json |  12 ++
 ...572760b4f22a4680d762a602aea4a20eca03787994.json |  12 --
 ...c4c47c3465c8055f785e7e5bc9c4d0f9a63939dec.json} |   4 +-
 crates/chorus-client-core/src/journal.rs           |  11 +-
 crates/chorus-domain/src/identity.rs               | 155 +++++++++++++-----
 crates/chorus-domain/src/title.rs                  |   2 +-
 .../chorus-domain/tests/it/catalogue_link_cases.rs |   2 +-
 crates/chorus-metadata/src/rules/mod.rs            |  11 +-
 crates/chorus-metadata/src/rules/recording.rs      |   2 +-
 crates/chorus-services/src/scrobble/links_tests.rs |   2 +-
 crates/chorus-store/src/identify.rs                | 175 ++++++++++++++++-----
 docs/REFACTOR-identification.md                    |   6 +-
 docs/api/openapi.json                              |  15 ++
 web/src/lib/api/schema.ts                          |   3 +
 web/src/lib/questions.test.ts                      |   3 +-
 web/src/lib/questions.ts                           |   1 +
 web/src/lib/tidy.ts                                |   1 +
 19 files changed, 353 insertions(+), 106 deletions(-)

### 5d0bb779 — docs: Connect by turns, the apps without a server, the system's player; prior art; gaps closed

- Author: alneb
- Date: 2026-12-15

 docs/CREDITS.md                      |  9 ++++
 docs/GAPS.md                         | 22 +++++-----
 docs/INDEX.md                        |  4 +-
 docs/REFACTOR-connect.md             | 42 +++++++++++++++++++
 docs/design/APP.md                   | 11 +++--
 docs/design/CLIENT-CORE.md           | 26 +++++++-----
 docs/design/CONNECT.md               | 81 ++++++++++++++++++++++--------------
 docs/design/MIRROR.md                |  8 ++++
 docs/design/WEB.md                   |  4 +-
 docs/research/21-connect-sessions.md | 20 +++++++++
 10 files changed, 168 insertions(+), 59 deletions(-)

### f8677d0a — refactor(web): what both players show of the queue, once

- Author: alneb
- Date: 2026-12-15

 web/src/lib/player/browser.svelte.ts | 44 ++++++++++++++++--------------------
 web/src/lib/player/core.svelte.ts    | 17 ++++----------
 web/src/lib/player/queued.svelte.ts  | 14 ++++++++++++
 3 files changed, 38 insertions(+), 37 deletions(-)

### 315c88ba — Merge main: the server review's fixes, per-playlist sort memory

- Author: alneb
- Date: 2026-12-15

### a64375c7 — feat(web): Connect by turns in the browser and the app's page: claims and answered handoffs, what was asked shown at once, a steady position, failures said; what is kept on this device and its offline states; server: a replaced connection hasn't left

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/sync.rs                 |   3 +
 crates/chorus-client-core/src/connect/view.rs |   2 +-
 crates/chorus-services/src/connect.rs         |   4 +-
 crates/chorus-services/src/connect/session.rs |  21 ++-
 crates/chorus-services/src/connect/tests.rs   |   3 +-
 docs/api/openapi.json                         | 231 +++++++++++++++++++++++++-
 web/src/Shell.svelte                          |   2 +
 web/src/lib/api/schema.ts                     |  74 ++++++++-
 web/src/lib/live.svelte.ts                    |  48 +++++-
 web/src/lib/offline.svelte.ts                 |  30 +++-
 web/src/lib/player/browser.svelte.ts          | 159 ++++++++++++++----
 web/src/lib/player/core.svelte.ts             | 110 ++++++++----
 web/src/lib/player/playhead.test.ts           |  49 ++++++
 web/src/lib/player/playhead.ts                |  58 +++++++
 web/src/lib/player/queue.ts                   |  13 +-
 web/src/lib/player/seat.test.ts               |  33 ++++
 web/src/lib/player/seat.ts                    |  72 ++++++++
 web/src/lib/player/types.ts                   |   9 +
 web/src/lib/player/wish.svelte.ts             |  29 ++++
 web/src/lib/ui/Load.svelte                    |   7 +-
 web/src/lib/ui/Offline.svelte                 |  29 ++++
 web/src/lib/ui/PlayerBar.svelte               |  11 +-
 web/src/lib/ui/SongTable.svelte               |  11 ++
 web/src/lib/ui/actions.ts                     |   4 +-
 web/src/lib/ui/devices.test.ts                |  18 +-
 web/src/lib/ui/devices.ts                     |  26 ++-
 web/src/lib/ui/settings/ThisDevice.svelte     |  71 +++++++-
 web/src/pages/Album.svelte                    |  10 +-
 web/src/pages/Artist.svelte                   |   2 +-
 web/src/pages/Now.svelte                      |   6 +-
 30 files changed, 1032 insertions(+), 113 deletions(-)

### 8cada1e4 — fix(web): a no to a whole group of questions is asked twice, since it can't be undone

- Author: alneb
- Date: 2026-12-15

 docs/GAPS.md                         | 7 ++++---
 docs/REFACTOR-identification.md      | 4 ++--
 docs/design/API-CURATION.md          | 4 ++--
 web/src/lib/ui/tidy/Questions.svelte | 6 ++++--
 4 files changed, 12 insertions(+), 9 deletions(-)

### e00080d8 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 54 +++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 49 insertions(+), 5 deletions(-)

### b868de3e — docs: identification and matching: why the backlog never ended, the rules, Tidy up, and how others do it

- Author: alneb
- Date: 2026-12-15

 docs/CREDITS.md                                 |  9 ++++
 docs/GAPS.md                                    |  8 +--
 docs/INDEX.md                                   |  3 ++
 docs/REFACTOR-identification.md                 | 68 +++++++++++++++++++++++++
 docs/design/API-CURATION.md                     |  8 ++-
 docs/design/SCROBBLES.md                        | 11 ++--
 docs/design/WEB.md                              |  4 +-
 docs/research/21-identification-and-matching.md | 33 ++++++++++++
 8 files changed, 135 insertions(+), 9 deletions(-)

### 03be85e9 — feat(web): songs to try show the service mark instead of a cut-off sentence; the store's link tests get a file of their own

- Author: alneb
- Date: 2026-12-15

 crates/chorus-store/src/source_link.rs       | 254 +--------------------------
 crates/chorus-store/src/source_link_tests.rs | 242 +++++++++++++++++++++++++
 web/src/lib/ui/ListedSongs.svelte            |   3 +-
 web/src/lib/ui/Match.svelte                  |   2 +-
 web/src/lib/ui/Source.svelte                 |   9 +-
 web/src/lib/ui/StreamRow.svelte              |  17 +-
 web/src/lib/ui/Streams.svelte                |   2 +-
 web/src/lib/ui/Versions.svelte               |   2 +-
 web/src/lib/ui/tidy/Proposal.svelte          |   9 +-
 web/src/lib/ui/tidy/Question.svelte          |   3 +-
 web/src/pages/Links.svelte                   |   4 +
 11 files changed, 280 insertions(+), 267 deletions(-)

### d150a376 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 185 ++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 172 insertions(+), 13 deletions(-)

### dcb8e2a6 — feat(web): Tidy up shows both sides of every question, answers alike ones together, and works by keyboard and on a phone

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/curation.rs    |   7 +-
 crates/chorus-wire/src/curation.rs   |   2 +
 docs/api/openapi.json                |   7 ++
 web/src/lib/api/schema.ts            |   2 +
 web/src/lib/curation.svelte.ts       |   2 +
 web/src/lib/questions.test.ts        |  31 ++++++
 web/src/lib/questions.ts             |  72 +++++++++++++
 web/src/lib/tidy.ts                  |  10 +-
 web/src/lib/ui/tidy/Proposal.svelte  |  42 ++++++++
 web/src/lib/ui/tidy/Question.svelte  |  85 +++++++++++++++
 web/src/lib/ui/tidy/Questions.svelte | 198 ++++++++++++++++++++++++++---------
 web/src/lib/ui/tidy/Side.svelte      | 104 ++++++++++++++++++
 12 files changed, 502 insertions(+), 60 deletions(-)

### 2a9ce45f — feat(app): the system's player gets the cover (notification, lock screen, MPRIS) and only what plays here; song, album and artist pages, and covers, without the server; what is kept, pin by pin; a CI workflow that checks the app and builds the phone's

- Author: alneb
- Date: 2026-12-15

 .github/workflows/app.yml                       |  91 ++++++++++
 apps/chorus/Cargo.lock                          |  56 ++++++
 apps/chorus/Cargo.toml                          |   9 +-
 apps/chorus/android/Native.kt                   |  10 +-
 apps/chorus/android/PlaybackService.kt          |  59 +++++-
 apps/chorus/src/android.rs                      | 114 +++++-------
 apps/chorus/src/bridge.rs                       |  11 +-
 apps/chorus/src/desktop.rs                      |  40 ++++
 apps/chorus/src/lib.rs                          |  17 +-
 apps/chorus/src/media.rs                        |  95 ++++++++--
 apps/chorus/src/now.rs                          | 201 +++++++++++++++++++++
 apps/chorus/src/offline.rs                      |  33 +++-
 apps/chorus/src/player.rs                       | 231 ++++++++++++++++++------
 crates/chorus-client-core/src/cover.rs          |  86 +++++++--
 crates/chorus-client-core/src/flat.rs           | 202 +++++++++++++++++++++
 crates/chorus-client-core/src/lib.rs            |   1 +
 crates/chorus-client-core/src/mirror.rs         |  14 +-
 crates/chorus-client-core/src/offline.rs        |  17 ++
 crates/chorus-client-core/src/offline/worker.rs |  59 +++++-
 crates/chorus-client-core/src/reads.rs          |  19 +-
 crates/chorus-client-core/src/session.rs        |   2 +-
 crates/chorus-client-core/tests/it/parity.rs    |  39 +++-
 22 files changed, 1195 insertions(+), 211 deletions(-)

### 96faaa08 — feat(curation): "Is this album that MusicBrainz release?" is decided like any other question

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/curation.rs        |  27 ++++++--
 crates/chorus-api/src/metadata.rs        |   2 +-
 crates/chorus-client-core/src/journal.rs |   7 +-
 crates/chorus-domain/src/curation.rs     |  10 +++
 crates/chorus-services/src/model.rs      |   4 +-
 crates/chorus-store/src/journal.rs       |   8 ++-
 crates/chorus-store/src/merge.rs         |   1 +
 crates/chorus-store/src/review.rs        |  62 ++++++++++++++++--
 crates/chorus-store/src/source_link.rs   |  57 ++++++++++++++--
 crates/chorus-wire/src/curation.rs       |  28 +++++++-
 docs/api/openapi.json                    | 108 ++++++++++++++++++++++++++++++-
 web/src/lib/api/schema.ts                |  42 +++++++++++-
 12 files changed, 329 insertions(+), 27 deletions(-)

### 0f69b670 — feat(client-core): the queue's standing (checking, remembered, current), an awake() that revives a dead connection, tests for yesterday's queue and for handing over and straight back

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/sync.rs                 |  40 ++--
 crates/chorus-client-core/src/connect.rs      | 265 ++++++++++----------------
 crates/chorus-client-core/src/connect/view.rs | 117 ++++++++++++
 crates/chorus-client-core/src/session.rs      |   5 +-
 crates/chorus-client-core/tests/it/connect.rs |  66 ++++++-
 5 files changed, 318 insertions(+), 175 deletions(-)

### 1294e064 — fix(matching): how often a song is played no longer decides, and a concert isn't the studio take

- Author: alneb
- Date: 2026-12-15

 crates/chorus-domain/src/matching.rs            | 49 +++++++++++++++++++++++--
 crates/chorus-domain/src/stream_evidence.rs     |  1 -
 crates/chorus-domain/src/stream_match/mod.rs    | 24 ++++--------
 crates/chorus-domain/src/stream_match/tests.rs  | 19 ++++------
 crates/chorus-providers/examples/search_eval.rs |  1 -
 crates/chorus-services/src/discover/identify.rs |  1 -
 docs/design/METADATA.md                         |  6 +--
 7 files changed, 64 insertions(+), 37 deletions(-)

### feb41f42 — feat(scrobbles): honest progress for songs played elsewhere

- Author: alneb
- Date: 2026-12-15

 ...d9f13fd0435dfa4855f2432424baf38f1cd4cb1166.json | 47 +++++++++++
 ...d99233a2dda72f37db15d3a67e8a8b73df52cd439.json} |  6 +-
 ...6eb6ed17b391d5885f65da000f41d4e476ad76181.json} |  6 +-
 ...de62d27f5c3f57a4917a18f63c7f858c2a69dd03bf.json | 21 -----
 crates/chorus-api/src/links.rs                     | 31 +++++--
 crates/chorus-api/src/playlists.rs                 |  2 +-
 crates/chorus-api/src/whole.rs                     |  2 +-
 crates/chorus-api/tests/it/common/mod.rs           |  6 ++
 crates/chorus-api/tests/it/links.rs                | 19 ++++-
 crates/chorus-api/tests/it/playlists.rs            |  4 +-
 crates/chorus-domain/src/link.rs                   | 33 +++++++-
 crates/chorus-domain/src/openapi.rs                |  1 +
 crates/chorus-server/src/discover.rs               | 15 ++--
 crates/chorus-server/src/listens_cmd.rs            |  8 +-
 crates/chorus-services/src/discover/identify.rs    | 12 ++-
 crates/chorus-services/src/playlists.rs            |  9 +-
 crates/chorus-services/src/scrobble/links.rs       | 11 ++-
 crates/chorus-services/src/scrobble/links_tests.rs |  8 +-
 crates/chorus-services/src/scrobble/streams.rs     |  1 +
 crates/chorus-services/src/whole/save.rs           |  2 +-
 crates/chorus-store/src/lib.rs                     |  2 +-
 crates/chorus-store/src/links.rs                   | 96 +++++++++++++++++-----
 crates/chorus-store/src/playlist.rs                | 12 +--
 crates/chorus-wire/src/links.rs                    | 20 ++++-
 docs/api/openapi.json                              | 79 +++++++++++++++++-
 web/src/lib/api/schema.ts                          | 35 +++++++-
 web/src/pages/Links.svelte                         | 80 ++++++++++++++----
 27 files changed, 457 insertions(+), 111 deletions(-)

### b55b8bda — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 74 ++++++++++++++++++++++++++++++++++++++++++---------------
 1 file changed, 55 insertions(+), 19 deletions(-)

### e138d5e4 — fix(scrobbles): the backlog of unidentified songs drains

- Author: alneb
- Date: 2026-12-15

 ...0233c53e4520e4719a4ffd75a71abd15c2effe231.json} |  6 +--
 ...013cdff1c6062302e343da4a8b135e5a5cf485462.json} |  4 +-
 crates/chorus-api/tests/it/links.rs                |  6 +--
 crates/chorus-server/src/discover.rs               |  7 ++-
 crates/chorus-server/src/musicbrainz.rs            |  9 ++--
 crates/chorus-services/src/scrobble/links_tests.rs | 52 ++++++++++++++++++++--
 crates/chorus-services/src/scrobble/musicbrainz.rs |  8 ++++
 crates/chorus-services/src/scrobble/streams.rs     |  9 ++--
 crates/chorus-store/src/lib.rs                     |  2 +-
 crates/chorus-store/src/links.rs                   | 12 ++---
 crates/chorus-store/src/listen_lookup.rs           | 31 +++++++++----
 11 files changed, 109 insertions(+), 37 deletions(-)

### 2e8dff13 — Merge main: each playlist remembers its own sort order

- Author: alneb
- Date: 2026-12-15

### cf057d2d — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 200 ++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 187 insertions(+), 13 deletions(-)

### a41216f9 — Merge main: downloads and loading streams pushed live, origins ranked by who set them

- Author: alneb
- Date: 2026-12-15

### caa26e13 — feat(client-core): Connect by turns: claims and answered handoffs, the queue read on its own (a failing library sync no longer leaves yesterday's song), dead connections noticed, remote edits load nothing here

- Author: alneb
- Date: 2026-12-15

 crates/chorus-client-core/src/connect.rs           | 673 ++++++++++++++++-----
 crates/chorus-client-core/src/connect/seat.rs      | 143 +++++
 crates/chorus-client-core/src/player.rs            |  18 +-
 crates/chorus-client-core/src/player/edits.rs      |   4 +-
 .../chorus-client-core/tests/connect-examples.json |  93 +++
 crates/chorus-wire/src/connect.rs                  |   5 +
 6 files changed, 788 insertions(+), 148 deletions(-)

### 473d62b8 — feat(identity): rules-v2: an unnumbered copy joins its album's song, compilations reissue, a lone agreeing song is sure

- Author: alneb
- Date: 2026-12-15

 ...acef15f0939ae0a6d38a5d1375b3661a7eac440e3.json} |   8 +-
 ...572760b4f22a4680d762a602aea4a20eca03787994.json |  12 ++
 ...ced657809a6a8396829c63fc0515ab9f0b1b605473.json |  33 ++++
 ...a86c0043757348e036a4dbcb9e98c878e4e6f3cffb.json |  33 ----
 ...a7d2c218643e1149ba14cab428195f6317773ac1a.json} |  11 +-
 ...5bbc925d3ed31a16702e6907def351ad8177f2577a.json |  38 ++++
 crates/chorus-client-core/src/journal.rs           |   2 +
 crates/chorus-domain/src/identity.rs               | 220 ++++++++++++++++++---
 crates/chorus-domain/src/stream_match/mod.rs       |  18 +-
 crates/chorus-domain/src/title.rs                  |  47 ++++-
 .../chorus-domain/tests/it/catalogue_link_cases.rs |   3 +-
 crates/chorus-metadata/src/rules/mod.rs            |   7 +-
 crates/chorus-metadata/src/rules/recording.rs      |   3 +-
 crates/chorus-metadata/src/rules/release.rs        |  71 +++++--
 crates/chorus-services/src/metadata/matching.rs    |   2 +
 crates/chorus-services/src/scanner.rs              |   1 +
 crates/chorus-store/src/identify.rs                | 192 +++++++++++++++---
 crates/chorus-store/src/merge.rs                   |  11 +-
 crates/chorus-store/src/release_facts.rs           |  15 +-
 crates/chorus-store/src/remote.rs                  |  33 +++-
 crates/chorus-store/src/source_link.rs             |   4 +-
 21 files changed, 621 insertions(+), 143 deletions(-)

### 49344e81 — feat(connect): the hub on the state machine: the old player plays until the new one answers, a broken connection keeps its device for 15 s, stale reports change nothing, a player paused for 10 minutes rests, nothing is dropped from an outbox

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/sync.rs                 |  88 ++--
 crates/chorus-api/tests/it/connect.rs         |  51 +-
 crates/chorus-services/src/connect.rs         | 710 ++++++++++++++++----------
 crates/chorus-services/src/connect/session.rs |  29 +-
 crates/chorus-services/src/connect/tests.rs   | 369 +++++++++++++
 crates/chorus-wire/src/lib.rs                 |   4 +-
 6 files changed, 933 insertions(+), 318 deletions(-)

### 65f73603 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 1854 +++++++++++++++++++------------------------------------
 1 file changed, 633 insertions(+), 1221 deletions(-)

### 27eefd9e — feat(web): each playlist remembers its own sort order

- Author: alneb
- Date: 2026-12-15

 docs/REFACTOR-phone-ui.md        |  8 ++++-
 docs/design/WEB.md               |  2 +-
 web/src/lib/sortMemory.test.ts   | 35 +++++++++++++++++++++
 web/src/lib/sortMemory.ts        | 59 +++++++++++++++++++++++++++++++++++
 web/src/lib/ui/SortBy.svelte     | 11 ++++---
 web/src/lib/ui/sorting.svelte.ts | 67 +++++++++-------------------------------
 web/src/pages/Playlist.svelte    |  6 ++--
 7 files changed, 126 insertions(+), 62 deletions(-)

### 8cbc6b00 — Merge branch 'main' into work/connect-offline

- Author: alneb
- Date: 2026-12-15

### cf9dfd2d — feat(connect): the session's state machine and its wire types: turns (epochs), acknowledged handoffs, stable device ids (the hub follows)

- Author: alneb
- Date: 2026-12-15

 crates/chorus-services/src/connect/session.rs | 248 ++++++++++++++++++++++++++
 crates/chorus-wire/src/connect.rs             | 119 ++++++++++--
 crates/chorus-wire/src/lib.rs                 |  10 +-
 3 files changed, 362 insertions(+), 15 deletions(-)

### 80d3d320 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 33 +++++++++++++++++++++++++++------
 1 file changed, 27 insertions(+), 6 deletions(-)

### 68c67508 — test: clippy's naming and loop lints in the new tests

- Author: alneb
- Date: 2026-12-15

 crates/chorus-providers/tests/it/extract_sidecar.rs | 12 ++++++------
 crates/chorus-services/src/scans.rs                 |  4 +++-
 2 files changed, 9 insertions(+), 7 deletions(-)

### c6c85528 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 175 ++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 169 insertions(+), 6 deletions(-)

### 6aaae292 — chore(services): two clippy findings

- Author: alneb
- Date: 2026-12-15

 crates/chorus-services/src/downloads.rs     | 6 ++++--
 crates/chorus-services/src/stream_status.rs | 2 +-
 2 files changed, 5 insertions(+), 3 deletions(-)

### 2aafe7a9 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 129 +++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 123 insertions(+), 6 deletions(-)

### 71103a54 — test(scans): the slot test lets go of the progress channel before the next start

- Author: alneb
- Date: 2026-12-15

 crates/chorus-services/src/scans.rs | 5 +++--
 1 file changed, 3 insertions(+), 2 deletions(-)

### 06e65715 — chore: generated files (sqlx, OpenAPI, the web client) and what the first full CI run found

- Author: alneb
- Date: 2026-12-15

 ...ea73aaff960d80be1a22e225bb59b623aca5660296.json | 50 +++++++++++++
 ...86a05a78516d8a9e78d0805ce5158ab6f1acebcdeb.json | 38 ----------
 ...f8ae040cd5e2f840487889afef8142393d45222de0.json | 12 ----
 ...29345c3b09b80c9a4955a08f3fdf48de03164c252.json} | 21 +++---
 ...5ef5c9dc65dc6a81da09d2d1ae2bf90407020a889d.json | 12 ++++
 ...72e5303edd5118f8c26565ae029a821f411bc8f607.json | 12 ++++
 ...808b3c9558660a128efcebded70faee52d0f38fcfd.json | 12 ++++
 ...870f35d2b0313225ebe015b926bf21dedca387444b.json | 62 +++++++++++++++++
 ...e44c96f6da0fa1c156fa0b0ba375fc887a6f9d90c5.json | 26 +++++++
 ...3016e5513ddacba2b85c41b8fa3cdecea6fe3bbbb.json} |  4 +-
 ...b850e646f2d5751676344f8e64f033d0bc16dad761.json | 62 +++++++++++++++++
 ...8126ee8c81774060dff202ae3372ed700b1a4f6669.json | 12 ----
 crates/chorus-api/src/library.rs                   |  6 +-
 crates/chorus-api/tests/it/sync.rs                 |  4 +-
 crates/chorus-client-core/src/sync.rs              |  8 +--
 crates/chorus-client-core/tests/it/sync.rs         | 10 +--
 crates/chorus-domain/src/asset.rs                  |  2 +-
 crates/chorus-domain/src/name.rs                   | 10 ++-
 crates/chorus-domain/src/naming.rs                 |  2 +-
 crates/chorus-services/src/downloads.rs            |  3 +-
 crates/chorus-services/src/playback.rs             |  6 +-
 crates/chorus-services/src/stream_status.rs        |  9 ++-
 crates/chorus-store/src/download.rs                | 19 +++--
 crates/chorus-store/src/edit.rs                    |  3 +-
 docs/api/openapi.json                              | 81 +++++++++++++++++++++-
 web/src/lib/api/schema.ts                          | 33 ++++++++-
 26 files changed, 400 insertions(+), 119 deletions(-)

### e1316ee6 — ci: apt no longer asks Microsoft's repository, which nothing here needs (it answered 403)

- Author: alneb
- Date: 2026-12-15

 .github/actions/system-libs/action.yml | 2 ++
 1 file changed, 2 insertions(+)

### c2f5baf3 — docs: the extractor's liveness, whose failure a breaker counts, and what the watcher really does

- Author: alneb
- Date: 2026-12-15

 docs/CREDITS.md                   |  12 +++-
 docs/GAPS.md                      |  15 ++--
 docs/REFACTOR-backend-feedback.md | 146 +++++++++++++++++++++++++++++---------
 docs/design/API-CURATION.md       |  79 +++++++++++++++++----
 docs/design/COVER-ART.md          |  21 +++++-
 docs/design/DISCOVERY.md          |   6 +-
 6 files changed, 222 insertions(+), 57 deletions(-)

### 3ec636fe — docs: who hears the live downloads

- Author: alneb
- Date: 2026-12-15

 docs/REFACTOR-downloads-live.md | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)

### d3bd97d6 — docs: downloads and loading streams pushed live, origins ranked by who set them

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/tests/it/sync.rs |  5 ++--
 docs/CREDITS.md                    |  3 ++-
 docs/GAPS.md                       | 16 ++++++-----
 docs/INDEX.md                      |  2 ++
 docs/REFACTOR-downloads-live.md    | 54 ++++++++++++++++++++++++++++++++++++++
 docs/design/CLIENT-CORE.md         |  5 ++--
 docs/design/DISCOVERY.md           | 19 +++++++++-----
 docs/design/IDENTITY.md            |  3 ++-
 docs/design/MANUAL-EDITS.md        |  5 +++-
 docs/design/STORE.md               |  3 ++-
 docs/design/SYNC.md                |  8 ++++--
 11 files changed, 99 insertions(+), 24 deletions(-)

### 84219b0d — fix(watcher): a lost event or a remount watches the directory afresh; stopping ends the scan

- Author: alneb
- Date: 2026-12-15

 Cargo.lock                                         |   3 +
 Cargo.toml                                         |   1 +
 crates/chorus-domain/src/lib.rs                    |   2 +
 crates/chorus-domain/src/library_file.rs           |  58 +++
 crates/chorus-providers/src/extract/live.rs        | 250 +++++++++++++
 crates/chorus-providers/src/extract/mod.rs         | 230 +-----------
 .../chorus-providers/tests/it/extract_sidecar.rs   |   6 +-
 crates/chorus-server/Cargo.toml                    |   2 +
 crates/chorus-server/src/lib.rs                    |   3 +-
 crates/chorus-server/src/main.rs                   |  10 +-
 crates/chorus-server/src/watcher.rs                | 389 ++++++++++++++-------
 crates/chorus-services/Cargo.toml                  |   1 +
 crates/chorus-services/src/scanner.rs              | 163 +++++----
 crates/chorus-services/src/scanner/tests.rs        |   2 +-
 crates/chorus-services/src/scans.rs                | 121 +++++--
 15 files changed, 798 insertions(+), 443 deletions(-)

### 1f3f281a — feat(web): downloads and loading streams come over the event socket; no timers ask for them

- Author: alneb
- Date: 2026-12-15

 crates/chorus-store/src/download.rs  | 45 ++++++++++++++++++++++-------------
 crates/chorus-store/src/origin.rs    | 13 ++++++----
 web/src/Shell.svelte                 |  2 --
 web/src/lib/downloading.svelte.ts    | 27 +++++++++++++++++++++
 web/src/lib/live.svelte.ts           | 11 +++++++++
 web/src/lib/player/browser.svelte.ts | 14 +++++++----
 web/src/lib/player/loading.test.ts   | 11 +++++++++
 web/src/lib/player/loading.ts        | 19 +++++++++++++++
 web/src/lib/streamProgress.test.ts   | 23 +++++++++++-------
 web/src/lib/streamProgress.ts        |  7 ++++--
 web/src/lib/streaming.svelte.ts      | 35 +++++++++------------------
 web/src/lib/ui/StreamNotice.svelte   |  4 ++--
 web/src/lib/ui/StreamWatcher.svelte  | 28 ----------------------
 web/src/lib/ui/server/Options.svelte |  2 +-
 web/src/pages/Downloads.svelte       | 46 ++++++++++++++++--------------------
 15 files changed, 168 insertions(+), 119 deletions(-)

### 3a0ec47b — fix: a copy's origin says who set it, downloads and streams are pushed, sync backs off

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/downloads.rs                |  51 ++-
 crates/chorus-api/src/edits.rs                    |   3 +-
 crates/chorus-api/src/feeds.rs                    | 106 ++++++
 crates/chorus-api/src/lib.rs                      |   1 +
 crates/chorus-api/src/library.rs                  |  56 +--
 crates/chorus-api/src/sync.rs                     |   5 +-
 crates/chorus-api/tests/it/edits.rs               |   9 +
 crates/chorus-api/tests/it/sync.rs                |  83 +++++
 crates/chorus-client-core/src/api.rs              |  51 ++-
 crates/chorus-client-core/src/connect.rs          |   9 +-
 crates/chorus-client-core/src/sync.rs             | 110 ++++--
 crates/chorus-client-core/tests/it/sync.rs        |  27 ++
 crates/chorus-domain/src/asset.rs                 |  59 ++++
 crates/chorus-domain/src/download.rs              |  29 +-
 crates/chorus-domain/src/name.rs                  |  28 ++
 crates/chorus-domain/src/naming.rs                |  21 +-
 crates/chorus-server/src/admin_cmd.rs             |   4 +
 crates/chorus-services/src/downloads.rs           | 395 ++++++++++++++++------
 crates/chorus-services/src/playback.rs            |  91 +++--
 crates/chorus-services/src/scanner.rs             |  11 +-
 crates/chorus-services/src/stream_status.rs       | 243 +++++++++----
 crates/chorus-services/src/transcode.rs           |   4 +-
 crates/chorus-store/migrations/0010_origin_by.sql |  27 ++
 crates/chorus-store/src/download.rs               | 200 ++++++++---
 crates/chorus-store/src/edit.rs                   |  27 +-
 crates/chorus-store/src/lib.rs                    |  17 +-
 crates/chorus-store/src/origin.rs                 |  29 +-
 crates/chorus-store/src/server_settings.rs        |  25 +-
 crates/chorus-store/src/write.rs                  |  29 +-
 crates/chorus-subsonic/src/lib.rs                 |   5 +-
 crates/chorus-wire/src/downloads.rs               |   3 +
 crates/chorus-wire/src/edits.rs                   |   6 +-
 crates/chorus-wire/src/sync.rs                    |   6 +
 33 files changed, 1376 insertions(+), 394 deletions(-)

### 376d28ac — refactor(extract): routing a line is its own function

- Author: alneb
- Date: 2026-12-15

 crates/chorus-providers/src/extract/mod.rs | 35 ++++++++++++++++--------------
 1 file changed, 19 insertions(+), 16 deletions(-)

### 3b9f0445 — fix(providers): a probe its caller drops counts as a failure, and only its own

- Author: alneb
- Date: 2026-12-15

 crates/chorus-providers/src/stream/guard.rs | 149 +++++++++++++++++++++-------
 1 file changed, 113 insertions(+), 36 deletions(-)

### f1b58ac6 — fix(covers): a library directory that is one album has its cover again; folders are listed once

- Author: alneb
- Date: 2026-12-15

 crates/chorus-providers/src/http.rs             |   2 +-
 crates/chorus-providers/src/stream/cover.rs     |   8 +-
 crates/chorus-services/src/art.rs               |  97 ++++---------
 crates/chorus-services/src/art/sidecar.rs       | 174 ++++++++++++++++++++++++
 crates/chorus-services/src/art/tests.rs         |  39 +++---
 crates/chorus-services/src/metadata/pictures.rs |   2 +-
 crates/chorus-store/src/picture.rs              |  45 +++++-
 7 files changed, 265 insertions(+), 102 deletions(-)

### 49dd207f — fix(extract): a ping carries the workers' load; the sidecar's failures stay off the providers' breakers

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/queue.rs                     |  13 +-
 crates/chorus-providers/src/extract/mod.rs         | 157 ++++++++++++++++-----
 crates/chorus-providers/src/extract/protocol.rs    |  86 +++++++++--
 crates/chorus-providers/src/stream/mod.rs          |  19 ++-
 .../data/extract/fake/chorus_extract/__main__.py   |  67 ++++++++-
 .../tests/data/extract/version.json                |   2 +-
 .../chorus-providers/tests/it/extract_sidecar.rs   |  79 ++++++++++-
 crates/chorus-services/src/discover/hits.rs        |   2 +-
 crates/chorus-services/src/discover/mod.rs         |  34 +++--
 crates/chorus-services/src/discover/search.rs      |  31 ++--
 extract/src/chorus_extract/__init__.py             |   2 +-
 extract/src/chorus_extract/__main__.py             | 106 ++++++++++++--
 extract/src/chorus_extract/protocol.py             |  38 ++++-
 extract/tests/test_protocol.py                     |  80 ++++++++++-
 14 files changed, 612 insertions(+), 104 deletions(-)

### 139a30e3 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 47 +++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 43 insertions(+), 4 deletions(-)

### 4c21067a — fix(app): chorus's own 502-504 error body passes the bridge through

- Author: alneb
- Date: 2026-12-15

 apps/chorus/src/bridge.rs | 30 ++++++++++++++++++++++++++++--
 docs/design/APP.md        |  3 ++-
 2 files changed, 30 insertions(+), 3 deletions(-)

### dddc37ad — fix(client-core): sync retries Retry failures in place and snapshots when far behind

- Author: alneb
- Date: 2026-12-15

 crates/chorus-client-core/src/sync.rs | 157 +++++++++++++++++++++++++++-------
 docs/design/CLIENT-CORE.md            |   5 +-
 2 files changed, 129 insertions(+), 33 deletions(-)

### 77755a3f — fix(store): picture tables take every Source name; a bad source errors

- Author: alneb
- Date: 2026-12-15

 .../migrations/0009_picture_sources.sql            | 66 ++++++++++++++++++++++
 crates/chorus-store/src/picture.rs                 | 28 ++++++++-
 2 files changed, 92 insertions(+), 2 deletions(-)

### 2f9e2f52 — docs: history

- Author: alneb
- Date: 2026-12-15

 docs/HISTORY.md | 622 ++++++++++++++++++++++++++++++++++++++++++++++++++------
 1 file changed, 555 insertions(+), 67 deletions(-)

### 5d9df0b0 — Merge work/downloads: download destination settings, history and queue, Downloads page, stream loading feedback

- Author: alneb
- Date: 2026-12-15

### 4ba8ee07 — feat(web): Downloads page, download settings with pattern preview, and player stream loading feedback

- Author: alneb
- Date: 2026-12-15

 web/src/Shell.svelte                 |   4 +
 web/src/lib/downloadProgress.test.ts |  24 ++++
 web/src/lib/downloadProgress.ts      |  22 ++++
 web/src/lib/downloads.ts             |  28 +++-
 web/src/lib/format.ts                |   2 +-
 web/src/lib/found.ts                 |   4 +-
 web/src/lib/player/browser.svelte.ts |  14 +-
 web/src/lib/player/core.svelte.ts    |   1 +
 web/src/lib/player/deck.ts           |  24 ++++
 web/src/lib/player/types.ts          |   2 +
 web/src/lib/router.svelte.ts         |   4 +-
 web/src/lib/streamProgress.test.ts   |  38 ++++++
 web/src/lib/streamProgress.ts        |  30 +++++
 web/src/lib/streaming.svelte.ts      |  45 +++++++
 web/src/lib/ui/DownloadAll.svelte    |  48 ++++++-
 web/src/lib/ui/PlayerBar.svelte      |   9 ++
 web/src/lib/ui/SideBar.svelte        |   5 +-
 web/src/lib/ui/StreamNotice.svelte   |  20 +++
 web/src/lib/ui/StreamWatcher.svelte  |  28 ++++
 web/src/lib/ui/server/Options.svelte |  48 +++++++
 web/src/lib/ui/tidy/Downloads.svelte |  40 ------
 web/src/pages/Album.svelte           |  15 ++-
 web/src/pages/Downloads.svelte       | 241 +++++++++++++++++++++++++++++++++++
 web/src/pages/Now.svelte             |   3 +
 web/src/pages/Playlist.svelte        |   2 +
 web/src/pages/Tidy.svelte            |   2 -
 26 files changed, 646 insertions(+), 57 deletions(-)

### f538c790 — fix(downloads): apply migration 7 under legacy rename; finish downloads and stream feedback backend

- Author: alneb
- Date: 2026-12-15

 ...17c1c193747db44b65346fb6a897a46dd25cac1fc0.json |  12 +
 ...58474322feb75b658465b6b8b33e706ba8ec54569c.json |  62 ---
 ...2a5af02004e15f839e11fc931b46c5a3cb81903f32.json | 122 ++++++
 ...0d11bba18f1d040e0b4f2697e8d55dd6a8ef8cd50.json} |  18 +-
 ...e7a7ac4efea2b074f54a9739c3e89a1099cbc72b5a.json |  12 +
 ...decbf7b120ee3d21aa5550cfcb7c9dd9821bc7a59e.json |  12 -
 ...69aa3994767b3c6c67faa8a081430d04db6c0c8d7f.json |  12 +
 ...628eb3d2cb17f4e7e55c2220e8a6ddc99aefbdfd09.json |  12 -
 ...763939a07e2f1e346ea31f88a59922da9d91ae90d.json} |   6 +-
 ...d71a4547b260bbceb6a21dfd8ddbdddea63be7c84.json} |   6 +-
 crates/chorus-api/src/lib.rs                       |  11 +-
 crates/chorus-api/src/library.rs                   |  40 +-
 crates/chorus-client-core/src/api.rs               |   6 +
 crates/chorus-client-core/tests/it/layers.rs       |   1 +
 crates/chorus-client-core/tests/it/parity.rs       |   1 +
 crates/chorus-domain/src/naming.rs                 |  26 +-
 crates/chorus-domain/src/settings.rs               |   4 +-
 crates/chorus-server/src/cli_parity.rs             |   4 +
 crates/chorus-server/src/web_ui.rs                 |   4 +-
 crates/chorus-services/src/discover/mod.rs         |   8 +
 crates/chorus-services/src/downloads.rs            |  13 +-
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/playback.rs             |  84 +++-
 crates/chorus-services/src/stream_status.rs        | 182 ++++++++
 .../migrations/0007_download_history.sql           |   5 +
 crates/chorus-store/src/download.rs                |   4 +-
 crates/chorus-subsonic/src/lib.rs                  |   5 +-
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/streams.rs                  |  39 ++
 docs/GAPS.md                                       |  13 +-
 docs/api/openapi.json                              | 470 ++++++++++++++++++++-
 docs/design/CAPABILITIES.md                        |   5 +-
 docs/design/CLIENT-CORE.md                         |   4 +
 docs/design/DISCOVERY.md                           |  58 ++-
 docs/design/SETTINGS.md                            |  20 +
 docs/design/TAGS-AND-RENAMER.md                    |  10 +
 web/src/lib/api/schema.ts                          | 299 ++++++++++++-
 37 files changed, 1428 insertions(+), 164 deletions(-)

### ef9dcec1 — Merge work/watcher-origin: watcher fixes and robust rewrite, copy service and origin from folder (Task B)

- Author: alneb
- Date: 2026-12-15

### 4236c59f — feat(origin): a copy's service and its origin from the file's folder

- Author: alneb
- Date: 2026-12-15

 ...75a2ea997e73cacef5f21c4af794c42edc8bb054e3.json |  50 ++++
 ...94adda3495015e809abd03d8d5496f6a0e9936139e.json |  12 -
 ...0fb0a66922bab32f8106cb2f447585eb211072a1d5.json |  12 -
 ...8689740c95216dd5e2a0d6e6a94ff56cd318f23e4a.json |  12 +
 ...ad94a2a3ca2b83ad1a64d3924d99052bf9db80ab2e.json |  12 +
 ...a5d99375b63c2b051dcc725bb602768a6ff4669905.json |  12 +
 ...db1d17040780c93d59714d1249bb7fb6269fc33cbf.json |  12 +
 ...b613b7a585123c3133b7a8ee49baaf0617104f2d22.json |  93 +++++++
 ...f57d699d9aa53b21511a25a417a6da9f185f05a33.json} |  34 ++-
 ...76c1ea9073435d9adc8480604a9b97e28a09eb0ab4.json |  26 ++
 ...f81d8e562a01aee0ae4f4e98bab1541a001d12f431.json |  38 +++
 ...be24aab80930bf0c2f5bde2ec473ae3ff05e709af8.json |  12 +
 ...a27945aed2ee352da188291cd1f7f94720c070686d.json |  12 +
 ...8126ee8c81774060dff202ae3372ed700b1a4f6669.json |  12 +
 crates/chorus-api/src/catalog.rs                   |   1 +
 crates/chorus-api/tests/it/library_model.rs        |  14 +-
 crates/chorus-client-core/src/details.rs           |  19 +-
 crates/chorus-client-core/src/explore.rs           |  25 +-
 crates/chorus-domain/src/asset.rs                  | 300 ++++++++++++---------
 crates/chorus-domain/src/change.rs                 |   2 +-
 crates/chorus-domain/src/entity.rs                 |   2 +-
 crates/chorus-domain/src/lib.rs                    |   2 +-
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-domain/src/path.rs                   |  11 +-
 crates/chorus-domain/src/provider.rs               |   4 +-
 crates/chorus-services/src/downloads.rs            |  12 +-
 crates/chorus-services/src/scanner.rs              |  13 +
 .../chorus-store/migrations/0007_copy_service.sql  |  10 +
 crates/chorus-store/src/catalog.rs                 |  11 +-
 crates/chorus-store/src/download.rs                |  39 ++-
 crates/chorus-store/src/lib.rs                     |   1 +
 crates/chorus-store/src/library.rs                 |  36 ++-
 crates/chorus-store/src/origin.rs                  | 128 +++++++++
 crates/chorus-wire/src/catalog.rs                  |   6 +-
 docs/ARCHITECTURE.md                               |   4 +-
 docs/DEBT.md                                       |  46 ++--
 docs/GAPS.md                                       |  17 +-
 docs/UNUSED.md                                     |  35 +--
 docs/adr/0004-tier-is-derived.md                   |   6 +
 docs/api/openapi.json                              |  25 ++
 docs/debt-baseline.json                            |   4 +-
 docs/design/API-LIBRARY-MODEL.md                   |   3 +-
 docs/design/API-SURFACE.md                         |   2 +-
 docs/design/DESIGN-UI.md                           |   2 +-
 docs/design/IDENTITY.md                            |   4 +-
 docs/design/STORE.md                               |   4 +-
 web/src/lib/api/schema.ts                          |   4 +
 web/src/lib/tier.ts                                |  22 --
 48 files changed, 876 insertions(+), 288 deletions(-)

### 085b03f5 — fix(watcher): folders with dots, remounts, stop, events, overflow, playlists

- Author: alneb
- Date: 2026-12-15

 crates/chorus-server/Cargo.toml                    |   2 +
 crates/chorus-server/src/watcher.rs                | 566 ++++++++++++++++-----
 crates/chorus-server/tests/it/read_only.rs         |  22 +-
 crates/chorus-services/src/lib.rs                  |   2 +
 crates/chorus-services/src/scanner.rs              | 228 ++-------
 crates/chorus-services/src/scanner/lyrics_tests.rs |  21 +-
 crates/chorus-services/src/scanner/tests.rs        | 186 +++++++
 crates/chorus-services/src/scans.rs                |  53 +-
 crates/chorus-services/src/testutil.rs             |  31 ++
 docs/CREDITS.md                                    |   9 +
 docs/DEPLOY.md                                     |  15 +-
 docs/GAPS.md                                       |  10 +-
 docs/design/API-CURATION.md                        |  55 +-
 13 files changed, 805 insertions(+), 395 deletions(-)

### 6aaf9f0f — chore: rustfmt the long line in web_ui.rs from main

- Author: alneb
- Date: 2026-12-15

 crates/chorus-server/src/web_ui.rs | 4 +++-
 1 file changed, 3 insertions(+), 1 deletion(-)

### 37e4ddcd — style: rustfmt the backend-feedback work (the committed picture and whole.rs modules were unformatted; CI's work-branch step had been formatting them)

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/discover.rs                   |  6 +++---
 crates/chorus-api/src/library.rs                    |  4 +---
 crates/chorus-api/src/whole.rs                      |  1 -
 crates/chorus-metadata-sources/src/catalogue.rs     | 10 ++++++++--
 .../chorus-metadata-sources/tests/it/catalogue.rs   |  5 ++++-
 crates/chorus-server/src/web_ui.rs                  |  4 +++-
 crates/chorus-services/src/discover/cover.rs        | 21 ++++++++++++++-------
 crates/chorus-services/src/metadata/pictures.rs     |  4 +++-
 crates/chorus-services/src/whole.rs                 |  1 -
 crates/chorus-services/src/whole/artist.rs          |  6 ++++--
 crates/chorus-services/src/whole/pictures.rs        |  1 -
 11 files changed, 40 insertions(+), 23 deletions(-)

### 8bcb6f0b — docs: REFACTOR-backend-feedback with the robustness review's covers and extractor work; gaps G-406–G-408

- Author: alneb
- Date: 2026-12-15

 docs/GAPS.md                      | 14 ++++++++----
 docs/REFACTOR-backend-feedback.md | 48 ++++++++++++++++++++++++++++++++++++---
 2 files changed, 54 insertions(+), 8 deletions(-)

### 4d426c14 — fix(app): cache only successful media responses, not a transient 502 for a day

- Author: alneb
- Date: 2026-12-15

 apps/chorus/src/media.rs | 6 +++++-
 1 file changed, 5 insertions(+), 1 deletion(-)

### 04fe915e — fix(covers): one shared client for provider pictures, permanent misses remembered 24 h, case-insensitive sidecars one folder up for disc folders; cache the no-picture 404 an hour

- Author: alneb
- Date: 2026-12-15

 crates/chorus-api/src/discover.rs            |  9 ++--
 crates/chorus-api/src/info.rs                |  2 +-
 crates/chorus-api/src/library.rs             | 11 ++++-
 crates/chorus-providers/src/stream/cover.rs  | 23 +++++++--
 crates/chorus-services/src/art.rs            | 74 ++++++++++++++++++++++++----
 crates/chorus-services/src/art/tests.rs      | 20 ++++++++
 crates/chorus-services/src/discover/cover.rs | 15 +++++-
 7 files changed, 133 insertions(+), 21 deletions(-)

### cbcfd475 — fix(extract): book one restart per dead process, warm workers before the handshake, answer the ping on its own lane, shed background pre-resolve when busy; give a dropped half-open probe back

- Author: alneb
- Date: 2026-12-15

 crates/chorus-providers/src/extract/mod.rs         | 26 +++++++++--
 crates/chorus-providers/src/stream/guard.rs        | 52 +++++++++++++++++++++-
 .../chorus-providers/tests/it/extract_sidecar.rs   | 27 +++++++++++
 crates/chorus-services/src/discover/mod.rs         |  7 ++-
 extract/src/chorus_extract/__main__.py             | 33 ++++++++++++--
 extract/src/chorus_extract/handlers.py             | 12 +++++
 extract/tests/test_protocol.py                     | 19 +++++++-
 7 files changed, 166 insertions(+), 10 deletions(-)

### 7f31dc78 — Merge branch 'main' into worktree-agent-a59cc6904e7585582

- Author: alneb
- Date: 2026-12-15

### 90484afd — feat(web): downloads helper with format costs and steps; Download all button for lists

- Author: Claude
- Date: 2026-12-15

 web/src/lib/downloads.ts          | 37 +++++++++++++++++++++++++++++++++----
 web/src/lib/ui/DownloadAll.svelte | 17 +++++++++++++++++
 2 files changed, 50 insertions(+), 4 deletions(-)

### efe35334 — feat(downloads): the destination is a setting (folder + name pattern), a format choice, a history, progress and cancel

- Author: alneb
- Date: 2026-12-14

 crates/chorus-api/src/downloads.rs                 | 125 +++++-
 crates/chorus-api/src/lib.rs                       |   2 +
 crates/chorus-api/src/settings.rs                  |  15 +-
 crates/chorus-api/tests/it/settings.rs             |   4 +
 crates/chorus-client-core/src/api.rs               |  10 +-
 crates/chorus-client-core/src/api/admin.rs         |   8 +
 crates/chorus-client-core/tests/it/layers.rs       |   2 +
 crates/chorus-domain/src/download.rs               | 116 +++++
 crates/chorus-domain/src/lib.rs                    |   3 +
 crates/chorus-domain/src/naming.rs                 | 481 +++++++++++++++++++++
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-domain/src/settings.rs               | 146 ++++++-
 crates/chorus-server/src/admin_cmd.rs              |  10 +-
 crates/chorus-server/tests/it/read_only.rs         |   2 +-
 crates/chorus-services/src/discover/mod.rs         |  12 +-
 .../chorus-services/src/discover/stream_cache.rs   |   7 +
 crates/chorus-services/src/downloads.rs            | 385 +++++++++++++----
 crates/chorus-services/src/transcode.rs            |  44 +-
 .../migrations/0007_download_history.sql           |  33 ++
 crates/chorus-store/src/download.rs                | 102 +++--
 crates/chorus-wire/src/downloads.rs                |  98 ++++-
 crates/chorus-wire/src/settings.rs                 |  22 +
 22 files changed, 1475 insertions(+), 153 deletions(-)

### 37612f66 — refactor: whole.rs split (the artist page, the pictures of listed albums) and stream_match's text keys in their own module: split candidates 11 → 10; sync's frame handling out of push_loop

- Author: alneb
- Date: 2026-12-14

 crates/chorus-api/src/sync.rs                 |  37 ++--
 crates/chorus-domain/src/stream_match/mod.rs  |  92 +--------
 crates/chorus-domain/src/stream_match/text.rs |  91 +++++++++
 crates/chorus-services/src/whole.rs           | 262 +-------------------------
 crates/chorus-services/src/whole/artist.rs    | 245 ++++++++++++++++++++++++
 crates/chorus-services/src/whole/pictures.rs  |  47 +++++
 docs/COHESION.md                              | 217 +++++++++++++--------
 docs/DEBT.md                                  |   9 +-
 docs/debt-baseline.json                       |   2 +-
 9 files changed, 556 insertions(+), 446 deletions(-)

### 7cbb7888 — Merge main (the web UI's phone work) into the backend-feedback work

- Author: alneb
- Date: 2026-12-14

### f3d584ac — fix(connect): the server closes a socket that sent nothing, not even a pong, for 90 s (a dozing phone stayed a device nobody could reach)

- Author: alneb
- Date: 2026-12-14

 crates/chorus-api/src/sync.rs | 28 ++++++++++++++++++++--------
 1 file changed, 20 insertions(+), 8 deletions(-)

### a402670b — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 279 ++++++++++++++++++++++++++++++++++++++++++--------------
 1 file changed, 212 insertions(+), 67 deletions(-)

### bb482abe — chore(debt): accept split_candidates 10 → 11: crates/chorus-services/src/whole.rs became one with f13822cd (found-album pictures); the backend-feedback work moves the picture code into its own module and pays it back

- Author: alneb
- Date: 2026-12-14

 docs/DEBT.md            | 5 +++--
 docs/debt-baseline.json | 2 +-
 2 files changed, 4 insertions(+), 3 deletions(-)

### bd2749f1 — fix(covers): pictures of listed records through the picture sources (the catalogue's image tables, the Cover Art Archive adapter), 404 and remembered when none; provider only as fallback; fix(match): a live album's song row is live, versions ordered by version fit, covers last, then length

- Author: alneb
- Date: 2026-12-14

 crates/chorus-api/src/discover.rs               |  42 ++---
 crates/chorus-api/src/lib.rs                    |   1 -
 crates/chorus-api/src/whole.rs                  |  30 +--
 crates/chorus-domain/src/stream_match/mod.rs    |  41 ++++-
 crates/chorus-domain/src/stream_match/tests.rs  |  36 ++++
 crates/chorus-metadata-sources/src/catalogue.rs |   3 +-
 crates/chorus-services/src/discover/cover.rs    | 231 +++++++++++++-----------
 crates/chorus-services/src/discover/identify.rs |   7 +-
 crates/chorus-services/src/suggestions.rs       |  16 +-
 crates/chorus-services/src/whole.rs             |  20 +-
 crates/chorus-services/src/whole/save.rs        |   2 +-
 docs/GAPS.md                                    |   2 +-
 docs/REFACTOR-backend-feedback.md               |  39 +++-
 docs/api/openapi.json                           |  56 +-----
 docs/design/COVER-ART.md                        |  29 ++-
 docs/design/DISCOVERY.md                        |   6 +-
 web/src/lib/api/schema.ts                       |  63 +------
 17 files changed, 313 insertions(+), 311 deletions(-)

### 27e53ed0 — feat(api): /cover/record serves the pictures of records the library lacks; artists on Discover and on artist pages carry picture_url; OpenAPI and the web client regenerated; docs: REFACTOR-backend-feedback, G-380–G-388, review-classes.sql

- Author: alneb
- Date: 2026-12-14

 docs/CREDITS.md                   | 11 ++++++
 docs/GAPS.md                      | 28 ++++++++++-----
 docs/INDEX.md                     |  2 ++
 docs/REFACTOR-backend-feedback.md | 18 +++++++---
 docs/api/openapi.json             | 73 +++++++++++++++++++++++++++++++++++++++
 docs/design/DISCOVERY.md          |  6 +++-
 docs/scripts/review-classes.sql   | 30 ++++++++++++++++
 web/src/lib/api/schema.ts         | 71 +++++++++++++++++++++++++++++++++++++
 web/src/pages/Discover.svelte     |  2 +-
 9 files changed, 225 insertions(+), 16 deletions(-)

### d1c50021 — Merge origin/main (session 026's found-cover Picture) into the backend-feedback work: found pictures are cached by chorusd, records main's token doesn't cover (artists, catalogue albums) get /cover/record

- Author: alneb
- Date: 2026-12-14

### 7e1714bc — Merge remote-tracking branch 'origin/main' into worktree-agent-a97dbb8d9a240973d

- Author: alneb
- Date: 2026-12-14

### 2d10db96 — wip(pictures): record picture route and picture URLs on artists (before merging main)

- Author: alneb
- Date: 2026-12-14

 crates/chorus-api/src/discover.rs            | 41 +++++++++++++++++---
 crates/chorus-api/src/lib.rs                 |  1 +
 crates/chorus-api/src/recommend.rs           | 53 +++++++++++++++++--------
 crates/chorus-api/src/whole.rs               | 43 ++++++++++++++++-----
 crates/chorus-services/src/discover/cover.rs | 58 +++++++++++++++++++++++++---
 crates/chorus-services/src/playback.rs       |  5 +++
 crates/chorus-wire/src/discover.rs           |  4 ++
 crates/chorus-wire/src/whole.rs              |  4 ++
 8 files changed, 172 insertions(+), 37 deletions(-)

### a5bb11cd — feat(pictures): pictures of what the library lacks (an album on an artist's page, a suggested artist) from the Cover Art Archive, Wikidata, fanart.tv and the catalogue file's images, fetched once and kept in the art cache; owned albums and artists fall back to the catalogue's pictures; two slow Discover queries rewritten (EXPLAIN before/after)

- Author: alneb
- Date: 2026-12-14

 ...c979623ce3170c5896c6bbc0e3d3988206f3af296a.json |  35 ++++++
 ...a109761b6e2a1bad0b54155dc654a61243bc1e587a.json |  35 ------
 ...587dd133f6cfa88e495d7306bf53d28f44c4fa99a.json} |   4 +-
 ...ffc2bce45ca21be8dce7a5621a862715575d65e5d.json} |  16 ++-
 crates/chorus-metadata-sources/Cargo.toml          |   3 +-
 crates/chorus-metadata-sources/src/catalogue.rs    | 106 ++++++++++++++++-
 .../chorus-metadata-sources/tests/it/catalogue.rs  |  45 +++++++
 crates/chorus-server/src/metadata.rs               |  22 +++-
 crates/chorus-services/src/art.rs                  |  18 +++
 crates/chorus-services/src/metadata/pictures.rs    | 131 +++++++++++++++++++--
 crates/chorus-store/src/artist_graph.rs            |  24 ++--
 crates/chorus-store/src/picture.rs                 |  14 ++-
 12 files changed, 385 insertions(+), 68 deletions(-)

### 6de2f8f2 — refactor(web): one Beat component for the playing bars (song lists and History) and one stored.ts for this browser's kept choices (prefs and sorts): the two copies the debt gate counted; a kept sort is checked before it is used

- Author: alneb
- Date: 2026-12-14

 web/src/lib/prefs.svelte.ts      | 10 ++--------
 web/src/lib/stored.ts            | 21 +++++++++++++++++++++
 web/src/lib/ui/Beat.svelte       | 38 ++++++++++++++++++++++++++++++++++++++
 web/src/lib/ui/SongTable.svelte  | 31 ++-----------------------------
 web/src/lib/ui/sorting.svelte.ts | 28 +++++++++++-----------------
 web/src/pages/History.svelte     | 32 ++------------------------------
 6 files changed, 76 insertions(+), 84 deletions(-)

### 114d555e — fix(web): the icons sit in web/public and chorusd serves them at the root (/favicon.ico, /favicon.svg, /apple-touch-icon.png, icon-192/512, manifest.webmanifest: ROOT_FILES in web_ui.rs, with a test); a web manifest for a phone's home screen; icons.sh writes there; ICON.md says why

- Author: alneb
- Date: 2026-12-14

 crates/chorus-server/src/web_ui.rs             |  26 ++++++++++++++++++++++++-
 docs/design/ICON.md                            |  11 ++++++++---
 docs/scripts/icons.sh                          |  14 ++++++++-----
 web/index.html                                 |   8 +++++---
 web/{src/icons => public}/apple-touch-icon.png | Bin
 web/{src/icons => public}/favicon.ico          | Bin
 web/{src/icons => public}/favicon.svg          |   0
 web/public/icon-192.png                        | Bin 0 -> 9444 bytes
 web/public/icon-512.png                        | Bin 0 -> 32731 bytes
 web/public/manifest.webmanifest                |  15 ++++++++++++++
 web/src/pages/History.svelte                   |   2 +-
 11 files changed, 63 insertions(+), 13 deletions(-)

### aaaeb166 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 36 +++++++++++++++++++++++++++++++-----
 1 file changed, 31 insertions(+), 5 deletions(-)

### f13822cd — fix(discover): covers for albums listed by MusicBrainz or the catalogue

- Author: alneb
- Date: 2026-12-14

 crates/chorus-api/src/discover.rs            |   4 +-
 crates/chorus-api/src/recommend.rs           |  11 +--
 crates/chorus-api/src/whole.rs               |  28 ++----
 crates/chorus-services/src/discover/cover.rs | 129 ++++++++++++++++++++++-----
 crates/chorus-services/src/suggestions.rs    |  17 +++-
 crates/chorus-services/src/whole.rs          |  40 +++++++--
 crates/chorus-services/src/whole/save.rs     |  11 ++-
 docs/design/COVER-ART.md                     |   8 ++
 docs/design/DISCOVERY.md                     |   4 +
 9 files changed, 188 insertions(+), 64 deletions(-)

### d5a11fcb — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 36 ++++++++++++++++++++++++++++++++----
 1 file changed, 32 insertions(+), 4 deletions(-)

### 06779167 — chore(debt): accept one clippy allow — CopyDto's four independent facts

- Author: alneb
- Date: 2026-12-14

 docs/DEBT.md            | 85 +++++++++++++++++++++++++------------------------
 docs/debt-baseline.json |  2 +-
 2 files changed, 45 insertions(+), 42 deletions(-)

### de168a1e — refactor(server): the watcher flag in its own args group; no new clippy allow

- Author: alneb
- Date: 2026-12-14

 crates/chorus-server/src/main.rs | 26 +++++++++++++++-----------
 1 file changed, 15 insertions(+), 11 deletions(-)

### 9f8264c6 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 105 +++++++++++++++++++++++++++++++++++++++++++++++++-------
 1 file changed, 93 insertions(+), 12 deletions(-)

### b16c6d41 — feat: a stream's codec is a guess until it plays; formats name the provider and files get a disc

- Author: alneb
- Date: 2026-12-14

 ...5a15c34782d3731062683efec916bda3d4c7c8794.json} | 48 ++++++++++++++--------
 ...5f4fcd9acaeb13c9716e0a5a2a05c258809a5cad7.json} | 28 +++++++++----
 ...735d92d872d3b83684b65619590b8ec24ce866500.json} |  4 +-
 ...fd424fad64ac13ea4d141d206482b99d28e31db6a.json} |  4 +-
 ...6a60807c079b881552d12f32e714821387178d54c.json} |  4 +-
 crates/chorus-api/src/catalog.rs                   |  1 +
 crates/chorus-api/src/library.rs                   |  1 +
 crates/chorus-client-core/src/details.rs           |  1 +
 crates/chorus-client-core/src/search.rs            |  1 +
 crates/chorus-services/src/downloads.rs            |  1 +
 .../migrations/0006_stream_codec_known.sql         | 15 +++++++
 crates/chorus-store/src/browse.rs                  |  5 ++-
 crates/chorus-store/src/catalog.rs                 |  5 ++-
 crates/chorus-store/src/remote.rs                  | 12 +++---
 crates/chorus-wire/src/catalog.rs                  |  5 +++
 crates/chorus-wire/src/library.rs                  | 11 ++++-
 docs/api/openapi.json                              | 16 +++++++-
 docs/design/DISCOVERY.md                           |  6 +++
 web/src/lib/api/schema.ts                          | 19 ++++++++-
 web/src/lib/format.ts                              |  6 ++-
 web/src/lib/ui/Copies.svelte                       |  3 +-
 web/src/lib/ui/SongTable.svelte                    |  7 ++--
 web/src/lib/ui/icons.ts                            |  1 +
 23 files changed, 153 insertions(+), 51 deletions(-)

### 6b2b072a — feat(server): the library is watched; a change starts one scan after a quiet moment

- Author: alneb
- Date: 2026-12-14

 Cargo.lock                            |  79 +++++++++++++
 Cargo.toml                            |   2 +
 crates/chorus-server/Cargo.toml       |   1 +
 crates/chorus-server/src/lib.rs       |   1 +
 crates/chorus-server/src/main.rs      |  30 +++--
 crates/chorus-server/src/watcher.rs   | 216 ++++++++++++++++++++++++++++++++++
 crates/chorus-services/src/scanner.rs |  48 ++++++++
 docs/DEPLOY.md                        |   8 ++
 docs/design/API-CURATION.md           |   7 ++
 9 files changed, 385 insertions(+), 7 deletions(-)

### 8e7be401 — fix(web): a found album's address is a page, not a missing file (the 404 on /found/album/…)

- Author: alneb
- Date: 2026-12-14

 crates/chorus-server/src/web_ui.rs | 25 ++++++++++++++++++++++---
 1 file changed, 22 insertions(+), 3 deletions(-)

### 77cb2fbe — fix(suggestions): the day's albums to try wait for MusicBrainz and never search the streaming providers (a burst of 40 artists' provider searches stalled the shared extractor on the live server)

- Author: alneb
- Date: 2026-12-14

 crates/chorus-services/src/suggestions.rs |  2 +-
 crates/chorus-services/src/whole.rs       | 36 ++++++++++++++++++++++++++-----
 2 files changed, 32 insertions(+), 6 deletions(-)

### 6c92a234 — feat(web): album cards link their artist; docs: WEB §6, REFACTOR-phone-ui (prior art, choices), credits, gaps G-390–G-399

- Author: alneb
- Date: 2026-12-14

 docs/CREDITS.md                 |  9 +++++++++
 docs/GAPS.md                    | 17 +++++++++++++---
 docs/INDEX.md                   |  3 +++
 docs/REFACTOR-phone-ui.md       | 44 +++++++++++++++++++++++++++++++++++++++++
 docs/design/WEB.md              | 33 +++++++++++++++++++++++++++++++
 web/src/lib/ui/AlbumCard.svelte |  9 ++++++++-
 6 files changed, 111 insertions(+), 4 deletions(-)

### 77d7704e — fix(extract): a slow search no longer kills the shared extractor and pauses every provider: requests queue for the sidecar's workers (their deadline starts when sent), two timeouts only ping it (killed when the ping goes unanswered), and a restart or a full queue is Busy, which no provider's breaker counts

- Author: alneb
- Date: 2026-12-14

 crates/chorus-providers/src/extract/mod.rs         | 89 ++++++++++++++++------
 crates/chorus-providers/src/stream/mod.rs          | 12 ++-
 .../data/extract/fake/chorus_extract/__main__.py   |  9 ++-
 .../chorus-providers/tests/it/extract_sidecar.rs   | 47 ++++++++----
 4 files changed, 119 insertions(+), 38 deletions(-)

### 85f1cdd7 — feat(web): names always go to their page (one link helper, To and SongNames), a source mark on every song row (file or which service), one sort control remembered per view (album, playlist, artist, search, loved, history), page headers in one order (Play, Shuffle, love, keep, ··· then the view controls apart), a richer history (playing now on top, covers, links, source, length), Connect from the phone's mini player and Now page, a bottom-sheet menu on phones, 44 px touch targets; the global song-row rules renamed .song-row (they lit up the player bar on hover)

- Author: alneb
- Date: 2026-12-14

 web/src/Shell.svelte              |  10 +-
 web/src/lib/actions/model.test.ts |   9 +-
 web/src/lib/actions/model.ts      |  16 +++
 web/src/lib/format.ts             |   6 --
 web/src/lib/ui/AlbumCard.svelte   |  15 +++
 web/src/lib/ui/HistoryHead.svelte |  32 +++++-
 web/src/lib/ui/LibraryHead.svelte |   2 +-
 web/src/lib/ui/MenuHost.svelte    |  48 ++++++++-
 web/src/lib/ui/NowPanel.svelte    |   9 +-
 web/src/lib/ui/PageHead.svelte    |  26 ++++-
 web/src/lib/ui/PlayerBar.svelte   |  53 +++++-----
 web/src/lib/ui/SideBar.svelte     |  14 +--
 web/src/lib/ui/SongNames.svelte   |  29 ++++++
 web/src/lib/ui/SongTable.svelte   |  45 ++++++---
 web/src/lib/ui/SortBy.svelte      |  49 +++++----
 web/src/lib/ui/Source.svelte      |  36 +++++++
 web/src/lib/ui/Stars.svelte       |   5 +
 web/src/lib/ui/StreamRow.svelte   |  11 +-
 web/src/lib/ui/To.svelte          |  34 +++++++
 web/src/lib/ui/UpNext.svelte      |  17 ++--
 web/src/lib/ui/actions.ts         |  20 +++-
 web/src/lib/ui/devices.test.ts    |  24 +++++
 web/src/lib/ui/devices.ts         |  13 +++
 web/src/lib/ui/icons.ts           |   2 +
 web/src/lib/ui/links.test.ts      |  23 +++++
 web/src/lib/ui/links.ts           |  14 +++
 web/src/lib/ui/menu.svelte.ts     |   9 +-
 web/src/lib/ui/sorting.svelte.ts  |  75 ++++++++++++++
 web/src/lib/ui/you.ts             |  29 ++++++
 web/src/pages/Album.svelte        |   9 +-
 web/src/pages/Artist.svelte       |   9 +-
 web/src/pages/History.svelte      | 206 ++++++++++++++++++++++++++++++--------
 web/src/pages/Home.svelte         |  25 +++--
 web/src/pages/Loved.svelte        |   6 +-
 web/src/pages/Now.svelte          | 202 +++++++++++++++++++++++++++++--------
 web/src/pages/Playlist.svelte     |  14 +--
 web/src/pages/Playlists.svelte    |   8 +-
 web/src/pages/Search.svelte       |  10 +-
 web/src/styles/base.css           |  39 +++++++-
 39 files changed, 975 insertions(+), 228 deletions(-)

### 27459e62 — fix(web): a change on the server drops only the kept answers that show it (background lyrics, loudness and pictures no longer make every page, provider searches included, ask again every 30 s); a song's streaming versions are kept like the rest

- Author: alneb
- Date: 2026-12-14

 web/src/lib/changes.svelte.ts  |  6 ++--
 web/src/lib/data.ts            | 51 ++++++++++++++++++++++--------
 web/src/lib/live.svelte.ts     | 33 ++++++++++++--------
 web/src/lib/staleness.test.ts  | 26 ++++++++++++++++
 web/src/lib/staleness.ts       | 70 ++++++++++++++++++++++++++++++++++++++++++
 web/src/lib/ui/Versions.svelte |  7 ++---
 6 files changed, 160 insertions(+), 33 deletions(-)

### 375ca2b3 — Merge branch 'main' into worktree-agent-a97dbb8d9a240973d

- Author: alneb
- Date: 2026-12-14

### 8f7d0e47 — Merge main into the backend-feedback worktree

- Author: alneb
- Date: 2026-12-14

### dd47b9d1 — wip(covers): picture URLs repeat within a week window and are kept immutable; clients round sizes to the server's edges (recovered from the killed agent)

- Author: alneb
- Date: 2026-12-14

 crates/chorus-api/src/catalog.rs                   |  10 +-
 crates/chorus-api/src/info.rs                      |   8 +-
 crates/chorus-api/src/library.rs                   | 115 +++++++++++++++++----
 crates/chorus-api/src/whole.rs                     |   4 +-
 crates/chorus-api/tests/it/library.rs              |  18 ++++
 crates/chorus-client-core/tests/view-examples.json |   3 +-
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/picture.rs                |  14 +++
 crates/chorus-services/src/art.rs                  |  12 +--
 crates/chorus-services/src/playback.rs             |  31 +++++-
 crates/chorus-subsonic/src/lib.rs                  |   2 +-
 web/src/lib/data.ts                                |   7 +-
 web/src/lib/view.test.ts                           |   6 +-
 web/src/lib/view.ts                                |   9 ++
 14 files changed, 189 insertions(+), 51 deletions(-)

### 40d34cc2 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 19 ++++++++++++++-----
 1 file changed, 14 insertions(+), 5 deletions(-)

### 6ae604d7 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 124 +++++++++++++++++++++++++++++++++++++-------------------
 1 file changed, 83 insertions(+), 41 deletions(-)

### cd3de61b — Merge the desktop Flatpak: release.yml bundles the .deb into chorus-VERSION-x86_64.flatpak (GNOME 51 runtime, org.chorus.app)

- Author: alneb
- Date: 2026-12-14

### 814bd3cf — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 45 ++++++++++++++++++++++++++++++++++-----------
 1 file changed, 34 insertions(+), 11 deletions(-)

### 8261564c — fix(android): the release build keeps the Kotlin that Rust calls by name (R8 had deleted Native.nowPlaying, so on the phone the playback service never started: no player in the notifications, dead Bluetooth buttons, music stopped in the background), and the page sits between the status bar, the navigation bar and the keyboard instead of under them

- Author: alneb
- Date: 2026-12-14

 apps/chorus/android/MainActivity.kt  | 25 ++++++++++++++++++++++++-
 apps/chorus/android/chorus-rules.pro |  7 +++++++
 apps/chorus/build.sh                 |  1 +
 3 files changed, 32 insertions(+), 1 deletion(-)

### 7e1c66b1 — feat(web): the pairing page is a real page: the sign-in card, the code typed big in the device's shape, what asks in plain words (its name and kind, when and from where, how long the code still works, a warning when it asks to manage the server), Approve and Deny, a done state, refusals in words; it works signed out and on a phone. One sign-in frame for the web, the apps and /pair; safe-area tokens that are nothing in the app

- Author: alneb
- Date: 2026-12-14

 web/index.html                 |   2 +-
 web/src/App.svelte             |  60 +++------
 web/src/Pair.svelte            | 277 +++++++++++++++++++++++++++++++++--------
 web/src/lib/SignInFrame.svelte |  62 +++++++++
 web/src/lib/pairing.test.ts    |  58 +++++++++
 web/src/lib/pairing.ts         |  84 +++++++++++++
 web/src/main.ts                |   3 +
 web/src/styles/tokens.css      |  14 +++
 8 files changed, 463 insertions(+), 97 deletions(-)

### 66f37897 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 77 +++++++++++++++++++++++++++++++++++++++++++++++++++------
 1 file changed, 70 insertions(+), 7 deletions(-)

### 80e4146f — feat(release): the desktop app as a Flatpak. Every release carries chorus-X.Y.Z-x86_64.flatpak, a single-file bundle of the same binary as the .deb, repackaged into GNOME 51 from Flathub (apps/chorus/flatpak: manifest org.chorus.app, launcher, AppStream metainfo, bundle.sh which CI and a desktop both run); network, display, GPU and sound only. DEPLOY says how to install it; APP §8 the prior art, the choice and what was checked; gaps G-400–G-405

- Author: alneb
- Date: 2026-12-14

 .github/workflows/release.yml                      | 45 +++++++++++++++++--
 apps/chorus/flatpak/bundle.sh                      | 50 +++++++++++++++++++++
 apps/chorus/flatpak/org.chorus.app.desktop         | 12 +++++
 apps/chorus/flatpak/org.chorus.app.metainfo.xml.in | 38 ++++++++++++++++
 apps/chorus/flatpak/org.chorus.app.yml             | 52 ++++++++++++++++++++++
 docs/CREDITS.md                                    | 12 +++++
 docs/DEPLOY.md                                     | 25 +++++++++++
 docs/GAPS.md                                       | 13 ++++--
 docs/INDEX.md                                      |  5 ++-
 docs/design/APP.md                                 | 47 +++++++++++++++++++
 10 files changed, 290 insertions(+), 9 deletions(-)

### bec8cbdc — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 115 +++++++++++++++++++++++++++++++++++++++++++-------------
 1 file changed, 88 insertions(+), 27 deletions(-)

### 9fe3011f — Merge the gaps work: the OIDC admin group follows the IdP's groups at every login (userinfo behind Authelia); ListenBrainz suggestions no longer fail on a large answer

- Author: alneb
- Date: 2026-12-14

### 65584bb7 — style(suggestions): the quiet ListenBrainz note ends in a semicolon, as clippy's pedantic gate asks

- Author: alneb
- Date: 2026-12-14

 crates/chorus-server/src/suggesting.rs | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)

### a97b81e6 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 120 +++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 114 insertions(+), 6 deletions(-)

### 807c821c — Merge the catalogue work: every listen, like and playlist song says which song it is; guesses kept with a ?; a Loved songs page

- Author: alneb
- Date: 2026-12-14

### 2b3ed4ac — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 73 +++++++++++++++++++++++++++++++++++++++++++++------------
 1 file changed, 58 insertions(+), 15 deletions(-)

### 035ccbdb — fix(android): the phone shows chorus's own icons: build.sh copies the generated icons into the Android project on every build (tauri android init copies them only once), and the notification and status bar use a white chorus glyph instead of Android's play icon

- Author: alneb
- Date: 2026-12-14

 apps/chorus/android/PlaybackService.kt             |   2 +-
 apps/chorus/build.sh                               |   2 ++
 .../icons/android/drawable-hdpi/ic_stat_chorus.png | Bin 0 -> 657 bytes
 .../icons/android/drawable-mdpi/ic_stat_chorus.png | Bin 0 -> 534 bytes
 .../android/drawable-xhdpi/ic_stat_chorus.png      | Bin 0 -> 806 bytes
 .../android/drawable-xxhdpi/ic_stat_chorus.png     | Bin 0 -> 1116 bytes
 .../android/drawable-xxxhdpi/ic_stat_chorus.png    | Bin 0 -> 1447 bytes
 .../android/mipmap-hdpi/ic_launcher_foreground.png | Bin 2686 -> 2686 bytes
 .../android/mipmap-mdpi/ic_launcher_foreground.png | Bin 1856 -> 1856 bytes
 .../mipmap-xhdpi/ic_launcher_foreground.png        | Bin 3631 -> 3631 bytes
 .../mipmap-xxhdpi/ic_launcher_foreground.png       | Bin 5459 -> 5459 bytes
 .../mipmap-xxxhdpi/ic_launcher_foreground.png      | Bin 7546 -> 7546 bytes
 apps/chorus/icons/icon.icns                        | Bin 211662 -> 211662 bytes
 docs/scripts/icons.sh                              |   9 +++++++++
 14 files changed, 12 insertions(+), 1 deletion(-)

### ff102b02 — docs: one catalogue — steps 2–5 built (rows say their song, guesses kept, Loved songs, looked up on view), what the UI work asked of the data model and where it stands, what is left ranked (G-369–G-378)

- Author: alneb
- Date: 2026-12-14

 docs/GAPS.md                   | 21 +++++++++----
 docs/REFACTOR-one-catalogue.md | 67 ++++++++++++++++++++++++++++++++++++++++--
 2 files changed, 81 insertions(+), 7 deletions(-)

### 6179cc2f — feat: a Loved songs page in the library lists every song you loved, owned or streamed, with Play, Shuffle and "Owned only"; songs loved by name only that no service has been matched to are listed under it

- Author: alneb
- Date: 2026-12-14

 web/src/Shell.svelte              |  4 ++-
 web/src/lib/router.svelte.ts      |  4 +--
 web/src/lib/ui/LibraryHead.svelte |  4 +--
 web/src/lib/ui/SideBar.svelte     |  1 +
 web/src/pages/Loved.svelte        | 76 +++++++++++++++++++++++++++++++++++++++
 5 files changed, 84 insertions(+), 5 deletions(-)

### d90284a9 — feat: History shows every listen as a song (cover, album and artist links, plays at once), a best guess with a "?" that opens what else it could be; a playlist song nobody is sure of plays its best guess in its own place in the list, and songs on screen never looked up are looked up while you look

- Author: alneb
- Date: 2026-12-14

 web/src/lib/song.ts             | 37 +++++++++++++++++++++
 web/src/lib/ui/SongTable.svelte | 19 +++++++++--
 web/src/pages/History.svelte    | 73 +++++++++++++++++++++++++++++++++++------
 web/src/pages/Playlist.svelte   | 46 +++++++++++++++++++++++---
 4 files changed, 158 insertions(+), 17 deletions(-)

### 51776362 — Merge branch 'main' into worktree-agent-aa7f08d1f6c70f063

- Author: alneb
- Date: 2026-12-14

### eceebcac — feat: every listen, like and playlist song says which song it is (a song with cover, album and artist, the best guess, or not known yet), and an unsure lookup keeps its best guess instead of forgetting it

- Author: alneb
- Date: 2026-12-14

 ...c2591be62ffeca00d293ab751a8aadc07630ae5dce.json |  50 ++++++++
 ...39e3094067f0db4d4d56cb681bf11218dc199eec7d.json |  12 ++
 ...df6f5283de09ed22d5de4475290dd8654545ecd73f.json |  50 ++++++++
 ...96355e1c6f9b750875f152c837536c47eea2570cf4.json |  38 ++++++
 ...6909fc57be22c0f909991e18460412faea9f365b24.json |  38 ++++++
 ...59d210ae899ee3722ee5ac9eb85d7062c7b13e2ea0.json |  12 ++
 crates/chorus-api/src/lib.rs                       |   1 +
 crates/chorus-api/src/likes.rs                     |   4 +
 crates/chorus-api/src/links.rs                     |   2 +-
 crates/chorus-api/src/playlists.rs                 |   8 +-
 crates/chorus-api/src/plays.rs                     |  11 ++
 crates/chorus-api/src/song.rs                      |  72 +++++++++++
 crates/chorus-api/tests/it/links.rs                |  18 ++-
 crates/chorus-api/tests/it/playlists.rs            |  73 +++++++++++
 crates/chorus-client-core/src/listens.rs           |   1 +
 crates/chorus-client-core/src/writes.rs            |   5 +
 crates/chorus-domain/src/link.rs                   |   5 +-
 crates/chorus-server/src/discover.rs               |  22 ++--
 crates/chorus-services/src/discover/hits.rs        |  67 ++++++++++-
 crates/chorus-services/src/guess.rs                |  36 ++++++
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/model.rs                |   2 +-
 crates/chorus-services/src/per_user.rs             |  11 +-
 crates/chorus-services/src/playlists.rs            |  75 +++++++++---
 crates/chorus-services/src/scrobble/streams.rs     |  16 ++-
 crates/chorus-store/migrations/0005_song_guess.sql |  23 ++++
 crates/chorus-store/src/guess.rs                   | 133 +++++++++++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/merge.rs                   |   2 +
 crates/chorus-store/src/playlist.rs                |   5 +-
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/likes.rs                    |   5 +
 crates/chorus-wire/src/playlists.rs                |   5 +
 crates/chorus-wire/src/plays.rs                    |   5 +
 crates/chorus-wire/src/song.rs                     |  48 ++++++++
 docs/api/openapi.json                              | 107 +++++++++++++++++
 docs/design/SCROBBLES.md                           |  14 ++-
 web/src/lib/api/schema.ts                          |  34 +++++-
 web/src/pages/Links.svelte                         |   2 +-
 39 files changed, 966 insertions(+), 50 deletions(-)

### 6e826195 — Merge branch 'main' into worktree-agent-a5bf955cc0012508f

- Author: alneb
- Date: 2026-12-14

### 7b136491 — fix(oidc): a member of the admin group is admin at every login, also behind Authelia 4.39 where the groups come only from userinfo; a login where the IdP names no groups (userinfo down or silent, a TUI device-flow login) leaves the role as it is instead of demoting the admin; the rule is written in AUTH.md, and the TUI's device-flow login that can't ask userinfo is G-369

- Author: alneb
- Date: 2026-12-14

 crates/chorus-api/tests/it/common/mod.rs | 22 +++++++---
 crates/chorus-api/tests/it/modes.rs      | 68 +++++++++++++++++++++++++++---
 crates/chorus-auth/src/device_flow.rs    |  5 ++-
 crates/chorus-auth/src/oidc.rs           | 72 ++++++++++++++++++++++++--------
 docs/GAPS.md                             |  7 ++--
 docs/design/AUTH.md                      |  3 ++
 6 files changed, 143 insertions(+), 34 deletions(-)

### b8bf0cdf — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 109 ++++++++++++++++++++++++++++++++++++++++++++++++--------
 1 file changed, 94 insertions(+), 15 deletions(-)

### f6ee0324 — feat: chorus has its icon — three voices rising into one note — in the desktop app, on Android (an adaptive icon on deep purple), in the browser tab and on a phone's home screen; one master SVG, and docs/scripts/icons.sh makes every size

- Author: alneb
- Date: 2026-12-14

 .github/workflows/release.yml                      |   1 -
 apps/chorus/.gitignore                             |   2 -
 apps/chorus/build.sh                               |   2 +-
 apps/chorus/icons/128x128.png                      | Bin 0 -> 9387 bytes
 apps/chorus/icons/128x128@2x.png                   | Bin 0 -> 19822 bytes
 apps/chorus/icons/32x32.png                        | Bin 0 -> 1700 bytes
 apps/chorus/icons/64x64.png                        | Bin 0 -> 4073 bytes
 apps/chorus/icons/Square107x107Logo.png            | Bin 0 -> 7678 bytes
 apps/chorus/icons/Square142x142Logo.png            | Bin 0 -> 10421 bytes
 apps/chorus/icons/Square150x150Logo.png            | Bin 0 -> 11163 bytes
 apps/chorus/icons/Square284x284Logo.png            | Bin 0 -> 22123 bytes
 apps/chorus/icons/Square30x30Logo.png              | Bin 0 -> 1592 bytes
 apps/chorus/icons/Square310x310Logo.png            | Bin 0 -> 24361 bytes
 apps/chorus/icons/Square44x44Logo.png              | Bin 0 -> 2629 bytes
 apps/chorus/icons/Square71x71Logo.png              | Bin 0 -> 4666 bytes
 apps/chorus/icons/Square89x89Logo.png              | Bin 0 -> 6116 bytes
 apps/chorus/icons/StoreLogo.png                    | Bin 0 -> 3005 bytes
 .../android/mipmap-anydpi-v26/ic_launcher.xml      |   5 +++
 .../icons/android/mipmap-hdpi/ic_launcher.png      | Bin 0 -> 172 bytes
 .../android/mipmap-hdpi/ic_launcher_foreground.png | Bin 0 -> 2686 bytes
 .../android/mipmap-hdpi/ic_launcher_round.png      | Bin 0 -> 248 bytes
 .../icons/android/mipmap-mdpi/ic_launcher.png      | Bin 0 -> 172 bytes
 .../android/mipmap-mdpi/ic_launcher_foreground.png | Bin 0 -> 1856 bytes
 .../android/mipmap-mdpi/ic_launcher_round.png      | Bin 0 -> 241 bytes
 .../icons/android/mipmap-xhdpi/ic_launcher.png     | Bin 0 -> 274 bytes
 .../mipmap-xhdpi/ic_launcher_foreground.png        | Bin 0 -> 3631 bytes
 .../android/mipmap-xhdpi/ic_launcher_round.png     | Bin 0 -> 419 bytes
 .../icons/android/mipmap-xxhdpi/ic_launcher.png    | Bin 0 -> 428 bytes
 .../mipmap-xxhdpi/ic_launcher_foreground.png       | Bin 0 -> 5459 bytes
 .../android/mipmap-xxhdpi/ic_launcher_round.png    | Bin 0 -> 678 bytes
 .../icons/android/mipmap-xxxhdpi/ic_launcher.png   | Bin 0 -> 570 bytes
 .../mipmap-xxxhdpi/ic_launcher_foreground.png      | Bin 0 -> 7546 bytes
 .../android/mipmap-xxxhdpi/ic_launcher_round.png   | Bin 0 -> 908 bytes
 .../android/values/ic_launcher_background.xml      |   4 ++
 apps/chorus/icons/icon.icns                        | Bin 0 -> 211662 bytes
 apps/chorus/icons/icon.ico                         | Bin 0 -> 34762 bytes
 apps/chorus/icons/icon.png                         | Bin 1816 -> 43581 bytes
 apps/chorus/icons/ios/AppIcon-20x20@1x.png         | Bin 0 -> 961 bytes
 apps/chorus/icons/ios/AppIcon-20x20@2x-1.png       | Bin 0 -> 2302 bytes
 apps/chorus/icons/ios/AppIcon-20x20@2x.png         | Bin 0 -> 2302 bytes
 apps/chorus/icons/ios/AppIcon-20x20@3x.png         | Bin 0 -> 3779 bytes
 apps/chorus/icons/ios/AppIcon-29x29@1x.png         | Bin 0 -> 1493 bytes
 apps/chorus/icons/ios/AppIcon-29x29@2x-1.png       | Bin 0 -> 3572 bytes
 apps/chorus/icons/ios/AppIcon-29x29@2x.png         | Bin 0 -> 3572 bytes
 apps/chorus/icons/ios/AppIcon-29x29@3x.png         | Bin 0 -> 5925 bytes
 apps/chorus/icons/ios/AppIcon-40x40@1x.png         | Bin 0 -> 2302 bytes
 apps/chorus/icons/ios/AppIcon-40x40@2x-1.png       | Bin 0 -> 5402 bytes
 apps/chorus/icons/ios/AppIcon-40x40@2x.png         | Bin 0 -> 5402 bytes
 apps/chorus/icons/ios/AppIcon-40x40@3x.png         | Bin 0 -> 8702 bytes
 apps/chorus/icons/ios/AppIcon-512@2x.png           | Bin 0 -> 64658 bytes
 apps/chorus/icons/ios/AppIcon-60x60@2x.png         | Bin 0 -> 8702 bytes
 apps/chorus/icons/ios/AppIcon-60x60@3x.png         | Bin 0 -> 13478 bytes
 apps/chorus/icons/ios/AppIcon-76x76@1x.png         | Bin 0 -> 5047 bytes
 apps/chorus/icons/ios/AppIcon-76x76@2x.png         | Bin 0 -> 11267 bytes
 apps/chorus/icons/ios/AppIcon-83.5x83.5@2x.png     | Bin 0 -> 12450 bytes
 apps/chorus/icons/master/chorus-glyph.svg          |  10 +++++
 apps/chorus/icons/master/chorus.svg                |  11 +++++
 docs/INDEX.md                                      |   1 +
 docs/design/ICON.md                                |  47 +++++++++++++++++++++
 docs/scripts/icons.sh                              |  43 +++++++++++++++++++
 web/index.html                                     |   3 ++
 web/src/icons/apple-touch-icon.png                 | Bin 0 -> 8539 bytes
 web/src/icons/favicon.ico                          | Bin 0 -> 15086 bytes
 web/src/icons/favicon.svg                          |  11 +++++
 64 files changed, 136 insertions(+), 4 deletions(-)

### 346ba67a — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 81 ++++++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 75 insertions(+), 6 deletions(-)

### 296225ea — Merge main into worktree-agent-aa972345e88068a74

- Author: alneb
- Date: 2026-12-14

### 8517a8b5 — feat: a listen's right click and “…” give the same menu: a linked listen has its song's full menu and Delete; a listen known only by its words can be played (looked up, best guess confirmed with “It’s right”), linked or deleted from it

- Author: alneb
- Date: 2026-12-14

 docs/REFACTOR-ui-interactions.md  | 62 +++++++++++++++++++++++++++++++++++----
 web/src/lib/actions/model.test.ts |  5 ++++
 web/src/lib/actions/model.ts      |  6 ++++
 web/src/lib/ui/actions.ts         | 35 ++++++++++++++++++----
 web/src/pages/History.svelte      | 36 +++++++----------------
 5 files changed, 108 insertions(+), 36 deletions(-)

### 5f883569 — fix(suggestions): a big artist's best-known songs are read from the first rows of ListenBrainz's answer instead of refused at 4 MiB; one artist that fails no longer costs the person their songs to try; a ListenBrainz outage is noted quietly and retried, warned about only after half a day; an answer that is not ListenBrainz's JSON says what came (status, content type, size, first characters)

- Author: alneb
- Date: 2026-12-14

 crates/chorus-providers/src/http.rs                | 180 ++++++++++++++++++++-
 crates/chorus-providers/src/listenbrainz.rs        |  85 ++++++++--
 .../chorus-providers/tests/it/bounded_answers.rs   |  31 ++++
 .../chorus-providers/tests/it/listenbrainz_sink.rs |   5 +-
 crates/chorus-server/src/suggesting.rs             | 128 ++++++++++++---
 docs/REFACTOR-discovery-unified.md                 |   8 +
 docs/design/SINKS-IMPORTS.md                       |   4 +
 7 files changed, 406 insertions(+), 35 deletions(-)

### 185760a8 — feat: one menu for each kind of thing, the same from the “…”, a right click, a long press and the menu key; every song row has the full song menu; album cards get a “…” and the album's own menu; artists, playlists in the side bar, the queue and the playing song get theirs; songs can be picked with Ctrl and Shift (Ctrl+A for all) and acted on together; arrows, Enter and Delete work in song lists; songs can be dragged onto a playlist in the side bar or onto the queue

- Author: alneb
- Date: 2026-12-14

 docs/CREDITS.md                       |   3 +-
 docs/INDEX.md                         |   2 +
 docs/REFACTOR-ui-interactions.md      | 126 +++++++++++++
 web/src/lib/actions/model.test.ts     | 117 ++++++++++++
 web/src/lib/actions/model.ts          | 187 +++++++++++++++++++
 web/src/lib/actions/selection.test.ts |  49 +++++
 web/src/lib/actions/selection.ts      |  51 ++++++
 web/src/lib/ui/AlbumCard.svelte       |  40 +++-
 web/src/lib/ui/MenuHost.svelte        |   6 +
 web/src/lib/ui/PlayerBar.svelte       |   4 +-
 web/src/lib/ui/SideBar.svelte         |  10 +-
 web/src/lib/ui/SongTable.svelte       | 146 ++++++++++++---
 web/src/lib/ui/StreamRow.svelte       |   7 +-
 web/src/lib/ui/UpNext.svelte          |  35 +++-
 web/src/lib/ui/actions.ts             | 335 ++++++++++++++++++++++++++++------
 web/src/lib/ui/drag.svelte.ts         |  79 ++++++++
 web/src/lib/ui/icons.ts               |   1 +
 web/src/lib/ui/menu.svelte.ts         |  32 +++-
 web/src/lib/ui/playlistActs.ts        |  60 ++++++
 web/src/lib/ui/sharing.svelte.ts      |   8 +
 web/src/pages/Album.svelte            |   8 +-
 web/src/pages/Artist.svelte           |   5 +-
 web/src/pages/Grid.svelte             |   3 +-
 web/src/pages/Playlist.svelte         | 102 +++--------
 web/src/pages/Song.svelte             |  10 +-
 web/src/styles/base.css               |  16 ++
 26 files changed, 1241 insertions(+), 201 deletions(-)

### 89f49bca — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 869 +++++++++++++++++++++++++++++---------------------------
 1 file changed, 450 insertions(+), 419 deletions(-)

### cfd18abb — feat(release): a tag vX.Y.Z publishes a GitHub release with chorusd and the terminal client for Linux (x86_64, aarch64 when it builds), the desktop app as .deb, .rpm and .AppImage, and the signed APK, all at the tag's version, with SHA256SUMS and the tag's message as the text; a run by hand builds everything without publishing. The README says what chorus is now: one catalogue of owned and streamed music, discovery, history, the apps

- Author: alneb
- Date: 2026-12-14

 .github/workflows/android.yml |  22 ++---
 .github/workflows/image.yml   |   2 +-
 .github/workflows/release.yml | 203 ++++++++++++++++++++++++++++++++++++++++++
 README.md                     | 137 +++++++++++++++++++---------
 apps/chorus/build.sh          |   5 +-
 docs/DEPLOY.md                |   6 ++
 docs/design/APP.md            |   4 +-
 7 files changed, 322 insertions(+), 57 deletions(-)

### 8c3fea2f — docs: one catalogue — where owned and streamed music still differ (every page and the API behind it), what other systems do, the model to reach (every row that names a song says which song it is: sure, a kept guess, or not known yet) and the plan

- Author: alneb
- Date: 2026-12-14

 docs/INDEX.md                  |   2 +
 docs/REFACTOR-one-catalogue.md | 228 +++++++++++++++++++++++++++++++++++++++++
 2 files changed, 230 insertions(+)

### e623994c — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 109 +++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 104 insertions(+), 5 deletions(-)

### cf7d680c — feat: playlist songs keep the dates their file gives, and lists sort by last song added or when the list was made; History marks a listen a scrobble service has not taken yet and shows what plays now; an administrator enters the installation's Last.fm API account in Settings (sealed, in use at once); artist and search pages show one card per thing, owned or streamed, with an "Owned only" filter; a playlist song nobody is sure about plays the best guess, with the alternatives behind a "?"; CI signs the APK with the one release key

- Author: alneb
- Date: 2026-12-14

 .github/workflows/android.yml                      |  63 ++++++
 ...3db22e06ae315d9f1136039eba686fae0a5c6c77cf.json |  12 ++
 ...72dbd08d79df72d1dd307b57f0d21157b866196b2b.json |  12 ++
 ...ecf8474fb0f85f3857d8134d00095f621572c100b1.json |  26 +++
 ...4e2c42cb5fbac0c9c07f15acbc02cab3ef5807c4b.json} |  20 +-
 ...d92e4bd9d240cad96788c10d8377737f65ba5f503e.json |  86 ++++++++
 Cargo.lock                                         |   1 +
 crates/chorus-api/src/lib.rs                       |   2 +
 crates/chorus-api/src/playlists.rs                 |   2 +
 crates/chorus-api/src/plays.rs                     |  35 ++-
 crates/chorus-api/src/ports.rs                     |   6 +
 crates/chorus-api/src/sinks.rs                     |  23 +-
 crates/chorus-api/tests/it/accounts.rs             |   5 +
 crates/chorus-auth/src/seal.rs                     |  37 +++-
 crates/chorus-client-core/src/library.rs           |  14 +-
 crates/chorus-client-core/src/listens.rs           |   8 +-
 crates/chorus-client-core/src/search.rs            |   2 +
 crates/chorus-client-core/src/sorting.rs           |  14 +-
 crates/chorus-client-core/tests/it/layers.rs       |   2 +
 crates/chorus-client-core/tests/it/parity.rs       |   1 +
 crates/chorus-client-core/tests/view-examples.json |   4 +-
 crates/chorus-server/src/api_ports.rs              |  47 ++++-
 crates/chorus-server/src/cli_parity.rs             |   1 +
 crates/chorus-server/src/lastfm_app.rs             | 121 +++++++++++
 crates/chorus-server/src/lib.rs                    |   1 +
 crates/chorus-server/src/main.rs                   |  12 +-
 crates/chorus-server/src/sink_cmd.rs               |  10 +-
 crates/chorus-server/src/sinks.rs                  | 103 ++++-----
 crates/chorus-server/tests/it/sinks.rs             |   3 +-
 crates/chorus-services/Cargo.toml                  |   2 +
 crates/chorus-services/src/model.rs                |   4 +-
 crates/chorus-services/src/per_user.rs             |   6 +-
 .../chorus-services/src/playlist_files/import.rs   |  37 +++-
 crates/chorus-services/src/playlist_files/jspf.rs  |  29 ++-
 crates/chorus-services/src/playlist_files/m3u8.rs  |   1 +
 crates/chorus-services/src/playlist_files/mod.rs   |   3 +
 crates/chorus-services/src/playlist_files/sync.rs  |   8 +-
 crates/chorus-services/src/playlist_files/xspf.rs  |   1 +
 .../chorus-store/migrations/0004_server_secret.sql |   8 +
 crates/chorus-store/src/lib.rs                     |   4 +-
 crates/chorus-store/src/playlist.rs                |  26 ++-
 crates/chorus-store/src/scrobble.rs                |  43 ++++
 crates/chorus-store/src/sink.rs                    |  23 ++
 crates/chorus-tui/src/app/sort.rs                  |   2 +
 crates/chorus-tui/src/playlist_edit.rs             |   2 +
 crates/chorus-tui/tests/render.rs                  |   5 +
 crates/chorus-wire/src/playlists.rs                |   6 +
 crates/chorus-wire/src/plays.rs                    |  38 ++++
 crates/chorus-wire/src/sinks.rs                    |  14 ++
 docs/DEBT.md                                       | 168 +++++++--------
 docs/DEPLOY.md                                     |   3 +-
 docs/api/openapi.json                              | 235 +++++++++++++++++++++
 docs/debt-baseline.json                            |   2 +-
 docs/design/APP.md                                 |   5 +-
 docs/design/CAPABILITIES.md                        |   4 +-
 docs/design/CLIENT-CORE.md                         |   2 +
 docs/design/SCROBBLES.md                           |   2 +-
 web/src/lib/api/schema.ts                          | 148 +++++++++++++
 web/src/lib/data.ts                                |   3 +
 web/src/lib/found.ts                               |  23 +-
 web/src/lib/prefs.svelte.ts                        |   7 +-
 web/src/lib/ui/AlbumCard.svelte                    |  15 +-
 web/src/lib/ui/FoundCards.svelte                   |  28 +--
 web/src/lib/ui/FoundOne.svelte                     |  25 +++
 web/src/lib/ui/ListedSongs.svelte                  |  31 ++-
 web/src/lib/ui/Match.svelte                        |  89 +++-----
 web/src/lib/ui/OwnedOnly.svelte                    |   7 +
 web/src/lib/ui/Shelf.svelte                        |  12 +-
 web/src/lib/ui/StreamRow.svelte                    |  14 +-
 web/src/lib/ui/Streams.svelte                      |  25 ++-
 web/src/lib/ui/WholeArtist.svelte                  |   9 +-
 web/src/lib/ui/icons.ts                            |   1 +
 web/src/lib/ui/settings/Scrobbling.svelte          |  22 +-
 web/src/lib/ui/tidy/Questions.svelte               |   9 -
 web/src/lib/view.ts                                |   9 +-
 web/src/pages/Artist.svelte                        |  47 ++++-
 web/src/pages/Discover.svelte                      |   3 +-
 web/src/pages/History.svelte                       |  34 ++-
 web/src/pages/Playlist.svelte                      |   1 -
 web/src/pages/Playlists.svelte                     |   4 +-
 web/src/pages/Search.svelte                        |  25 ++-
 web/src/pages/Settings.svelte                      |   2 +-
 82 files changed, 1602 insertions(+), 347 deletions(-)

### 9bdbc073 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 122 +++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 116 insertions(+), 6 deletions(-)

### 4e1b0d27 — feat: one catalogue — listened songs the library lacks are found at the providers (in the background, and when clicked); the song page lists every version the services have; one album page with the songs that are missing, played and downloaded with the rest; artists by name open one page; names and lyrics in other scripts show their Latin reading, and search finds them by it

- Author: alneb
- Date: 2026-12-14

 ...537dc81de37d3076d24ec690ccd8c02bbb0a20b38.json} |   4 +-
 ...7dd9fecfb2a004988e2cd827af77d942178f75707f.json |  26 +++
 ...d8c8738f27d54bba46fe071ac271e92ef1035de70f.json |  26 +++
 ...d075f2e9247841dd2d0946b652a6cde891b5ed881c.json | 170 ++++++++++++++
 ...425eb1b2e7dac6179a5fc41b51d4ed99cfac7750b.json} |  16 +-
 ...a424cda63c790a59cf01fa21dc600a20a94ccf2a43.json |  26 +++
 ...693f5725bbeed11b1b159db1a2cbac60b1c05e87fd.json |  21 ++
 ...5f0b6b4163a36348c6e459149f8a2451d1f0dbdb19.json |  12 +
 Cargo.lock                                         |  28 ++-
 Cargo.toml                                         |   3 +
 crates/chorus-api/src/catalog.rs                   |  18 ++
 crates/chorus-api/src/lib.rs                       |   4 +
 crates/chorus-api/src/links.rs                     |  26 +++
 crates/chorus-api/src/playlists.rs                 |  18 +-
 crates/chorus-api/src/romanise.rs                  |  34 +++
 crates/chorus-api/src/whole.rs                     |   8 +-
 crates/chorus-api/tests/it/links.rs                |  63 +++++
 crates/chorus-api/tests/it/whole.rs                |  28 +++
 crates/chorus-client-core/src/catalog.rs           |   4 +
 crates/chorus-client-core/src/listens.rs           |  12 +
 crates/chorus-client-core/tests/it/layers.rs       |   5 +
 crates/chorus-client-core/tests/it/parity.rs       |   1 +
 crates/chorus-domain/src/audio.rs                  |   8 +
 crates/chorus-domain/src/link.rs                   |  14 ++
 crates/chorus-domain/src/matching.rs               |   8 +-
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-search/Cargo.toml                    |   2 +
 crates/chorus-search/src/index.rs                  |   5 +-
 crates/chorus-search/src/lib.rs                    |   2 +
 crates/chorus-search/src/romanise.rs               |  63 +++++
 crates/chorus-server/src/discover.rs               |  32 ++-
 crates/chorus-services/src/discover/identify.rs    |  55 +++++
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/playback.rs             |   7 +-
 crates/chorus-services/src/romanise.rs             |  29 +++
 crates/chorus-services/src/scrobble/links.rs       |   5 +-
 crates/chorus-services/src/scrobble/links_tests.rs |  11 +-
 crates/chorus-services/src/scrobble/mod.rs         |   1 +
 crates/chorus-services/src/scrobble/streams.rs     | 118 ++++++++++
 crates/chorus-services/src/whole.rs                |  96 ++++++--
 .../chorus-store/migrations/0003_listen_lookup.sql |  11 +
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/links.rs                   |  64 ++---
 crates/chorus-store/src/listen_lookup.rs           |  75 ++++++
 crates/chorus-store/src/release_facts.rs           |  32 ++-
 crates/chorus-store/src/remote.rs                  |  37 +++
 crates/chorus-store/src/scrobble.rs                |  83 ++-----
 crates/chorus-store/src/source_link.rs             |  12 +-
 crates/chorus-wire/src/discover.rs                 |  10 +
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/links.rs                    |   6 +-
 crates/chorus-wire/src/romanise.rs                 |  17 ++
 docs/AUDIT-owner-requests.md                       |   2 +-
 docs/CREDITS.md                                    |   5 +
 docs/DEBT.md                                       | 185 +++++++--------
 docs/GAPS.md                                       |   8 +-
 docs/api/openapi.json                              | 258 ++++++++++++++++++++-
 docs/debt-baseline.json                            |   6 +-
 docs/design/API-LIBRARY-MODEL.md                   |   1 +
 docs/design/CAPABILITIES.md                        |   7 +-
 docs/design/CLIENT-CORE.md                         |   4 +
 docs/design/METADATA.md                            |  23 +-
 docs/design/SCROBBLES.md                           |  18 ++
 web/src/lib/api/schema.ts                          | 208 ++++++++++++++++-
 web/src/lib/format.ts                              |  14 +-
 web/src/lib/found.ts                               |   6 +-
 web/src/lib/listening.ts                           |  13 +-
 web/src/lib/romanised.svelte.ts                    |  41 ++++
 web/src/lib/router.svelte.ts                       |   6 +
 web/src/lib/ui/AlbumCard.svelte                    |   3 +-
 web/src/lib/ui/FoundCards.svelte                   |   3 +-
 web/src/lib/ui/HistoryHead.svelte                  |   2 +-
 web/src/lib/ui/Latin.svelte                        |  21 ++
 web/src/lib/ui/ListedSongs.svelte                  |  10 +-
 web/src/lib/ui/Load.svelte                         |   6 +-
 web/src/lib/ui/Lyrics.svelte                       |   5 +-
 web/src/lib/ui/NowPanel.svelte                     |   4 +-
 web/src/lib/ui/PageHead.svelte                     |   3 +-
 web/src/lib/ui/PlayerBar.svelte                    |   7 +-
 web/src/lib/ui/SongTable.svelte                    |  18 +-
 web/src/lib/ui/StreamRow.svelte                    |  29 ++-
 web/src/lib/ui/Streams.svelte                      |  21 +-
 web/src/lib/ui/Versions.svelte                     |  43 ++++
 web/src/lib/ui/icons.ts                            |   1 +
 web/src/pages/Album.svelte                         |  53 +++--
 web/src/pages/Found.svelte                         |  15 +-
 web/src/pages/FoundArtist.svelte                   |  12 +-
 web/src/pages/History.svelte                       |  44 +++-
 web/src/pages/Links.svelte                         |  42 ++--
 web/src/pages/Now.svelte                           |   7 +-
 web/src/pages/Search.svelte                        |   2 +-
 web/src/pages/Song.svelte                          |   2 +
 web/src/pages/Stats.svelte                         |  25 +-
 93 files changed, 2185 insertions(+), 359 deletions(-)

### 9252e3f6 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 26 ++++++++++++++++++++++----
 1 file changed, 22 insertions(+), 4 deletions(-)

### b1035422 — fix(web): lyrics already shown open instantly (kept per recording for the tab)

- Author: alneb
- Date: 2026-12-14

 web/src/lib/ui/Lyrics.svelte | 16 +++++++++++++++-
 1 file changed, 15 insertions(+), 1 deletion(-)

### a325c6f8 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 26 ++++++++++++++++++++++----
 1 file changed, 22 insertions(+), 4 deletions(-)

### 114b67ce — fix(extract): the memory cap measures PSS, not summed RSS (each deno's shared libraries were counted again: 332 MiB RSS was 62 MiB PSS)

- Author: alneb
- Date: 2026-12-14

 crates/chorus-providers/src/extract/proc.rs | 22 +++++++++++++++++++++-
 1 file changed, 21 insertions(+), 1 deletion(-)

### 6505c1f7 — docs: history

- Author: alneb
- Date: 2026-12-14

 docs/HISTORY.md | 62 ++++++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 57 insertions(+), 5 deletions(-)

### 7d8d08a3 — fix: the server's first night — Settings in tabs with an account menu and a signed-out page; apps sign out (their key revoked); playlist search and a folder/flat switch; playlist songs not in the library get their streams looked up in the background; the extractor's memory restart retries its requests (cap 1.5 GiB) instead of pausing YouTube Music; album songs keep the album's cover; round artist pictures; Firefox swipe back/forward; Last.fm API key from a file

- Author: alneb
- Date: 2026-12-14

 ...88f15f6370a5fbf9424054d04b3bf8c692b9b1acab.json | 12 +++++
 ...4ba6cf12541a05d3c79a643d17cfdc862c7111db59.json | 50 ++++++++++++++++++
 apps/chorus/src/lib.rs                             | 10 +++-
 apps/chorus/src/sign_in.rs                         | 19 +++++++
 crates/chorus-api/src/accounts.rs                  | 16 ++++++
 crates/chorus-api/src/lib.rs                       |  1 +
 crates/chorus-client-core/src/api.rs               |  5 ++
 crates/chorus-providers/src/extract/launch.rs      |  2 +-
 crates/chorus-providers/src/extract/mod.rs         | 17 +++++-
 crates/chorus-server/src/discover.rs               | 40 ++++++++++++++-
 crates/chorus-server/src/sinks.rs                  | 18 +++++--
 crates/chorus-server/tests/it/sinks.rs             |  2 +
 crates/chorus-services/src/discover/mod.rs         |  9 +++-
 crates/chorus-services/src/playlists.rs            | 53 +++++++++++++++++++
 .../migrations/0002_playlist_entry_lookup.sql      |  9 ++++
 crates/chorus-store/src/lib.rs                     |  4 +-
 crates/chorus-store/src/playlist.rs                | 52 +++++++++++++++++++
 docs/DEPLOY.md                                     |  6 ++-
 docs/api/openapi.json                              | 32 ++++++++++++
 docs/design/CAPABILITIES.md                        |  1 +
 docs/design/DISCOVERY.md                           |  2 +-
 docs/scripts/unused.py                             |  3 +-
 web/src/App.svelte                                 | 16 ++++--
 web/src/Shell.svelte                               |  5 +-
 web/src/lib/api/schema.ts                          | 46 +++++++++++++++++
 web/src/lib/prefs.svelte.ts                        |  7 ++-
 web/src/lib/router.svelte.ts                       |  7 +++
 web/src/lib/session.ts                             | 18 ++++++-
 web/src/lib/ui/Cover.svelte                        | 10 +++-
 web/src/lib/ui/SideBar.svelte                      | 60 ++++++++++++++++++++--
 web/src/lib/ui/palette.svelte.ts                   |  2 +
 web/src/lib/ui/settings/Devices.svelte             | 38 +++++++++-----
 web/src/lib/ui/settings/Scrobbling.svelte          |  2 +
 web/src/pages/Home.svelte                          | 14 +++++
 web/src/pages/Settings.svelte                      | 19 +++++--
 35 files changed, 557 insertions(+), 50 deletions(-)

### 0341df18 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 29 +++++++++++++++++++++++++----
 1 file changed, 25 insertions(+), 4 deletions(-)

### f0d81604 — fix(oidc): an ID token without the username or groups is completed from the IdP's userinfo endpoint (Authelia 4.39+ leaves them out; the first real login was refused for it)

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/tests/it/common/mod.rs |  9 ++++++
 crates/chorus-api/tests/it/modes.rs      | 43 ++++++++++++++++++++--------
 crates/chorus-auth/src/device_flow.rs    | 15 ++++++----
 crates/chorus-auth/src/oidc.rs           | 49 +++++++++++++++++++++++++++++---
 4 files changed, 94 insertions(+), 22 deletions(-)

### 93d61767 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 27 +++++++++++++++++++++++----
 1 file changed, 23 insertions(+), 4 deletions(-)

### 3d62e9e9 — fix(image): ship requirements-deps.txt beside the extractor so its self-updates work; the no-sandbox warning says why (forced, or nothing usable)

- Author: alneb
- Date: 2026-12-13

 Dockerfile                                 | 2 ++
 crates/chorus-providers/src/extract/mod.rs | 7 ++++++-
 2 files changed, 8 insertions(+), 1 deletion(-)

### 4750562e — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 45 +++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 41 insertions(+), 4 deletions(-)

### 26924c49 — feat: like every song of a playlist at once, and download a whole album in one step

- Author: alneb
- Date: 2026-12-13

 apps/chorus/android/signing.py               |  20 ++++-
 apps/chorus/build.sh                         |   5 +-
 crates/chorus-api/src/lib.rs                 |   1 +
 crates/chorus-api/src/playlists.rs           |  25 ++++++-
 crates/chorus-api/tests/it/ownership.rs      |   1 +
 crates/chorus-api/tests/it/playlists.rs      |  29 ++++++++
 crates/chorus-client-core/src/playlists.rs   |   7 ++
 crates/chorus-client-core/tests/it/layers.rs |   1 +
 crates/chorus-services/src/scrobble/likes.rs |  67 ++++++++++++++++-
 crates/chorus-store/src/like.rs              |  34 ++++++++-
 crates/chorus-store/src/mark.rs              |   2 +-
 crates/chorus-wire/src/playlists.rs          |  22 ++++++
 docs/api/openapi.json                        | 107 +++++++++++++++++++++++++++
 docs/design/CAPABILITIES.md                  |   4 +-
 docs/design/CLIENT-CORE.md                   |   3 +-
 web/src/lib/api/schema.ts                    |  89 ++++++++++++++++++++++
 web/src/lib/found.ts                         |  18 +++++
 web/src/pages/Album.svelte                   |   6 +-
 web/src/pages/Found.svelte                   |   6 +-
 web/src/pages/Playlist.svelte                |  15 +++-
 20 files changed, 441 insertions(+), 21 deletions(-)

### 4cfa9f03 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 79 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 74 insertions(+), 5 deletions(-)

### 60245ef0 — feat: the Server page reworked (an overview with problems, then tabs) and Tidy up inbox-first; the apps keep recent music offline by default

- Author: alneb
- Date: 2026-12-13

 Cargo.lock                                         |   1 +
 Cargo.toml                                         |   1 +
 crates/chorus-api/Cargo.toml                       |   1 +
 crates/chorus-api/src/lib.rs                       |   7 +
 crates/chorus-api/src/ports.rs                     |  10 +
 crates/chorus-api/src/status.rs                    | 332 ++++++++++++
 crates/chorus-auth/src/at_idp.rs                   |   5 +
 crates/chorus-client-core/src/api.rs               |  67 +--
 crates/chorus-client-core/src/api/admin.rs         | 114 ++++
 crates/chorus-client-core/src/offline.rs           |   9 +-
 crates/chorus-client-core/tests/it/layers.rs       |   5 +
 crates/chorus-client-core/tests/it/parity.rs       |  18 +-
 crates/chorus-providers/src/health.rs              |  88 +++
 crates/chorus-providers/src/http.rs                |  22 +-
 crates/chorus-providers/src/lib.rs                 |   1 +
 crates/chorus-server/src/api_ports.rs              |   4 +-
 crates/chorus-server/src/cli_parity.rs             |  11 +-
 crates/chorus-server/src/lib.rs                    |   1 +
 crates/chorus-server/src/log_ring.rs               |  86 +++
 crates/chorus-server/src/main.rs                   |  13 +-
 crates/chorus-services/src/art.rs                  |   5 +
 crates/chorus-services/src/discover/mod.rs         |   5 +
 .../chorus-services/src/discover/stream_cache.rs   |   5 +
 crates/chorus-services/src/disk_cache.rs           |  59 +-
 crates/chorus-services/src/lib.rs                  |   4 +-
 crates/chorus-services/src/settings.rs             |   2 +
 crates/chorus-services/src/transcode.rs            |   5 +
 crates/chorus-store/src/lib.rs                     |   8 +
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/status.rs                   | 151 ++++++
 docs/CREDITS.md                                    |   2 +
 docs/INDEX.md                                      |   3 +
 docs/api/openapi.json                              | 597 +++++++++++++++++++++
 docs/design/APP.md                                 |   2 +-
 docs/design/CAPABILITIES.md                        |   1 +
 docs/design/CLIENT-CORE.md                         |   7 +-
 docs/design/SERVER-PAGE.md                         |  86 +++
 web/src/Shell.svelte                               |   4 +-
 web/src/lib/api/schema.ts                          | 392 ++++++++++++++
 web/src/lib/format.ts                              |  19 +
 web/src/lib/router.svelte.ts                       |  14 +
 web/src/lib/ui/Again.svelte                        |   7 +
 web/src/lib/ui/server/Apps.svelte                  |  33 ++
 web/src/lib/ui/server/Health.svelte                |  54 ++
 web/src/lib/ui/server/Log.svelte                   |  52 ++
 web/src/lib/ui/server/Overview.svelte              |  82 +++
 web/src/lib/ui/server/Storage.svelte               |  58 ++
 web/src/lib/ui/server/Work.svelte                  |  29 +-
 web/src/lib/ui/tidy/Downloads.svelte               |   5 +-
 web/src/pages/Server.svelte                        |  39 +-
 web/src/pages/Tidy.svelte                          |  35 +-
 web/src/styles/base.css                            |  25 +
 52 files changed, 2454 insertions(+), 133 deletions(-)

### f55c1d47 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 38 ++++++++++++++++++++++++++++++++++----
 1 file changed, 34 insertions(+), 4 deletions(-)

### 2e1c4ca7 — refactor: pay back the debt the last commits raised (CI's docs gate failed on it); three exemptions fewer than before

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/login.rs               |  16 +-
 crates/chorus-auth/src/at_idp.rs             |   5 -
 crates/chorus-client-core/src/login.rs       |  10 +-
 crates/chorus-client-core/src/reads.rs       |  95 +++++++-----
 crates/chorus-client-core/tests/it/layers.rs |  21 ++-
 crates/chorus-server/src/idp.rs              | 103 +++++++++++++
 crates/chorus-server/src/main.rs             | 102 +------------
 docs/DEBT.md                                 | 217 +++++++++++++--------------
 docs/debt-baseline.json                      |   4 +-
 docs/design/CAPABILITIES.md                  |   2 +-
 web/src/lib/AppSignIn.svelte                 |  28 +---
 web/src/lib/PasswordLogin.svelte             |  20 +--
 web/src/styles/base.css                      |  22 +++
 13 files changed, 333 insertions(+), 312 deletions(-)

### 87d50108 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 64 ++++++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 59 insertions(+), 5 deletions(-)

### 747f8762 — feat: a device may manage the server when granted (at sign-in, or from a browser), the apps show the Server page then

- Author: alneb
- Date: 2026-12-13

 ...1df0b4f5f2e4bac2f3ed449eb5059ee6dfcc74324e.json |  38 +++++++
 ...660af908c4a0c662b1f8aaec7fbd789481b63bbdab.json |  12 +++
 apps/chorus/src/sign_in.rs                         |   3 +-
 crates/chorus-api/src/accounts.rs                  |  32 +++++-
 crates/chorus-api/src/lib.rs                       |   8 +-
 crates/chorus-api/src/login.rs                     |   5 +-
 crates/chorus-api/src/pairing.rs                   |  23 +++--
 crates/chorus-api/tests/it/accounts.rs             |  31 ++++++
 crates/chorus-api/tests/it/ownership.rs            |   1 +
 crates/chorus-api/tests/it/scopes.rs               |  18 ++--
 crates/chorus-auth/src/pairing.rs                  |  48 +++++++--
 crates/chorus-client-core/src/login.rs             |  29 ++++--
 crates/chorus-client-core/tests/it/admin.rs        |  18 ++--
 crates/chorus-client-core/tests/it/layers.rs       |   5 +-
 crates/chorus-client-core/tests/it/sign_in.rs      |  34 ++++++-
 crates/chorus-client-core/tests/it/support/mod.rs  |   4 +-
 crates/chorus-services/src/accounts.rs             |  24 +++++
 crates/chorus-store/src/auth.rs                    |  24 +++++
 crates/chorus-wire/src/accounts.rs                 |   7 ++
 crates/chorus-wire/src/login.rs                    |   8 ++
 crates/chorus-wire/src/pairing.rs                  |  10 ++
 docs/api/openapi.json                              | 111 ++++++++++++++++++++-
 docs/design/API-SURFACE.md                         |   3 +-
 docs/design/APP.md                                 |   2 +-
 docs/design/AUTH.md                                |   6 ++
 docs/design/CAPABILITIES.md                        |  15 +--
 docs/design/CLIENT-CORE.md                         |   1 +
 docs/design/SETTINGS.md                            |   3 +-
 web/src/Pair.svelte                                |   4 +
 web/src/Shell.svelte                               |   2 +-
 web/src/lib/AppSignIn.svelte                       |  17 ++++
 web/src/lib/api/schema.ts                          | 100 +++++++++++++++++++
 web/src/lib/ui/SideBar.svelte                      |   2 +-
 web/src/lib/ui/settings/Devices.svelte             |  14 ++-
 web/src/pages/Settings.svelte                      |   2 +-
 35 files changed, 596 insertions(+), 68 deletions(-)

### eb81b9f6 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 36 ++++++++++++++++++++++++++++++++----
 1 file changed, 32 insertions(+), 4 deletions(-)

### df4c8728 — fix(auth): chorus starts and serves while the identity provider is down; the IdP is found at first use and retried in the background

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/lib.rs           |   2 +-
 crates/chorus-api/src/login.rs         |  18 +++++
 crates/chorus-api/src/mode.rs          |  11 ++-
 crates/chorus-api/src/pairing.rs       |  35 ++++++++-
 crates/chorus-api/tests/it/modes.rs    |  65 +++++++++++++++-
 crates/chorus-api/tests/it/pairing.rs  |   8 +-
 crates/chorus-api/tests/it/password.rs |   2 +-
 crates/chorus-auth/src/at_idp.rs       | 132 +++++++++++++++++++++++++++++++++
 crates/chorus-auth/src/lib.rs          |   1 +
 crates/chorus-server/src/main.rs       |  40 +++++++---
 docs/design/AUTH.md                    |   8 ++
 11 files changed, 297 insertions(+), 25 deletions(-)

### a64787e2 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 106 ++++++++++++++++++++++++++++++++++++++++++++++++--------
 1 file changed, 92 insertions(+), 14 deletions(-)

### 40a883fb — feat(app): chorus as a Tauri app for Linux and Android (docs/design/APP.md)

- Author: alneb
- Date: 2026-12-13

 apps/chorus/.gitignore                 |    8 +
 apps/chorus/Cargo.lock                 | 7140 ++++++++++++++++++++++++++++++++
 apps/chorus/Cargo.toml                 |   43 +
 apps/chorus/android/MainActivity.kt    |   17 +
 apps/chorus/android/Native.kt          |   32 +
 apps/chorus/android/PlaybackService.kt |  139 +
 apps/chorus/android/manifest.py        |   14 +
 apps/chorus/android/signing.py         |   37 +
 apps/chorus/build.rs                   |    3 +
 apps/chorus/build.sh                   |   31 +
 apps/chorus/capabilities/default.json  |    1 +
 apps/chorus/icons/icon.png             |  Bin 0 -> 1816 bytes
 apps/chorus/src/android.rs             |  140 +
 apps/chorus/src/bridge.rs              |   96 +
 apps/chorus/src/lib.rs                 |  202 +
 apps/chorus/src/main.rs                |    6 +
 apps/chorus/src/media.rs               |   67 +
 apps/chorus/src/offline.rs             |  106 +
 apps/chorus/src/player.rs              |  162 +
 apps/chorus/src/sign_in.rs             |  156 +
 apps/chorus/tauri.conf.json            |   17 +
 docs/design/APP.md                     |   89 +
 22 files changed, 8506 insertions(+)

### dbea9042 — feat(web): the app's side of the page: the connect screen, a player driving the core, offline keep and settings

- Author: alneb
- Date: 2026-12-13

 web/package-lock.json                     |  21 ++
 web/package.json                          |   2 +
 web/src/App.svelte                        |  32 ++-
 web/src/lib/AppSignIn.svelte              | 337 ++++++++++++++++++++++++++++++
 web/src/lib/api/client.ts                 |   6 +-
 web/src/lib/app.ts                        |  49 +++++
 web/src/lib/live.svelte.ts                |  12 +-
 web/src/lib/offline.svelte.ts             |  62 ++++++
 web/src/lib/player/core.svelte.ts         | 200 ++++++++++++++++++
 web/src/lib/player/index.ts               |   4 +-
 web/src/lib/ui/Cover.svelte               |   3 +-
 web/src/lib/ui/KeepHere.svelte            |  27 +++
 web/src/lib/ui/icons.ts                   |   1 +
 web/src/lib/ui/settings/ThisDevice.svelte |  44 ++++
 web/src/pages/Album.svelte                |   3 +-
 web/src/pages/Artist.svelte               |   2 +
 web/src/pages/Playlist.svelte             |   2 +
 web/src/pages/Settings.svelte             |   2 +
 18 files changed, 801 insertions(+), 8 deletions(-)

### 7c9c9cd2 — feat(client-core): every way an app signs in (password, IdP code, pairing, a pasted device key), a login page in front told apart; the bridge's raw requests, pushes and offline answers

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/lib.rs                  |   4 +
 crates/chorus-client-core/src/api.rs          |  43 ++++++++
 crates/chorus-client-core/src/connect.rs      |   6 +-
 crates/chorus-client-core/src/login.rs        | 149 ++++++++++++++++++++++++--
 crates/chorus-client-core/src/reads.rs        |  59 ++++++++++
 crates/chorus-client-core/src/session.rs      |  16 ++-
 crates/chorus-client-core/tests/it/connect.rs |   1 +
 crates/chorus-client-core/tests/it/gate.rs    |  23 ++++
 crates/chorus-client-core/tests/it/layers.rs  |   4 +-
 crates/chorus-client-core/tests/it/main.rs    |   1 +
 crates/chorus-client-core/tests/it/parity.rs  |  54 ++++++++++
 crates/chorus-client-core/tests/it/sign_in.rs |  98 +++++++++++++++++
 crates/chorus-wire/src/login.rs               |   2 +
 docs/api/openapi.json                         |  11 ++
 web/src/lib/api/schema.ts                     |   1 +
 15 files changed, 460 insertions(+), 12 deletions(-)

### d7ef65ad — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 56 ++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 52 insertions(+), 4 deletions(-)

### d13361da — feat(client-core): a login gate's header on every request (API, socket, streams, login); chorus login --gate

- Author: alneb
- Date: 2026-12-13

 crates/chorus-client-core/src/api.rs           |  16 +++-
 crates/chorus-client-core/src/audio/mod.rs     |  29 +++++-
 crates/chorus-client-core/src/audio/source.rs  |  17 ++--
 crates/chorus-client-core/src/connect.rs       |   3 +
 crates/chorus-client-core/src/credentials.rs   |   9 +-
 crates/chorus-client-core/src/gate.rs          | 118 +++++++++++++++++++++++++
 crates/chorus-client-core/src/lib.rs           |   4 +-
 crates/chorus-client-core/src/login.rs         |  21 ++++-
 crates/chorus-client-core/src/player/source.rs |   7 +-
 crates/chorus-client-core/src/player/tests.rs  |   2 +-
 crates/chorus-client-core/src/session.rs       |   2 +-
 crates/chorus-client-core/tests/it/audio.rs    |   2 +-
 crates/chorus-client-core/tests/it/explore.rs  |   1 +
 crates/chorus-client-core/tests/it/gate.rs     |  59 +++++++++++++
 crates/chorus-client-core/tests/it/main.rs     |   1 +
 crates/chorus-client-core/tests/it/plays.rs    |   6 +-
 crates/chorus-client-core/tests/it/session.rs  |   1 +
 crates/chorus-tui/src/login.rs                 |  10 ++-
 crates/chorus-tui/src/main.rs                  |  15 +++-
 crates/chorus-tui/tests/render.rs              |   1 +
 docs/DEPLOY.md                                 |  18 ++++
 21 files changed, 314 insertions(+), 28 deletions(-)

### 09f79ea5 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 32 +++++++++++++++++++++++++++-----
 1 file changed, 27 insertions(+), 5 deletions(-)

### de95e849 — fix: a catalogue that can't be opened leaves the server running, with a warning; readings measured and kept off

- Author: alneb
- Date: 2026-12-13

 crates/chorus-server/src/metadata.rs |  9 ++--
 docs/REFACTOR-discovery-unified.md   |  9 ++++
 docs/scripts/catalogue-readings.py   | 91 ++++++++++++++++++++++++++++++++++++
 3 files changed, 106 insertions(+), 3 deletions(-)

### 434deb7e — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 29 +++++++++++++++++++++++++----
 1 file changed, 25 insertions(+), 4 deletions(-)

### be4d6891 — build: the image on Debian 13 (ffmpeg 7.1, Python 3.13); loudness works with ffmpeg 5.1 too

- Author: alneb
- Date: 2026-12-13

 .github/workflows/image.yml            | 6 ++++--
 Dockerfile                             | 8 ++++----
 crates/chorus-services/src/loudness.rs | 8 ++++++--
 docs/DEPLOY.md                         | 4 +++-
 4 files changed, 17 insertions(+), 9 deletions(-)

### 5022aa1f — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 4231 +++++++++++++++++++++++++++++--------------------------
 1 file changed, 2252 insertions(+), 1979 deletions(-)

### 66066dff — fix: the extractor's sandbox tries bwrap once; inside a container it can't mount /proc, so the container is the sandbox

- Author: alneb
- Date: 2026-12-13

 crates/chorus-providers/src/extract/launch.rs | 28 +++++++++++++++++++++++++--
 docs/DEPLOY.md                                |  8 ++++++++
 docs/REFACTOR-discovery-b1.md                 |  4 ++++
 docs/design/DISCOVERY.md                      |  6 ++++--
 4 files changed, 42 insertions(+), 4 deletions(-)

### 01cff9fd — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 1819 ++++++++++++++++++++++++++++++++++++++++---------------
 1 file changed, 1331 insertions(+), 488 deletions(-)

### afe2e029 — docs: shared songs measured on the real catalogue

- Author: alneb
- Date: 2026-12-13

 docs/REFACTOR-discovery-unified.md | 5 ++++-
 1 file changed, 4 insertions(+), 1 deletion(-)

### 4b9058dd — feat: artists who share songs in the catalogue, a third voice of the suggestions [G-181 part]

- Author: alneb
- Date: 2026-12-13

 ...606c666f626970a86df9fe31064181d6f59ea68037.json |  26 +++++
 ...113ac7313adb0e19c977f17fbe5fc71d0ad9c813dd.json |  12 ++
 ...076847c498ba570fff7bfbe92495bf3eb27deb5edf.json |  12 ++
 ...c39f37656964a9caa97a0f44054dbd129ba5f544f.json} |   4 +-
 ...942de2975af533ce4e0f1fd1cc19670674449a4eeb.json |  21 ++++
 ...6a5a19dfdd192967a9add9d4b18f4365dffc93b291.json |  62 ++++++++++
 crates/chorus-api/src/lib.rs                       |   6 +
 crates/chorus-api/src/playlists.rs                 |   8 +-
 crates/chorus-api/src/recommend.rs                 |   1 +
 crates/chorus-metadata-sources/src/catalogue.rs    |  58 ++++++++-
 .../src/catalogue/document.rs                      |   5 +
 .../chorus-metadata-sources/src/musicbrainz/mod.rs |  68 +++++++++++
 .../src/musicbrainz/records.rs                     |   4 +
 crates/chorus-metadata/Cargo.toml                  |   2 +-
 crates/chorus-metadata/src/lib.rs                  |   2 +
 crates/chorus-metadata/src/lookup.rs               |   7 ++
 crates/chorus-metadata/src/neighbours.rs           |  85 ++++++++++++++
 crates/chorus-metadata/src/weblink.rs              |  22 ++++
 crates/chorus-server/src/discover.rs               |  20 +++-
 crates/chorus-server/src/main.rs                   |  17 +--
 crates/chorus-server/src/metadata.rs               |  21 ++--
 crates/chorus-server/src/weeklies.rs               |  37 ++++--
 crates/chorus-services/src/metadata/mod.rs         |  10 +-
 crates/chorus-services/src/metadata/neighbours.rs  | 130 ++++++++++++++++++---
 .../src/metadata/neighbours_tests.rs               | 130 +++++++++++++++++++++
 crates/chorus-services/src/recommend.rs            |  14 ++-
 crates/chorus-store/migrations/0001_schema.sql     |   2 +-
 crates/chorus-store/src/artist_graph.rs            |   8 +-
 crates/chorus-wire/src/discover.rs                 |   2 +
 docs/REFACTOR-discovery-unified.md                 |  19 ++-
 docs/ROADMAP.md                                    |   4 +-
 docs/api/openapi.json                              |   3 +-
 docs/design/DISCOVERY.md                           |   4 +-
 web/src/lib/api/schema.ts                          |   2 +-
 34 files changed, 749 insertions(+), 79 deletions(-)

### 64c6872c — docs: the blend as built; the API description by hand

- Author: alneb
- Date: 2026-12-13

 docs/GAPS.md                       |  4 +-
 docs/REFACTOR-discovery-unified.md | 22 +++++++++
 docs/api/openapi.json              | 94 ++++++++++++++++++++++++++++++++++++++
 docs/design/CAPABILITIES.md        |  2 +-
 web/src/lib/api/schema.ts          | 24 ++++++++++
 5 files changed, 143 insertions(+), 3 deletions(-)

### 5a4ba9c8 — feat: albums and songs to try on the Discover home [G-183, G-314]

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/recommend.rs        |  44 +++++++++++-
 crates/chorus-api/src/whole.rs            |   2 +-
 crates/chorus-api/tests/it/recommend.rs   |  22 ++++++
 crates/chorus-client-core/src/discover.rs |  51 ++++++++++++++
 crates/chorus-server/src/lib.rs           |   1 +
 crates/chorus-server/src/main.rs          |   2 +-
 crates/chorus-server/src/suggesting.rs    | 107 ++++++++++++++++++++++++++++++
 crates/chorus-server/src/weeklies.rs      |  21 ++++--
 crates/chorus-services/src/services.rs    |   2 +-
 crates/chorus-tui/src/app/full.rs         |  12 +++-
 crates/chorus-tui/src/app/home.rs         |   1 +
 crates/chorus-tui/src/ui/discover.rs      |  15 ++---
 crates/chorus-wire/src/discover.rs        |  24 +++++++
 web/src/pages/Discover.svelte             |  13 ++++
 14 files changed, 294 insertions(+), 23 deletions(-)

### b6ef8108 — feat: albums and songs to try are prepared daily

- Author: alneb
- Date: 2026-12-13

 crates/chorus-domain/src/recommend.rs          |   3 +-
 crates/chorus-providers/src/listenbrainz.rs    | 165 ++++++++++++--
 crates/chorus-services/src/lib.rs              |   1 +
 crates/chorus-services/src/recommend.rs        |  41 +++-
 crates/chorus-services/src/suggestions.rs      | 288 +++++++++++++++++++++++++
 crates/chorus-services/src/whole.rs            |  20 +-
 crates/chorus-store/migrations/0001_schema.sql |  19 ++
 crates/chorus-store/src/lib.rs                 |   2 +
 crates/chorus-store/src/suggestion.rs          | 161 ++++++++++++++
 9 files changed, 671 insertions(+), 29 deletions(-)

### 3ae6ccdc — feat(domain): one list from what several sources propose, by rank

- Author: alneb
- Date: 2026-12-13

 crates/chorus-domain/src/recommend.rs | 113 +++++++++++++++++++++++++++++-----
 1 file changed, 98 insertions(+), 15 deletions(-)

### 7ddae70d — fix: a downloaded file is read by its contents, not its unfinished name

- Author: alneb
- Date: 2026-12-13

 crates/chorus-metadata-sources/tests/it/pictures.rs |  2 +-
 crates/chorus-services/src/downloads.rs             | 21 ++++++++++++++-------
 docs/design/CAPABILITIES.md                         |  2 +-
 3 files changed, 16 insertions(+), 9 deletions(-)

### 9dc8b3b0 — chore: generated files

- Author: alneb
- Date: 2026-12-13

 ...aa4ebd75d12f740f1d9023bc31b1a0d53a94f13e17.json |   26 -
 ...772c38ed70d7460364aab6295a53b1e23fcc3345a4.json |   12 +
 ...58474322feb75b658465b6b8b33e706ba8ec54569c.json |   62 ++
 ...86a05a78516d8a9e78d0805ce5158ab6f1acebcdeb.json |   38 +
 ...7f07863ce48223ec4daf1f538df86614162a520402.json |   12 +
 ...7be01cb7a2ba15eb5d3644fd76abddae267d4d561d.json |   26 +
 ...df4eae1c7d48e7947edc6fb1ec09b4c37b18dc6cc2.json |   28 +
 ...5342700293caaf1e913f7678fc9f63fa72dadff4ec.json |   52 +
 ...0fb0a66922bab32f8106cb2f447585eb211072a1d5.json |   12 +
 ...9fd011c651f11776e80b5a14a48ccac8be73f276c7.json |   38 +
 ...b1664bd75100cf18ea478c46468d14563bffbe45c6.json |   26 +
 ...2ec9f17abf054c060c898a909b0ca0e18fcf65fbfe.json |   26 +
 ...cc1f9ffc18e66918dfdd45c1936b6b0630ad1aed7e.json |   26 +
 ...d32d52220f79162e267d9deae7d3af1e4cc8c846ca.json |   21 +
 ...decbf7b120ee3d21aa5550cfcb7c9dd9821bc7a59e.json |   12 +
 ...7f6c6400164f400a8e1d978dbce2bc3b5a950e4d2d.json |   21 +
 ...8601e4d040a0ea1d9d22d1fff23be993ac7a3e3e4.json} |    4 +-
 ...a8f810d1aa778399246b8eac1205f8eed6f9120dcf.json |   38 +
 ...6e8014cc36c180624174853d7355d8956a1e5eda17.json |   26 +
 ...c325016f5409ab1fdc8447ba7094ad7f4c093455da.json |   12 +
 ...628eb3d2cb17f4e7e55c2220e8a6ddc99aefbdfd09.json |   12 +
 ...59b59ff8b4eb06b77bea413de5139b280347b38472.json |   26 +
 ...de2a07002d080c51067ba50c0d7a529731eea1029f.json |   12 +
 ...169a356b705c4140a2fa1b6c562e1794255780c9c4.json |   12 +
 ...893e8043a47c0305d0663800407367a996c7f0a2dd.json |   12 +
 ...1f919e28b042c036a35bb6e84544cd6fdb924267b.json} |    4 +-
 docs/api/openapi.json                              | 1034 +++++++++++---------
 web/src/lib/api/schema.ts                          |  685 +++++++------
 28 files changed, 1479 insertions(+), 836 deletions(-)

### aa40ec91 — fix(tui): the switches read the settings

- Author: alneb
- Date: 2026-12-13

 crates/chorus-tui/src/ui/views.rs | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)

### 81694a03 — feat: ListenBrainz's weekly playlists, and a love that downloads, both per person [G-180 part, G-168]

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/settings.rs                 |   4 +
 crates/chorus-api/tests/it/settings.rs            |   2 +-
 crates/chorus-client-core/src/account_settings.rs |   6 +-
 crates/chorus-client-core/tests/it/explore.rs     |   3 +-
 crates/chorus-domain/src/settings.rs              |   9 ++
 crates/chorus-providers/src/listenbrainz.rs       |  56 ++++++++++++
 crates/chorus-server/src/lib.rs                   |   1 +
 crates/chorus-server/src/main.rs                  |   2 +
 crates/chorus-server/src/weeklies.rs              | 100 ++++++++++++++++++++++
 crates/chorus-services/src/playlist_files/made.rs |  75 ++++++++++++++++
 crates/chorus-services/src/playlist_files/mod.rs  |   1 +
 crates/chorus-services/src/scrobble/likes.rs      |   3 +
 crates/chorus-store/migrations/0001_schema.sql    |   4 +
 crates/chorus-store/src/download.rs               |  21 ++++-
 crates/chorus-store/src/playlist.rs               |  23 ++++-
 crates/chorus-store/src/settings.rs               |  14 ++-
 crates/chorus-tui/src/app.rs                      |  42 +++++++--
 crates/chorus-tui/src/app/settings.rs             |  24 ++++--
 crates/chorus-tui/src/services.rs                 |   6 +-
 crates/chorus-tui/src/ui/views.rs                 |   6 +-
 crates/chorus-wire/src/settings.rs                |  10 +++
 docs/GAPS.md                                      |  10 +--
 docs/api/openapi.json                             |  20 +++++
 docs/design/CAPABILITIES.md                       |   2 +-
 docs/design/DISCOVERY.md                          |  14 ++-
 docs/design/SETTINGS.md                           |   1 +
 web/src/lib/api/schema.ts                         |   6 ++
 web/src/lib/quality.ts                            |   8 ++
 web/src/lib/ui/settings/Listening.svelte          |   5 +-
 29 files changed, 437 insertions(+), 41 deletions(-)

### 0c3fcda4 — fix(web): the quality menu opens at its button

- Author: alneb
- Date: 2026-12-13

 web/src/lib/ui/settings/Devices.svelte | 2 ++
 1 file changed, 2 insertions(+)

### 9a35f34a — feat(web): a device's own sound quality [G-205]

- Author: alneb
- Date: 2026-12-13

 docs/GAPS.md                             |  8 ++++----
 web/src/lib/ui/settings/Devices.svelte   | 16 ++++++++++++++++
 web/src/lib/ui/settings/Listening.svelte |  6 +-----
 3 files changed, 21 insertions(+), 9 deletions(-)

### 00e76a98 — feat: streamed songs are kept on the server, and can be owned as files [G-167, G-168 part, G-175 part]

- Author: alneb
- Date: 2026-12-13

 Cargo.lock                                         |   1 +
 Cargo.toml                                         |   1 +
 crates/chorus-api/src/discover.rs                  |   1 -
 crates/chorus-api/src/downloads.rs                 |  89 ++++++
 crates/chorus-api/src/lib.rs                       |   3 +
 crates/chorus-api/src/settings.rs                  |   2 +
 crates/chorus-api/tests/it/discover.rs             |  12 +-
 crates/chorus-api/tests/it/settings.rs             |   1 +
 crates/chorus-client-core/src/api.rs               |  18 ++
 crates/chorus-client-core/src/journal.rs           |   1 +
 crates/chorus-client-core/tests/it/layers.rs       |   3 +
 crates/chorus-client-core/tests/it/parity.rs       |   1 +
 crates/chorus-domain/src/identity.rs               |   2 +
 crates/chorus-domain/src/settings.rs               |  19 +-
 crates/chorus-metadata/src/rules/mod.rs            |   1 +
 crates/chorus-providers/Cargo.toml                 |   2 +-
 crates/chorus-server/src/admin_cmd.rs              |   2 +-
 crates/chorus-server/src/discover.rs               |  75 ++++-
 crates/chorus-server/src/main.rs                   |   1 +
 crates/chorus-services/Cargo.toml                  |   1 +
 crates/chorus-services/src/discover/mod.rs         |  67 +++-
 .../chorus-services/src/discover/stream_cache.rs   | 314 ++++++++++++++++++
 crates/chorus-services/src/disk_cache.rs           |  25 +-
 crates/chorus-services/src/downloads.rs            | 355 +++++++++++++++++++++
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/library.rs              |   2 +
 crates/chorus-services/src/model.rs                |   2 +
 crates/chorus-services/src/playback.rs             |  16 +-
 crates/chorus-services/src/transcode.rs            |  40 ++-
 crates/chorus-store/migrations/0001_schema.sql     |  19 ++
 crates/chorus-store/src/download.rs                | 220 +++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/merge.rs                   |   1 +
 crates/chorus-store/src/remote.rs                  |  18 ++
 crates/chorus-tui/src/action.rs                    |   4 +
 crates/chorus-tui/src/app.rs                       |  12 +
 crates/chorus-tui/src/services.rs                  |  20 +-
 crates/chorus-wire/src/downloads.rs                |  57 ++++
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/settings.rs                 |   6 +
 docs/GAPS.md                                       |  12 +-
 docs/api/openapi.json                              | 304 +++++++++++++++++-
 docs/design/CAPABILITIES.md                        |   1 +
 docs/design/CLIENT-CORE.md                         |   3 +
 docs/design/DISCOVERY.md                           |  70 ++--
 docs/design/SETTINGS.md                            |   4 +
 docs/design/TUI.md                                 |   2 +
 web/src/lib/api/schema.ts                          | 185 ++++++++++-
 web/src/lib/downloads.ts                           |  18 ++
 web/src/lib/tidy.ts                                |   1 +
 web/src/lib/ui/actions.ts                          |   3 +
 web/src/lib/ui/server/Options.svelte               |   6 +-
 web/src/lib/ui/tidy/Downloads.svelte               |  37 +++
 web/src/pages/Tidy.svelte                          |   2 +
 54 files changed, 1983 insertions(+), 83 deletions(-)

### 73554059 — fix: an artist nobody lists yet shows a provider's page of them; clippy; the saved filter in the story test

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/tests/it/whole.rs                | 40 ++++++++++++++++++++--
 crates/chorus-metadata-sources/src/listenbrainz.rs |  4 +--
 crates/chorus-providers/src/stream/canned.rs       | 38 +++++++++++++-------
 .../chorus-services/src/metadata/pictures_tests.rs | 10 +++---
 crates/chorus-services/src/recommend.rs            |  4 +--
 crates/chorus-services/src/whole.rs                | 23 +++++++++++++
 crates/chorus-tui/tests/render.rs                  |  4 +--
 7 files changed, 98 insertions(+), 25 deletions(-)

### 2f6331f8 — feat: browse by year and by composer [G-120, G-119]

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/composers.rs             |  49 ++++++
 crates/chorus-api/src/genres.rs                |  18 +--
 crates/chorus-api/src/lib.rs                   |   4 +
 crates/chorus-api/src/library.rs               |  27 +++-
 crates/chorus-api/tests/it/connect.rs          |   1 +
 crates/chorus-api/tests/it/library.rs          |   1 +
 crates/chorus-client-core/src/genres.rs        |  37 ++++-
 crates/chorus-client-core/tests/it/layers.rs   |   3 +
 crates/chorus-client-core/tests/it/parity.rs   |   3 +
 crates/chorus-perf/src/main.rs                 |   1 +
 crates/chorus-perf/src/synth.rs                |   1 +
 crates/chorus-services/src/library.rs          |   8 +-
 crates/chorus-services/src/model.rs            |   4 +-
 crates/chorus-services/src/scanner.rs          |   4 +
 crates/chorus-services/src/search.rs           |   1 +
 crates/chorus-store/migrations/0001_schema.sql |   7 +
 crates/chorus-store/src/album_order.rs         |  66 ++++++++
 crates/chorus-store/src/browse.rs              |   1 +
 crates/chorus-store/src/catalog.rs             |   2 +-
 crates/chorus-store/src/composer.rs            | 124 +++++++++++++++
 crates/chorus-store/src/genre.rs               |  15 +-
 crates/chorus-store/src/lib.rs                 |   5 +-
 crates/chorus-store/src/library.rs             |   4 +
 crates/chorus-store/src/remote.rs              |   1 +
 crates/chorus-store/src/scan.rs                |   1 +
 crates/chorus-subsonic/src/lib.rs              |  12 +-
 crates/chorus-subsonic/tests/it/http.rs        |   2 +
 crates/chorus-tui/src/action.rs                |   4 +
 crates/chorus-tui/src/app.rs                   |  13 +-
 crates/chorus-tui/src/event.rs                 |   8 +-
 crates/chorus-tui/src/genres.rs                | 109 +++++++++----
 crates/chorus-tui/src/services.rs              |  25 ++-
 crates/chorus-tui/src/ui/genres.rs             |  34 ++--
 crates/chorus-tui/tests/render/genres.rs       |  15 +-
 crates/chorus-wire/src/genres.rs               |  23 ++-
 docs/GAPS.md                                   |  10 +-
 docs/api/openapi.json                          | 208 +++++++++++++++++++++++++
 docs/design/CAPABILITIES.md                    |   2 +
 docs/design/CLIENT-CORE.md                     |   3 +
 docs/design/TUI.md                             |   4 +-
 web/src/Shell.svelte                           |   4 +-
 web/src/lib/api/schema.ts                      | 145 +++++++++++++++++
 web/src/lib/data.ts                            |   2 +
 web/src/lib/router.svelte.ts                   |   6 +-
 web/src/lib/ui/LibraryHead.svelte              |  11 +-
 web/src/lib/ui/SideBar.svelte                  |   3 +-
 web/src/lib/ui/Years.svelte                    |  58 +++++++
 web/src/lib/ui/icons.ts                        |   1 +
 web/src/pages/Genre.svelte                     |  33 ++--
 web/src/pages/Genres.svelte                    |  27 ++--
 web/src/pages/Grid.svelte                      |  15 +-
 51 files changed, 1039 insertions(+), 126 deletions(-)

### 23782ee5 — fix: a saved album keeps its cover and its order; search keeps its words in the address

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/discover.rs                  | 29 ++---------
 crates/chorus-api/src/playlists.rs                 |  4 +-
 crates/chorus-api/src/whole.rs                     | 15 +++---
 crates/chorus-api/tests/it/whole.rs                |  2 +-
 crates/chorus-server/src/discover.rs               | 14 ++++--
 crates/chorus-server/src/main.rs                   |  4 +-
 crates/chorus-services/src/discover/cover.rs       | 14 +++++-
 crates/chorus-services/src/discover/hits.rs        | 26 +++++++++-
 crates/chorus-services/src/library.rs              |  6 +--
 crates/chorus-services/src/metadata/matching.rs    | 12 +++++
 .../chorus-services/src/metadata/matching_tests.rs |  1 +
 crates/chorus-services/src/playlist_files/links.rs |  3 +-
 crates/chorus-services/src/whole.rs                | 43 ++++++++++++----
 crates/chorus-services/src/whole/save.rs           | 33 +++++++++---
 crates/chorus-store/src/album_order.rs             |  2 +-
 crates/chorus-store/src/lib.rs                     |  2 +-
 crates/chorus-store/src/remote.rs                  | 58 ++++++++++++++++++++--
 web/src/Shell.svelte                               |  2 +-
 web/src/lib/ui/Streams.svelte                      |  4 +-
 web/src/lib/ui/words.svelte.ts                     | 12 +++--
 20 files changed, 211 insertions(+), 75 deletions(-)

### 13adbd6a — feat(web): whole albums and artists, saving, a Saved filter, Discover's suggestions [G-366, G-187, G-314]

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/library.rs         |  14 +-
 crates/chorus-api/tests/it/whole.rs      |   6 +
 crates/chorus-client-core/src/arrange.rs |  18 +-
 crates/chorus-client-core/src/library.rs |  14 +-
 crates/chorus-services/src/library.rs    |   1 +
 crates/chorus-store/src/album_order.rs   |  22 ++
 crates/chorus-wire/src/discover.rs       |   4 +-
 docs/GAPS.md                             |  14 +-
 docs/api/openapi.json                    |  11 +
 docs/design/CAPABILITIES.md              |   4 +-
 web/src/Shell.svelte                     |   3 +
 web/src/lib/api/schema.ts                | 413 ++++++++++++++++++++++++++++++-
 web/src/lib/data.ts                      |   4 +
 web/src/lib/format.ts                    |   9 +
 web/src/lib/found.ts                     |  54 ++++
 web/src/lib/router.svelte.ts             |  13 +
 web/src/lib/ui/FoundCards.svelte         |  82 ++++++
 web/src/lib/ui/ListedSongs.svelte        |  67 +++++
 web/src/lib/ui/StreamRow.svelte          | 123 +++++++++
 web/src/lib/ui/Streams.svelte            | 128 ++--------
 web/src/lib/ui/WholeArtist.svelte        |  21 ++
 web/src/pages/Album.svelte               |  25 +-
 web/src/pages/Artist.svelte              |   6 +-
 web/src/pages/Discover.svelte            |  79 +++++-
 web/src/pages/Found.svelte               |  47 ++++
 web/src/pages/FoundArtist.svelte         |  23 ++
 web/src/pages/Grid.svelte                |  19 +-
 27 files changed, 1071 insertions(+), 153 deletions(-)

### 84aead19 — fix: clippy, tests for owned, and songs nothing plays stay out of the queue

- Author: alneb
- Date: 2026-12-13

 ...f3b621f00f5af8cc616753b732684859c1bafac257.json |  26 -
 ...8134773eded01dbbad1fedb6d13501625e2b6e35ec.json |  26 -
 ...bc80ed0ab2fedd88293718ebd7400aa771e9d6a76f.json |  12 +
 ...a86bea3dc02b209d31e1774b0e2b1826fd320a9410.json |  21 -
 ...6a4cd205ed9a5866fd5bb76c3ea53d9dee2ebebb9a.json |  26 +
 ...12a85f563a4c9e36b96d3e5df965ce66581dc5426f.json |  38 ++
 ...bd295ba503b0f71825e02b1e67294c661ad1ab2af9.json |  38 ++
 ...a1281906941d9994d9dfd95fb1caa5bb4d9a7613a4.json |  12 +
 ...874ec773eda802bc571c86963b050288007e04f1e1.json |  26 -
 ...0f95c7317b277654f66877e4b17ec8641d16760207.json |  38 ++
 ...69870f3f0434dd651343c247e79de3d41f0543df53.json |  38 ++
 ...218bffa48e1e155d700a8010719af0c0be0505a95.json} |   4 +-
 ...ea347d086657741a9611103fd73abb6a0ce9a89d2.json} |   4 +-
 ...9af25bb227fd910f9d3db51c20340d59a3e24738b.json} |   4 +-
 ...9fde4213e2d1fd7ccf9a4c9ecc917d28ee166ec2d1.json |  50 ++
 ...70090d1523fcb6436b6e5dade4a11c5b2753b6a03.json} |   4 +-
 ...3fef41aeba36e5c73243045b2c04a3acc606ebdfd.json} |   4 +-
 ...dd53e324721f415b8e1b91c9d9625fa7fa9e6479b8.json |  26 -
 ...5d9c89ec0d661f50d6004829057fdf2f736dea812a.json |  21 -
 ...f430736a15b52fc1c6890ac2f298bb11fb9d65e02.json} |  16 +-
 ...7837b2df87de6b6c3f3628cce0b013ec2062167683.json |  35 ++
 ...78d58a059db650d834c2e25eb59a641fb766f226fb.json |  26 +
 ...ccbf2aafdc55a6a066c0e85d90778166b3e146e519.json |  26 -
 ...92f7ae8f7af0133eeea8ca132e2a7b418f7caf3bc8.json |  26 -
 ...08e2fd319a7414f7bc04c85f8b3092fd4eece149e.json} |   4 +-
 ...6b49c713bbe00c94c5790808402a7b29a3fbf6f24.json} |   8 +-
 ...4af1dba22ed8e058f839c20f2ee4e68ee85eedade.json} |  16 +-
 ...050be5fb80dab00ae4516a8ccb9456f102bdbe277.json} |   4 +-
 ...356ebc06008edea248b50326a97e255ba4bb4481ee.json |  12 -
 ...c9f1ba6fc6b7adc6e4ffaba0af17dec1b4c749fce7.json |  35 --
 ...eb0104500f242fc4ca4313b73571ccdce6677de8f.json} |   4 +-
 ...7a90dbfa58d5edf964ddafc465d7d321eaf479063.json} |   4 +-
 ...463eccc6f33b742f51252d08c4a0ddade0194c473c.json |  12 +
 ...7a33c0408676e17a43ef373593a24b21e934f3cfb.json} |   4 +-
 ...ecd06e0ddfc498e31d5b3c265797d741209f8ecd8.json} |   6 +-
 ...e121e329ac73d089e503062617381b016287987901.json |  50 ++
 ...167cdcbe26b5c2674c8818588fd75fbcb04cb8e99f.json |  26 -
 ...26c43a7335d7e724c7b873580e7b08f9e5575ea910.json |  26 +
 ...a35b03645bd9071c9540817603b378911bfc4debb.json} |   4 +-
 ...1a7e55e2902c5455d64bc7014d213f97e5b4681518.json |  38 ++
 ...29f41c17028d4110e775a86441e2d2aaf8e61ce18.json} |   4 +-
 ...b5f478bed216829bfe5bbfbe69eadd75a0dc0d3ec.json} |   4 +-
 ...e7388d12f38b7b884ffe7bef2c90364f93c92d361.json} |   4 +-
 ...55e8162c33a695133ecc12d9cfc13c5af51304a79.json} |   4 +-
 ...2f296396ec4c33150e1a9fc8b859e57d153cc936c.json} |   4 +-
 ...3e6862c3bdbbdceeacc6ee47b2361500af76405f6.json} |   4 +-
 ...db7cb81ee678c334a5d04c43a43b9aa4b599f5c20a.json |  38 ++
 ...6b8385285db362920c7f1cb05002de7a4a5fbee07a.json |  50 ++
 ...6cc7c5608b7438bd361a02a2ed283f5d68b6d91677.json |  21 +
 ...3d6de790a3b1e25ba83aef279f0e0981ac32a5e07.json} |  11 +-
 ...648158bd9f8e77b92a664947c141350dee9ebc9c70.json |  26 +
 ...dcfd5e588f45b8dfce15fbb68462204efe76716ca.json} |   4 +-
 ...92a4bf02263f021f22a416738e5e45bd2d2b26bc1.json} |   4 +-
 ...86c0043757348e036a4dbcb9e98c878e4e6f3cffb.json} |   4 +-
 ...e5f0a467ebada54ceeb8524dfb85e583bc102565c.json} |   4 +-
 ...33e30a8dc9af6fffbe1371a143f754b44b905982b.json} |   4 +-
 ...bbc20ab86c7fbd998800839acb80736e68151b0bda.json |  12 +
 ...d0ec6c2bbf179110c910022b65c5e6c2a1d23b117.json} |   4 +-
 ...9615bea07f5d9c96e8031fcc5c3a2ac3b6b1c8ee7.json} |   4 +-
 ...8d9461495227ec82be3ca828f648810883208f0ec.json} |   4 +-
 ...44b48a8e42ac18de9cfb85b712ac6d5e6d955453e.json} |   4 +-
 ...8ea7f442696ba337546bde68183475d3e72f474ed8.json |  26 +
 ...802a0578c287bcfc00156e81d41ba4af6212ebb361.json |  21 -
 ...f6e66266f2aba247befa94c99d2491041c9e3216e2.json |  12 +
 ...f958cedb8e9056e9be73728ad12cef61432ecc5ff.json} |  22 +-
 ...68a2232eaf708055f9b40ca664e51c3c82759eabdb.json |  12 +
 ...abed40217d1ba7037a929ded3f92587f0b8359b90.json} |   4 +-
 ...402fb986c92429fdeebe036a6a92cbe2cb3067be4.json} |   4 +-
 ...ad71df790226e20447e71acfaec7416369d5a372f3.json |  26 -
 ...b20b9b3816804027fd0d9d572cc70351e2d6522bf7.json |  12 +
 ...f5a36793a48806fd0f4e1a309e6727c779eb35390.json} |   4 +-
 ...2dc48470ee23a0e1c63014a271699fdc15da3e54eb.json |  26 -
 ...e460f50b6c0b5120c9cc25a3c67c4249a748ce920f.json |  26 +
 ...e239a143d7aa1071426c5fc5dbea5c66089b256c51.json |  33 +
 crates/chorus-api/src/catalog.rs                   |   1 +
 crates/chorus-api/tests/it/discover.rs             |   4 +-
 crates/chorus-api/tests/it/whole.rs                |   4 +-
 crates/chorus-client-core/src/explore.rs           |   3 +-
 crates/chorus-client-core/src/library.rs           |   2 +-
 crates/chorus-client-core/tests/it/sync.rs         |  17 +-
 crates/chorus-providers/src/stream/cover.rs        |   6 +-
 crates/chorus-services/src/discover/search.rs      |   4 +-
 crates/chorus-store/src/library.rs                 |  14 +-
 crates/chorus-tui/src/app.rs                       |  16 +-
 crates/chorus-tui/src/app/home.rs                  |   9 +-
 crates/chorus-wire/src/catalog.rs                  |   3 +
 docs/DEBT.md                                       |  14 +-
 docs/api/openapi.json                              | 699 ++++++++++++++++++++-
 88 files changed, 1576 insertions(+), 466 deletions(-)

### a302ed1a — feat: a saved album's songs are looked for in the background; hidden songs stay off album pages [G-366]

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/whole.rs                    |  36 ++-
 crates/chorus-api/tests/it/whole.rs               |  65 ++++-
 crates/chorus-client-core/src/whole.rs            |  12 +-
 crates/chorus-client-core/tests/it/layers.rs      |   4 +-
 crates/chorus-client-core/tests/it/support/mod.rs |   2 +-
 crates/chorus-server/src/discover.rs              |  26 ++
 crates/chorus-server/src/main.rs                  |   5 +-
 crates/chorus-services/src/discover/mod.rs        |   8 +
 crates/chorus-services/src/whole.rs               | 290 ++++++++++++----------
 crates/chorus-services/src/whole/save.rs          |  64 ++---
 crates/chorus-store/migrations/0001_schema.sql    |  14 ++
 crates/chorus-store/src/lib.rs                    |   4 +-
 crates/chorus-store/src/merge.rs                  |  10 +-
 crates/chorus-store/src/release_facts.rs          |  47 +++-
 crates/chorus-wire/src/whole.rs                   |  21 +-
 docs/DEBT.md                                      |  25 +-
 docs/REFACTOR-discovery-unified.md                |  17 +-
 docs/design/DISCOVERY.md                          |   6 +
 18 files changed, 446 insertions(+), 210 deletions(-)

### f50a61b2 — fix(services): an artist's full page lists one edition per album; sqlx-prepare reports every crate's errors

- Author: alneb
- Date: 2026-12-13

 crates/chorus-services/src/whole.rs | 4 ++--
 docs/scripts/sqlx-prepare.sh        | 2 +-
 2 files changed, 3 insertions(+), 3 deletions(-)

### 1cbfe408 — wip save

- Author: alneb
- Date: 2026-12-13

 crates/chorus-services/src/whole/save.rs | 168 +++++++++++++++++++++++++++++++
 crates/chorus-store/src/album_save.rs    | 147 +++++++++++++++++++++++++++
 2 files changed, 315 insertions(+)

### 33cad97f — refactor(store): releases settle in their own step

- Author: alneb
- Date: 2026-12-13

 crates/chorus-store/src/library.rs | 28 +++++++++-------
 docs/DEBT.md                       | 68 ++++++++++++++++++--------------------
 docs/debt-baseline.json            |  4 +--
 3 files changed, 50 insertions(+), 50 deletions(-)

### 245664f7 — feat!: hidden is only what a person hid; owned says a file is here [G-363, G-310]

- Author: alneb
- Date: 2026-12-13

 crates/chorus-api/src/catalog.rs               |  26 ++--
 crates/chorus-api/src/lyrics.rs                |   5 +-
 crates/chorus-api/tests/it/library_model.rs    |  15 +-
 crates/chorus-client-core/src/arrange.rs       |   1 +
 crates/chorus-client-core/src/details.rs       |   6 +-
 crates/chorus-client-core/src/explore.rs       |   1 +
 crates/chorus-client-core/src/library.rs       |  14 +-
 crates/chorus-client-core/src/mirror.rs        |  19 ++-
 crates/chorus-client-core/src/search.rs        |   1 +
 crates/chorus-domain/src/catalog.rs            |  30 +++-
 crates/chorus-services/src/catalog.rs          |   6 +-
 crates/chorus-services/src/model.rs            |   2 +-
 crates/chorus-store/migrations/0001_schema.sql |  53 ++-----
 crates/chorus-store/src/album_order.rs         |   8 +-
 crates/chorus-store/src/artist_graph.rs        |   4 +-
 crates/chorus-store/src/browse.rs              |  34 ++---
 crates/chorus-store/src/catalog.rs             |  63 +++++---
 crates/chorus-store/src/edit.rs                |  16 +-
 crates/chorus-store/src/genre.rs               |  10 +-
 crates/chorus-store/src/heard.rs               |   8 +-
 crates/chorus-store/src/lib.rs                 |   2 -
 crates/chorus-store/src/library.rs             | 198 +++++++++++++------------
 crates/chorus-store/src/lyrics.rs              |   4 +-
 crates/chorus-store/src/merge.rs               |  16 ++
 crates/chorus-store/src/picture.rs             |   4 +-
 crates/chorus-store/src/queue.rs               |   4 +-
 crates/chorus-store/src/release_facts.rs       |   8 +-
 crates/chorus-store/src/remote.rs              |  34 +++--
 crates/chorus-store/src/scan.rs                |   4 +-
 crates/chorus-store/src/search.rs              |   3 +-
 crates/chorus-store/src/track_order.rs         |   6 +-
 crates/chorus-store/src/visiting.rs            |  41 -----
 crates/chorus-store/src/write.rs               |   4 -
 crates/chorus-tui/src/ui/views.rs              |   2 +-
 crates/chorus-wire/src/catalog.rs              |  25 +++-
 crates/chorus-wire/src/edits.rs                |   3 +-
 crates/chorus-wire/src/settings.rs             |   2 +-
 docs/GAPS.md                                   |  12 +-
 docs/REFACTOR-discovery-unified.md             |   2 +-
 docs/design/API-LIBRARY-MODEL.md               |   2 +-
 docs/design/DISCOVERY.md                       |  29 ++--
 docs/design/MANUAL-EDITS.md                    |   3 +-
 42 files changed, 387 insertions(+), 343 deletions(-)

### 170f263e — fix(tests): a bare payload is put as one; format

- Author: alneb
- Date: 2026-12-13

 crates/chorus-metadata-sources/tests/it/pictures.rs | 3 ++-
 crates/chorus-store/src/source_link.rs              | 2 +-
 2 files changed, 3 insertions(+), 2 deletions(-)

### 103b9186 — fix(providers): Bandcamp pictures by the art's number, at the size wanted

- Author: alneb
- Date: 2026-12-13

 crates/chorus-providers/src/stream/bandcamp.rs | 12 ++++++++++--
 crates/chorus-providers/src/stream/cover.rs    | 19 ++++++++++++++++++-
 2 files changed, 28 insertions(+), 3 deletions(-)

### 24615a47 — fix: a query says whether it is partial

- Author: alneb
- Date: 2026-12-13

 crates/chorus-metadata-sources/tests/it/pictures.rs | 2 +-
 crates/chorus-services/src/metadata/albums.rs       | 2 +-
 crates/chorus-services/src/metadata/pictures.rs     | 1 +
 3 files changed, 3 insertions(+), 2 deletions(-)

### 1d0b6435 — feat: Discover from every service, whole albums and artists, saving [G-366, G-181, G-183, G-314 part]

- Author: alneb
- Date: 2026-12-13

 ...a109761b6e2a1bad0b54155dc654a61243bc1e587a.json |  35 ++
 ...52931df0a8d65f9938117a5c49ad5f56dbd3139614.json |  12 +
 ...22ef534396789adcc6cfe981be71d3ecd3b467d8c9.json |  12 +
 ...e0f662616b1da17d324b1d804d5b1bb67bbbd4d5b5.json |  59 ++
 ...b09055450cd051b1ea078c1a49230473865911c4aa.json |  50 ++
 ...48e61d57a2441191270a7d3ee01bccdb11f0b753c1.json |  52 ++
 ...00d83527717784d855ffaec87e049d115a44648000.json |  86 +++
 ...5d7643f1374bc58d61d69a32fc8015806e9732d9a7.json |  12 +
 ...ec89ac7b8aea8e63bd49e98962b215b19821c0065b.json |  26 +
 ...802a0578c287bcfc00156e81d41ba4af6212ebb361.json |  21 +
 ...e63b7b4080d63c6b2652047812c970d7511b995069.json |  12 +
 Cargo.lock                                         |   1 +
 crates/chorus-api/Cargo.toml                       |   1 +
 crates/chorus-api/src/lib.rs                       |   9 +
 crates/chorus-api/src/recommend.rs                 | 118 ++++
 crates/chorus-api/src/whole.rs                     | 202 ++++++
 crates/chorus-api/tests/it/main.rs                 |   2 +
 crates/chorus-api/tests/it/ownership.rs            |   1 +
 crates/chorus-api/tests/it/recommend.rs            | 108 ++++
 crates/chorus-api/tests/it/whole.rs                | 150 +++++
 crates/chorus-client-core/src/api.rs               |  46 ++
 crates/chorus-client-core/src/discover.rs          |  96 ++-
 crates/chorus-client-core/src/lib.rs               |   1 +
 crates/chorus-client-core/src/whole.rs             | 220 +++++++
 crates/chorus-client-core/tests/it/layers.rs       |  11 +
 crates/chorus-client-core/tests/it/parity.rs       |   4 +
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/recommend.rs              | 250 ++++++++
 crates/chorus-domain/src/stream_match/mod.rs       |  42 +-
 crates/chorus-domain/src/stream_match/tests.rs     |  30 +
 crates/chorus-metadata-sources/Cargo.toml          |   4 +-
 crates/chorus-metadata-sources/src/catalogue.rs    | 270 ++------
 .../src/catalogue/document.rs                      | 252 ++++++++
 crates/chorus-metadata-sources/src/lib.rs          |   2 +
 crates/chorus-metadata-sources/src/listenbrainz.rs |  94 +++
 .../chorus-metadata-sources/src/musicbrainz/mod.rs |  25 +-
 .../src/musicbrainz/records.rs                     |  50 +-
 crates/chorus-metadata-sources/src/wikidata.rs     | 197 ++++--
 .../chorus-metadata-sources/tests/it/catalogue.rs  |  29 +-
 .../tests/it/listenbrainz.rs                       |  44 ++
 crates/chorus-metadata-sources/tests/it/main.rs    |   1 +
 .../tests/it/musicbrainz_source.rs                 |  18 +
 .../chorus-metadata-sources/tests/it/pictures.rs   |  66 +-
 crates/chorus-metadata/src/lookup.rs               |  13 +
 crates/chorus-metadata/src/rules/release.rs        |   2 +
 crates/chorus-providers/examples/search_eval.rs    |  49 +-
 crates/chorus-providers/src/http.rs                |  21 +-
 crates/chorus-providers/src/listenbrainz.rs        |   5 +-
 crates/chorus-providers/src/lrclib.rs              |  13 +-
 crates/chorus-providers/src/stream/canned.rs       |  42 +-
 .../chorus-providers/tests/it/listenbrainz_sink.rs |   3 +-
 crates/chorus-providers/tests/it/lrclib_client.rs  |   2 +-
 crates/chorus-server/Cargo.toml                    |   2 +-
 crates/chorus-server/src/main.rs                   |   5 +-
 crates/chorus-server/src/metadata.rs               |  51 +-
 crates/chorus-server/src/musicbrainz.rs            |   6 +-
 crates/chorus-server/tests/it/e2e.rs               |  49 +-
 crates/chorus-services/src/discover/cache.rs       |  31 +-
 crates/chorus-services/src/discover/mod.rs         |  31 +-
 crates/chorus-services/src/lib.rs                  |   2 +
 crates/chorus-services/src/metadata/albums.rs      | 133 ++++
 crates/chorus-services/src/metadata/fixed.rs       |   5 +
 .../chorus-services/src/metadata/matching_tests.rs |   3 +-
 crates/chorus-services/src/metadata/mod.rs         |  18 +-
 crates/chorus-services/src/metadata/neighbours.rs  |  53 ++
 crates/chorus-services/src/metadata/pictures.rs    | 119 +++-
 .../chorus-services/src/metadata/pictures_tests.rs |  67 +-
 crates/chorus-services/src/recommend.rs            | 161 +++++
 crates/chorus-services/src/whole.rs                | 681 +++++++++++++++++++++
 crates/chorus-store/migrations/0001_schema.sql     |  25 +-
 crates/chorus-store/src/artist_find.rs             |  77 +++
 crates/chorus-store/src/artist_graph.rs            | 410 +++++++++++++
 crates/chorus-store/src/genre.rs                   |   2 +-
 crates/chorus-store/src/heard.rs                   |  56 ++
 crates/chorus-store/src/lib.rs                     |  20 +-
 crates/chorus-store/src/picture.rs                 |   4 +-
 crates/chorus-store/src/release_facts.rs           |  19 +-
 crates/chorus-store/src/source_link.rs             |  14 +-
 crates/chorus-tui/src/action.rs                    |   4 +
 crates/chorus-tui/src/app.rs                       | 419 ++-----------
 crates/chorus-tui/src/app/full.rs                  | 107 ++++
 crates/chorus-tui/src/app/home.rs                  | 132 ++++
 crates/chorus-tui/src/app/mouse.rs                 | 104 ++++
 crates/chorus-tui/src/app/search.rs                |  66 ++
 crates/chorus-tui/src/app/selection.rs             |  95 +++
 crates/chorus-tui/src/app/settings.rs              | 100 +++
 crates/chorus-tui/src/app/sort.rs                  |   3 +-
 crates/chorus-tui/src/event.rs                     |   4 +
 crates/chorus-tui/src/services.rs                  |  49 ++
 crates/chorus-tui/src/ui/discover.rs               | 106 ++++
 crates/chorus-tui/src/ui/mod.rs                    |  10 +-
 crates/chorus-tui/src/ui/views.rs                  |  60 +-
 crates/chorus-tui/tests/render.rs                  |  22 +
 crates/chorus-tui/tests/render/full.rs             |  27 +
 crates/chorus-wire/src/discover.rs                 |  86 +++
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/whole.rs                    | 129 ++++
 docs/DEBT.md                                       | 127 ++--
 docs/DEPLOY.md                                     |  25 +-
 docs/GAPS.md                                       |  16 +-
 docs/INDEX.md                                      |   2 +
 docs/REFACTOR-discovery-unified.md                 | 314 ++++++++++
 docs/api/openapi.json                              | 338 ++++++++++
 docs/debt-baseline.json                            |   2 +-
 docs/design/CAPABILITIES.md                        |   5 +-
 docs/design/CLIENT-CORE.md                         |   9 +-
 docs/design/COVER-ART.md                           |  17 +-
 docs/design/DISCOVERY.md                           |   3 +-
 docs/design/SCROBBLES.md                           |   3 +-
 docs/design/TUI.md                                 |   7 +-
 docs/research/20-blending-recommendations.md       |  42 ++
 docs/scripts/catalogue-cover.py                    | 227 +++++++
 docs/scripts/test_catalogue_cover.py               |  78 +++
 web/src/lib/api/schema.ts                          | 214 +++++++
 114 files changed, 6952 insertions(+), 917 deletions(-)

### 09df0aaf — docs: the Last.fm installation key exists

- Author: alneb
- Date: 2026-12-13

 docs/design/SINKS-IMPORTS.md | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)

### abbc9712 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 127 +++++++++++++++++++++++++++++++++++++++-----------------
 1 file changed, 90 insertions(+), 37 deletions(-)

### 41fab3d8 — feat: covers on search rows before they play; an undated album shows its first year

- Author: alneb
- Date: 2026-12-13

 ...850c31af7c0f983b14a6e9ce738041302bc51dbcb.json} | 13 +---
 ...649b05d646543576669938bfd68ccc485b2b7541d.json} | 13 +---
 ...fa4fca31a3a708507bc923e85e662af6ca10daf02.json} | 20 ++---
 crates/chorus-api/src/discover.rs                  | 49 +++++++++---
 crates/chorus-api/src/lib.rs                       |  1 +
 crates/chorus-api/src/playlists.rs                 |  3 +-
 crates/chorus-client-core/src/discover.rs          |  2 +-
 crates/chorus-client-core/tests/it/layers.rs       |  1 +
 crates/chorus-client-core/tests/it/parity.rs       |  1 +
 .../src/musicbrainz/records.rs                     |  3 +
 .../tests/it/musicbrainz_source.rs                 |  3 +-
 crates/chorus-metadata/src/consensus.rs            |  4 +-
 crates/chorus-metadata/src/model.rs                |  2 +
 crates/chorus-providers/src/stream/cover.rs        | 19 +++++
 crates/chorus-services/src/art.rs                  |  6 ++
 crates/chorus-services/src/discover/cover.rs       | 57 +++++++++++++-
 crates/chorus-store/migrations/0001_schema.sql     |  6 +-
 crates/chorus-store/src/browse.rs                  |  4 +-
 crates/chorus-store/src/catalog.rs                 |  2 +-
 crates/chorus-store/src/claim.rs                   | 23 +++---
 crates/chorus-store/src/source_link.rs             | 27 ++++++-
 crates/chorus-wire/src/discover.rs                 |  3 +-
 docs/DEBT.md                                       | 89 +++++++++++-----------
 docs/api/openapi.json                              | 72 +++++++++++++++--
 docs/debt-baseline.json                            |  2 +-
 docs/design/CAPABILITIES.md                        |  2 +-
 docs/design/CLIENT-CORE.md                         |  1 +
 docs/design/COVER-ART.md                           |  4 +
 docs/design/DISCOVERY.md                           |  2 +
 web/src/lib/api/schema.ts                          | 64 +++++++++++++++-
 web/src/lib/ui/Load.svelte                         |  9 ++-
 web/src/lib/ui/Streams.svelte                      |  4 +-
 32 files changed, 396 insertions(+), 115 deletions(-)

### 35d9bb03 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 253 +++++++++++++++++++++++++++++++++++++++++++++++++++++++-
 1 file changed, 249 insertions(+), 4 deletions(-)

### 3fa7ced2 — feat(web): statistics, scrobbling, genres, tidying up, server administration [G-050, G-200, G-204, G-206, G-131, G-086 part, G-203 part, G-205 part, G-305 part, G-092 part]

- Author: alneb
- Date: 2026-12-13

 .github/workflows/ci.yml                           |  30 ++-
 ...aaa14d1f7158ed1da6a4aa3a1505d696c2e87ec18e.json |  12 -
 ...a86bea3dc02b209d31e1774b0e2b1826fd320a9410.json |  21 ++
 ...529756f3b08f7925f19bc1ade85b77f0f88e3a72ae.json |  26 --
 ...d0fd5487aa506e50344e892f833c4d398cf912996.json} |   4 +-
 ...ccbf2aafdc55a6a066c0e85d90778166b3e146e519.json |  26 ++
 ...13a2287741ca33ea85cc363490d38189dea17c1a76.json |  40 ++++
 ...fe4c6bb41023a58cf126b5abb4de8998fee2beea59.json |  28 +++
 ...f0d409f7f708c8b98e82d6edc3372c758be7bd0ea.json} |   4 +-
 ...cd099f9701bab7fae7f1578e5540a3da61bf0d416.json} |   6 +-
 ...c9f1ba6fc6b7adc6e4ffaba0af17dec1b4c749fce7.json |  35 +++
 ...9cd74184b96c54a48d53f4ece732ab50ec2b0ae409.json |  26 ++
 ...37abf7d6a6e685e926eb6f7d49f092b89005d0bdd5.json |  28 +++
 ...bd3408b818a752d183a2771317d9b590635491078.json} |   6 +-
 ...6e9c5f0f69f00bd046aca73c6e32d8663d7591b90.json} |   4 +-
 ...287fa41c9c7d0d83fafe340079385fc52e7eb9941.json} |   4 +-
 ...7562573d4c001f6b55916c4dd29746f0cf38224bf.json} |   6 +-
 ...8ea7f442696ba337546bde68183475d3e72f474ed8.json |  26 --
 ...bb51d7a9be9029a518d966adde999a4e09bce7b9c6.json |  12 +
 ...b739eb8d444d2f3448848ab2c68225dc925c9f738.json} |   6 +-
 ...26b2c6abbf5b4dc051cea02afc6dcbd777e1e2bf1a.json |  35 ---
 ...ad71df790226e20447e71acfaec7416369d5a372f3.json |  26 ++
 ...cc969cc93adfdf8f7f098ff8143d060ff73dd21bcf.json |  49 ++++
 ...dfd6d6f7ddd1b78fcf6c8b882e3b55400c94bdff9.json} |   4 +-
 ...bc089362525688ad93296b804fef31e79a4c00a25.json} |   4 +-
 ...5df944c12701f58f04fdf9b5c9aee1036a36d57efd.json |  26 --
 ...08dc53fd9dcf6b5de8e6ea72934331fcd07d5a97ef.json |  50 ++++
 ...808adb73bfe794a504114aa95520bfeaa0e538d36.json} |   4 +-
 ...ee2bca48b73677a78c97bb0bb2a8725005a4abfb7.json} |  13 +-
 Cargo.toml                                         |  11 +
 crates/chorus-api/src/accounts.rs                  |   2 +
 crates/chorus-api/src/catalog.rs                   |  20 +-
 crates/chorus-api/src/discover.rs                  |  30 ++-
 crates/chorus-api/src/heard.rs                     |  67 +++++-
 crates/chorus-api/src/lib.rs                       |   2 +
 crates/chorus-api/src/library.rs                   |  21 +-
 crates/chorus-api/src/lyrics.rs                    |   5 +-
 crates/chorus-api/src/metadata.rs                  |   2 +-
 crates/chorus-api/src/playlists.rs                 |   3 +
 crates/chorus-api/tests/it/ownership.rs            |   2 +
 crates/chorus-api/tests/it/plays.rs                |  54 ++++-
 crates/chorus-client-core/src/listens.rs           |  15 +-
 crates/chorus-client-core/tests/it/layers.rs       |   2 +
 crates/chorus-client-core/tests/it/parity.rs       |   2 +
 crates/chorus-domain/src/listen.rs                 |  91 +++++++
 crates/chorus-domain/src/time.rs                   |   6 +
 .../chorus-metadata-sources/tests/it/catalogue.rs  |   2 +-
 .../tests/it/musicbrainz_source.rs                 |   1 +
 crates/chorus-metadata/src/lookup.rs               |   2 +
 crates/chorus-metadata/src/rules/release.rs        |  10 +-
 crates/chorus-providers/src/stream/cover.rs        |  72 ++++++
 crates/chorus-providers/src/stream/mod.rs          |   1 +
 crates/chorus-services/src/art/tests.rs            |   6 +-
 crates/chorus-services/src/catalog.rs              |   6 +-
 crates/chorus-services/src/discover/cover.rs       |  44 ++++
 crates/chorus-services/src/discover/hits.rs        |  36 ++-
 crates/chorus-services/src/discover/mod.rs         |   1 +
 crates/chorus-services/src/library.rs              |  14 +-
 crates/chorus-services/src/metadata/catalogue.rs   |   2 +-
 crates/chorus-services/src/metadata/matching.rs    |  30 ++-
 .../chorus-services/src/metadata/matching_tests.rs |  33 +++
 .../chorus-services/src/metadata/pictures_tests.rs |   4 +-
 crates/chorus-services/src/model.rs                |   8 +-
 crates/chorus-services/src/per_user.rs             |   6 +-
 crates/chorus-services/src/rawtags.rs              |   8 +-
 crates/chorus-services/src/scrobble/mod.rs         |  12 +-
 crates/chorus-services/src/search.rs               |   4 +-
 crates/chorus-store/migrations/0001_schema.sql     |  29 ++-
 crates/chorus-store/src/album_order.rs             | 131 ++++++++++
 crates/chorus-store/src/browse.rs                  | 107 +++------
 crates/chorus-store/src/catalog.rs                 |   4 +-
 crates/chorus-store/src/genre.rs                   |   5 +-
 crates/chorus-store/src/heard.rs                   |  63 ++++-
 crates/chorus-store/src/lib.rs                     |  12 +-
 crates/chorus-store/src/like.rs                    |   2 +-
 crates/chorus-store/src/listen_stats.rs            | 127 ++++++++++
 crates/chorus-store/src/lyrics.rs                  |   4 +-
 crates/chorus-store/src/picture.rs                 |   4 +-
 crates/chorus-store/src/playlist.rs                |   5 +-
 crates/chorus-store/src/release_facts.rs           |  42 +++-
 crates/chorus-store/src/remote.rs                  |   8 +
 crates/chorus-store/src/scrobble.rs                |  90 ++++++-
 crates/chorus-store/src/server_settings.rs         |   5 +-
 crates/chorus-store/src/visiting.rs                |  41 ++++
 crates/chorus-subsonic/src/lib.rs                  |   6 +-
 crates/chorus-wire/src/accounts.rs                 |   4 +
 crates/chorus-wire/src/plays.rs                    |  48 +++-
 crates/chorus-wire/src/settings.rs                 |   3 +-
 docs/DEBT.md                                       | 162 ++++++-------
 docs/GAPS.md                                       |  40 ++--
 docs/REFACTOR-build-setup.md                       |   6 +-
 docs/api/openapi.json                              | 265 ++++++++++++++++++++-
 docs/debt-baseline.json                            |   2 +-
 docs/design/API.md                                 |   2 +
 docs/design/CAPABILITIES.md                        |  53 +++--
 docs/design/CLIENT-CORE.md                         |   2 +
 docs/design/COVER-ART.md                           |   7 +
 docs/design/DISCOVERY.md                           |  45 ++++
 docs/design/LISTEN-MERGE.md                        |   2 +-
 docs/design/PERF.md                                |  21 ++
 docs/design/SCROBBLES.md                           |   2 +
 docs/design/WEB.md                                 |  13 +
 docs/scripts/gate.sh                               |  20 +-
 web/src/Shell.svelte                               |  21 +-
 web/src/lib/api/schema.ts                          | 159 ++++++++++++-
 web/src/lib/changes.svelte.ts                      |   8 +
 web/src/lib/copyRules.ts                           |  40 ++++
 web/src/lib/curation.svelte.ts                     |  18 ++
 web/src/lib/data.ts                                |   3 +
 web/src/lib/live.svelte.ts                         |  28 ++-
 web/src/lib/playlists.ts                           |  17 ++
 web/src/lib/router.svelte.ts                       |  18 +-
 web/src/lib/tidy.ts                                |  64 +++++
 web/src/lib/ui/HistoryHead.svelte                  |  46 ++++
 web/src/lib/ui/LibraryHead.svelte                  |   8 +-
 web/src/lib/ui/Load.svelte                         |   6 +-
 web/src/lib/ui/Match.svelte                        |  47 +---
 web/src/lib/ui/SideBar.svelte                      |  70 ++++--
 web/src/lib/ui/SongTable.svelte                    |  15 +-
 web/src/lib/ui/Streams.svelte                      | 161 +++++++++----
 web/src/lib/ui/actions.ts                          |  23 ++
 web/src/lib/ui/icons.ts                            |   4 +
 web/src/lib/ui/server/Folders.svelte               | 106 +++++++++
 web/src/lib/ui/server/Options.svelte               | 108 +++++++++
 web/src/lib/ui/server/Streams.svelte               |  62 +++++
 web/src/lib/ui/server/Users.svelte                 |  92 +++++++
 web/src/lib/ui/server/Work.svelte                  |  51 ++++
 web/src/lib/ui/settings/CopyRules.svelte           |  52 ++++
 web/src/lib/ui/settings/Devices.svelte             |  22 +-
 web/src/lib/ui/settings/Listening.svelte           |   2 +-
 web/src/lib/ui/settings/Scrobbling.svelte          | 178 ++++++++++++++
 web/src/lib/ui/tidy/Changes.svelte                 |  65 +++++
 web/src/lib/ui/tidy/Choose.svelte                  |  63 +++++
 web/src/lib/ui/tidy/Claims.svelte                  |  85 +++++++
 web/src/lib/ui/tidy/Credits.svelte                 |  60 +++++
 web/src/lib/ui/tidy/EditionSongs.svelte            |  68 ++++++
 web/src/lib/ui/tidy/Fields.svelte                  |  47 ++++
 web/src/lib/ui/tidy/Lookup.svelte                  |  67 ++++++
 web/src/lib/ui/tidy/Named.svelte                   |  19 ++
 web/src/lib/ui/tidy/Questions.svelte               |  98 ++++++++
 web/src/lib/ui/tidy/Sources.svelte                 |  19 ++
 web/src/lib/view.test.ts                           |  10 +-
 web/src/lib/view.ts                                |   9 +
 web/src/pages/Edit.svelte                          | 165 +++++++++++++
 web/src/pages/Genre.svelte                         |  63 +++++
 web/src/pages/Genres.svelte                        |  54 +++++
 web/src/pages/History.svelte                       |  98 +++++---
 web/src/pages/Home.svelte                          | 108 ++++-----
 web/src/pages/Links.svelte                         | 137 +++++++++++
 web/src/pages/Marks.svelte                         |   7 +-
 web/src/pages/Playlists.svelte                     | 121 +++++++---
 web/src/pages/Search.svelte                        |   7 +-
 web/src/pages/Server.svelte                        |  19 ++
 web/src/pages/Settings.svelte                      |  37 +--
 web/src/pages/Song.svelte                          |  88 ++++---
 web/src/pages/Stats.svelte                         | 181 ++++++++++++++
 web/src/pages/Tidy.svelte                          |  24 ++
 web/src/styles/base.css                            | 103 ++++++++
 158 files changed, 4957 insertions(+), 874 deletions(-)

### 1ff75b39 — fix(scrobble): a web page with status 200 is not a delivered listen

- Author: alneb
- Date: 2026-12-13

 crates/chorus-providers/src/listenbrainz.rs        | 22 +++++++++++++++++++++-
 .../chorus-providers/tests/it/listenbrainz_sink.rs | 20 ++++++++++++++++++++
 2 files changed, 41 insertions(+), 1 deletion(-)

### aa385629 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 88 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 84 insertions(+), 4 deletions(-)

### f7158d4f — feat(web): marks, song pages, editions, playlist sharing and folders, settings [G-155, G-202, G-200 part, G-203 part, G-205 part]

- Author: alneb
- Date: 2026-12-13

 ...6a5b2223ffe3fae0c1981c9a68eea83d55ad0b896e.json |  12 ++
 Cargo.lock                                         |   1 +
 crates/chorus-api/Cargo.toml                       |   1 +
 crates/chorus-api/src/metadata.rs                  |  20 ++--
 crates/chorus-api/tests/it/openapi.rs              |  35 ++++++
 crates/chorus-client-core/src/sources.rs           |  13 ++-
 crates/chorus-domain/src/matching.rs               |  34 +++---
 crates/chorus-domain/src/openapi.rs                |   2 +-
 crates/chorus-store/src/auth.rs                    |  16 +++
 crates/chorus-wire/src/links.rs                    |   4 +-
 crates/chorus-wire/src/metadata.rs                 |   4 +-
 docs/GAPS.md                                       |  14 +--
 docs/api/openapi.json                              |  60 ++++++++--
 docs/design/CAPABILITIES.md                        |  54 ++++-----
 docs/design/WEB.md                                 |   7 +-
 web/src/Shell.svelte                               |   4 +
 web/src/lib/api/schema.ts                          |  32 +++++-
 web/src/lib/data.ts                                |  27 ++++-
 web/src/lib/live.svelte.ts                         |   4 +-
 web/src/lib/marks.svelte.ts                        | 125 +++++++++++++--------
 web/src/lib/player/browser.svelte.ts               |  26 ++++-
 web/src/lib/player/index.ts                        |   2 +-
 web/src/lib/player/types.ts                        |   8 ++
 web/src/lib/playlists.ts                           |  63 +++++++++++
 web/src/lib/router.svelte.ts                       |   6 +-
 web/src/lib/session.ts                             |   6 +
 web/src/lib/ui/About.svelte                        |  69 ++++++++++++
 web/src/lib/ui/AlbumCard.svelte                    |   2 +-
 web/src/lib/ui/Copies.svelte                       |  94 ++++++++++++++++
 web/src/lib/ui/Credit.svelte                       |  14 +++
 web/src/lib/ui/Editions.svelte                     |  81 +++++++++++++
 web/src/lib/ui/Heart.svelte                        |   9 +-
 web/src/lib/ui/LibraryHead.svelte                  |   8 +-
 web/src/lib/ui/Match.svelte                        | 119 ++++++++++++++++++++
 web/src/lib/ui/NowPanel.svelte                     |  12 +-
 web/src/lib/ui/PageHead.svelte                     |   2 +-
 web/src/lib/ui/PlayerBar.svelte                    |   2 +-
 web/src/lib/ui/Sharing.svelte                      |  81 +++++++++++++
 web/src/lib/ui/Shelf.svelte                        |   2 -
 web/src/lib/ui/SideBar.svelte                      |  46 ++++++--
 web/src/lib/ui/SongTable.svelte                    |   2 +-
 web/src/lib/ui/Stars.svelte                        |   9 +-
 web/src/lib/ui/Streams.svelte                      |  12 +-
 web/src/lib/ui/Transport.svelte                    |   3 +-
 web/src/lib/ui/UpNext.svelte                       |  30 ++++-
 web/src/lib/ui/actions.ts                          |  51 +++++++--
 web/src/lib/ui/settings/Account.svelte             |  57 ++++++++++
 web/src/lib/ui/settings/Devices.svelte             | 114 +++++++++++++++++++
 web/src/lib/ui/settings/Listening.svelte           |  64 +++++++++++
 web/src/lib/ui/settings/Totals.svelte              |  24 ++++
 web/src/pages/Album.svelte                         |  26 ++++-
 web/src/pages/Artist.svelte                        | 113 ++++++++++++++++---
 web/src/pages/History.svelte                       |   4 +-
 web/src/pages/Home.svelte                          |   2 +-
 web/src/pages/Marks.svelte                         | 107 ++++++++++++++++++
 web/src/pages/Now.svelte                           |   2 +-
 web/src/pages/Playlist.svelte                      |  40 +++++--
 web/src/pages/Playlists.svelte                     | 121 ++++++++++++++++++--
 web/src/pages/Search.svelte                        |  12 +-
 web/src/pages/Settings.svelte                      |  27 ++---
 web/src/pages/Song.svelte                          | 113 +++++++++++++++++++
 web/src/pages/Songs.svelte                         |  10 +-
 web/src/styles/base.css                            |  18 +++
 63 files changed, 1829 insertions(+), 253 deletions(-)

### 191b2b27 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 54 ++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 50 insertions(+), 4 deletions(-)

### 4b422dfb — feat: recently and most played albums and songs, shown on the web's Home [G-116 part]

- Author: alneb
- Date: 2026-12-13

 ...26b2c6abbf5b4dc051cea02afc6dcbd777e1e2bf1a.json |  35 ++++
 crates/chorus-api/src/heard.rs                     |  89 +++++++++
 crates/chorus-api/src/lib.rs                       |   3 +
 crates/chorus-api/tests/it/ownership.rs            |  11 +-
 crates/chorus-api/tests/it/plays.rs                |  17 ++
 crates/chorus-client-core/src/listens.rs           |  19 +-
 crates/chorus-client-core/tests/it/layers.rs       |   2 +
 crates/chorus-client-core/tests/it/parity.rs       |   2 +
 crates/chorus-services/src/model.rs                |   3 +-
 crates/chorus-services/src/per_user.rs             |   7 +-
 crates/chorus-store/src/heard.rs                   | 163 +++++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-subsonic/src/lib.rs                  |  42 +++-
 crates/chorus-subsonic/tests/it/http.rs            |   8 +
 crates/chorus-wire/src/plays.rs                    |  21 ++
 docs/GAPS.md                                       |   8 +-
 docs/api/openapi.json                              | 221 +++++++++++++++++++++
 docs/design/API.md                                 |   1 +
 docs/design/CAPABILITIES.md                        |   1 +
 docs/design/CLIENT-CORE.md                         |   2 +
 docs/design/SUBSONIC.md                            |   2 +-
 docs/design/WEB.md                                 |   1 +
 web/src/lib/api/schema.ts                          | 121 +++++++++++
 web/src/lib/data.ts                                |  18 ++
 web/src/lib/format.ts                              |  11 +
 web/src/lib/listening.ts                           |  28 +--
 web/src/lib/ui/AlbumCard.svelte                    |   2 +-
 web/src/lib/ui/Shelf.svelte                        |  24 ++-
 web/src/pages/Home.svelte                          |  35 +++-
 29 files changed, 848 insertions(+), 51 deletions(-)

### 18813de0 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 72 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 68 insertions(+), 4 deletions(-)

### dc3be8ae — test(phone): a Tauri app that plays through the core behind a foreground service [G-341]

- Author: alneb
- Date: 2026-12-13

 apps/phone-test/.gitignore                 |    4 +
 apps/phone-test/Cargo.lock                 | 6688 ++++++++++++++++++++++++++++
 apps/phone-test/Cargo.toml                 |   36 +
 apps/phone-test/android/MainActivity.kt    |   17 +
 apps/phone-test/android/PlaybackService.kt |  101 +
 apps/phone-test/android/manifest.py        |   14 +
 apps/phone-test/build.rs                   |    1 +
 apps/phone-test/build.sh                   |   17 +
 apps/phone-test/capabilities/main.json     |    1 +
 apps/phone-test/icons/icon.png             |  Bin 0 -> 1816 bytes
 apps/phone-test/report.py                  |   33 +
 apps/phone-test/run.sh                     |   28 +
 apps/phone-test/src/lib.rs                 |  204 +
 apps/phone-test/tauri.conf.json            |   13 +
 apps/phone-test/ui/index.html              |   13 +
 apps/phone-test/ui/main.js                 |   21 +
 apps/phone-test/ui/style.css               |    6 +
 17 files changed, 7197 insertions(+)

### 4aafc305 — feat(web): make and change playlists, rate songs

- Author: alneb
- Date: 2026-12-13

 docs/GAPS.md                    |   4 +-
 docs/design/CAPABILITIES.md     |   6 +-
 docs/design/WEB.md              |   6 +-
 web/src/Shell.svelte            |  12 +++-
 web/src/lib/live.svelte.ts      |   2 +-
 web/src/lib/marks.svelte.ts     |  36 +++++++++-
 web/src/lib/notices.svelte.ts   |  25 +++++--
 web/src/lib/playlists.ts        |  81 +++++++++++++++++++++
 web/src/lib/ui/AskHost.svelte   |  76 ++++++++++++++++++++
 web/src/lib/ui/MenuHost.svelte  |   6 +-
 web/src/lib/ui/NowPanel.svelte  |   2 +
 web/src/lib/ui/SideBar.svelte   |  18 ++++-
 web/src/lib/ui/SongTable.svelte |  52 ++++++++++++--
 web/src/lib/ui/SortBy.svelte    |  13 +++-
 web/src/lib/ui/Stars.svelte     |  31 ++++++++
 web/src/lib/ui/actions.ts       |  52 +++++++-------
 web/src/lib/ui/ask.svelte.ts    |  39 ++++++++++
 web/src/lib/ui/icons.ts         |   5 ++
 web/src/lib/ui/menu.svelte.ts   |   8 +--
 web/src/pages/Artist.svelte     |   8 ++-
 web/src/pages/Playlist.svelte   | 155 ++++++++++++++++++++++++++++++----------
 web/src/pages/Playlists.svelte  |   7 +-
 22 files changed, 547 insertions(+), 97 deletions(-)

### 0437ac08 — docs: history

- Author: alneb
- Date: 2026-12-13

 docs/HISTORY.md | 46 +++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 41 insertions(+), 5 deletions(-)

### 71a388b2 — feat(web): the shared rules in TypeScript, sorting on playlists, compressed files

- Author: alneb
- Date: 2026-12-13

 crates/chorus-client-core/src/sorting.rs           |   3 +-
 crates/chorus-client-core/tests/it/main.rs         |   1 +
 .../chorus-client-core/tests/it/view_examples.rs   | 110 +++++++++++++++++
 crates/chorus-client-core/tests/view-examples.json |  69 +++++++++++
 crates/chorus-server/src/web_ui.rs                 |  15 +--
 docs/GAPS.md                                       |   8 +-
 docs/design/WEB.md                                 |  14 ++-
 docs/scripts/gate.sh                               |   2 +
 docs/scripts/tui-demo.sh                           |   6 +-
 web/package.json                                   |   1 +
 web/src/lib/format.ts                              |   9 +-
 web/src/lib/ui/Lyrics.svelte                       |   9 +-
 web/src/lib/ui/MenuHost.svelte                     |   2 +
 web/src/lib/ui/SortBy.svelte                       |  17 +++
 web/src/lib/view.test.ts                           |  47 +++++++
 web/src/lib/view.ts                                | 136 +++++++++++++++++++++
 web/src/pages/Playlist.svelte                      |  13 +-
 web/tsconfig.json                                  |   2 +
 web/vite.config.ts                                 |  26 +++-
 19 files changed, 451 insertions(+), 39 deletions(-)

### 031146af — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 343 +++++++++++++++++++++++++++++++++++++++++++++++++++++++-
 1 file changed, 337 insertions(+), 6 deletions(-)

### c8668fde — feat(web): the web UI: library, player, queue, lyrics, history, command palette

- Author: alneb
- Date: 2026-12-12

 .dockerignore                         |   5 +-
 Dockerfile                            |  10 +
 docs/CREDITS.md                       |   8 +
 docs/design/STYLE.md                  |  54 ++++
 docs/design/WEB.md                    |  15 +-
 docs/design/mockups/src/app.js        |   2 +-
 docs/design/mockups/src/build.py      |   2 +-
 docs/design/mockups/src/room.css      |  24 ++
 docs/design/mockups/src/room.js       |   9 +-
 docs/scripts/gate.sh                  |   2 +
 docs/scripts/tui-demo.sh              |  25 +-
 web/eslint.config.js                  |  18 ++
 web/index.html                        |   3 +-
 web/package-lock.json                 | 206 +++++++++++++--
 web/package.json                      |   6 +-
 web/scripts/check-contrast.mjs        |  48 ++++
 web/src/App.svelte                    |  81 ++++--
 web/src/Shell.svelte                  | 208 +++++++++++++++
 web/src/lib/PasswordLogin.svelte      |  51 ++--
 web/src/lib/changes.svelte.ts         |  16 ++
 web/src/lib/data.ts                   | 148 +++++++++++
 web/src/lib/format.ts                 |  48 ++++
 web/src/lib/listening.ts              |  61 +++++
 web/src/lib/live.svelte.ts            | 148 +++++++++++
 web/src/lib/marks.svelte.ts           |  46 ++++
 web/src/lib/notices.svelte.ts         |  24 ++
 web/src/lib/player/browser.svelte.ts  | 483 ++++++++++++++++++++++++++++++++++
 web/src/lib/player/deck.ts            | 149 +++++++++++
 web/src/lib/player/index.ts           |   6 +
 web/src/lib/player/plays.ts           |  67 +++++
 web/src/lib/player/queue.ts           |  17 ++
 web/src/lib/player/types.ts           |  67 +++++
 web/src/lib/prefs.svelte.ts           |  58 ++++
 web/src/lib/router.svelte.ts          |  89 +++++++
 web/src/lib/ui/AlbumCard.svelte       |  66 +++++
 web/src/lib/ui/CommandPalette.svelte  | 168 ++++++++++++
 web/src/lib/ui/Cover.svelte           |  47 ++++
 web/src/lib/ui/Heart.svelte           |  27 ++
 web/src/lib/ui/Icon.svelte            |  22 ++
 web/src/lib/ui/LibraryHead.svelte     |  58 ++++
 web/src/lib/ui/Load.svelte            |  44 ++++
 web/src/lib/ui/Lyrics.svelte          | 112 ++++++++
 web/src/lib/ui/MenuHost.svelte        |  72 +++++
 web/src/lib/ui/NowPanel.svelte        | 117 ++++++++
 web/src/lib/ui/PageHead.svelte        |  61 +++++
 web/src/lib/ui/PlayerBar.svelte       | 203 ++++++++++++++
 web/src/lib/ui/PlaylistPicture.svelte |  37 +++
 web/src/lib/ui/Position.svelte        | 129 +++++++++
 web/src/lib/ui/Quad.svelte            |  28 ++
 web/src/lib/ui/SearchBox.svelte       |  59 +++++
 web/src/lib/ui/Shelf.svelte           |  54 ++++
 web/src/lib/ui/SideBar.svelte         | 125 +++++++++
 web/src/lib/ui/SongTable.svelte       | 247 +++++++++++++++++
 web/src/lib/ui/Sort.svelte            |  23 ++
 web/src/lib/ui/Streams.svelte         |  94 +++++++
 web/src/lib/ui/Transport.svelte       | 100 +++++++
 web/src/lib/ui/UpNext.svelte          | 106 ++++++++
 web/src/lib/ui/actions.ts             |  54 ++++
 web/src/lib/ui/icons.ts               |  29 ++
 web/src/lib/ui/menu.svelte.ts         |  37 +++
 web/src/lib/ui/palette.svelte.ts      |  70 +++++
 web/src/lib/ui/words.svelte.ts        |  16 ++
 web/src/main.ts                       |   6 +-
 web/src/pages/Album.svelte            |  54 ++++
 web/src/pages/Artist.svelte           |  42 +++
 web/src/pages/Discover.svelte         |  17 ++
 web/src/pages/Grid.svelte             | 105 ++++++++
 web/src/pages/History.svelte          | 104 ++++++++
 web/src/pages/Home.svelte             | 179 +++++++++++++
 web/src/pages/Now.svelte              |  89 +++++++
 web/src/pages/Playlist.svelte         |  63 +++++
 web/src/pages/Playlists.svelte        |  31 +++
 web/src/pages/Search.svelte           |  65 +++++
 web/src/pages/Settings.svelte         | 119 +++++++++
 web/src/pages/Songs.svelte            |  65 +++++
 web/src/styles/base.css               | 207 +++++++++++++++
 web/src/styles/tokens.css             |  79 ++++++
 web/vite.config.ts                    |   2 +-
 78 files changed, 5548 insertions(+), 88 deletions(-)

### d0b6f546 — merge: metadata sources (genres, covers, artist information, fingerprints), and the server's side of the web UI

- Author: alneb
- Date: 2026-12-12

### ce4e425d — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 159 ++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 154 insertions(+), 5 deletions(-)

### b1779dda — docs: one UI for browser, desktop and phone, with the mockups so far [G-337–G-344]

- Author: alneb
- Date: 2026-12-12

 docs/INDEX.md                      |   1 +
 docs/adr/0007-client-core.md       |   2 +-
 docs/design/DESIGN-UI.md           |   3 ++
 docs/design/WEB.md                 |  93 +++++++++++++++++++++++++++++++++
 docs/design/mockups/.gitignore     |   2 +
 docs/design/mockups/src/app.js     | 103 +++++++++++++++++++++++++++++++++++++
 docs/design/mockups/src/base.css   |  40 ++++++++++++++
 docs/design/mockups/src/blend.css  |  35 +++++++++++++
 docs/design/mockups/src/build.py   |  36 +++++++++++++
 docs/design/mockups/src/crate.css  |  34 ++++++++++++
 docs/design/mockups/src/crate.js   |  41 +++++++++++++++
 docs/design/mockups/src/hifi.css   |  15 ++++++
 docs/design/mockups/src/poster.css |  10 ++++
 docs/design/mockups/src/room.css   |  65 +++++++++++++++++++++++
 docs/design/mockups/src/room.js    |  71 +++++++++++++++++++++++++
 docs/design/mockups/src/sleeve.css |   8 +++
 docs/design/mockups/src/term.css   |  15 ++++++
 17 files changed, 573 insertions(+), 1 deletion(-)

### 3dbc0ae1 — feat: offline files, the sound chain, sorting, song details and streams for unmatched playlist songs

- Author: alneb
- Date: 2026-12-12

 ...5b814c2e003372750553e77dea42f5b2463b3a6396.json |  38 ++
 ...cecc8ca2b252bce3068e386cba6cf0227459c8dba.json} |  22 +-
 ...abfbefcaa04970557d61684202969feeaa812db7b9.json |  74 +++
 ...31f34a159c2ad7b619330054c9f05ce47857244aa7.json |  12 +
 ...6f1cc479b22e74fd0508d29f1f783b88830b1f94be.json |  12 -
 ...6693220006a7d5459c9f3a9cf7d255d211cf6a2863.json |  12 +
 ...54cc9d9fcaa971db9e001b3610e15c03aa1a3683a7.json |  50 ++
 Cargo.lock                                         |   1 +
 crates/chorus-api/src/discover.rs                  |   2 +-
 crates/chorus-api/src/imports.rs                   |   1 +
 crates/chorus-api/src/lib.rs                       |  37 +-
 crates/chorus-api/src/library.rs                   |   1 +
 crates/chorus-api/src/playlists.rs                 |  45 +-
 crates/chorus-api/tests/it/ownership.rs            |   1 +
 crates/chorus-client-core/Cargo.toml               |   2 +
 .../chorus-client-core/migrations/0008_offline.sql |  34 ++
 crates/chorus-client-core/src/accent.rs            |   5 +-
 crates/chorus-client-core/src/api.rs               |  35 +-
 crates/chorus-client-core/src/arrange.rs           |  12 +-
 crates/chorus-client-core/src/audio/convert.rs     |  10 +-
 crates/chorus-client-core/src/audio/engine.rs      | 319 ++----------
 .../chorus-client-core/src/audio/engine/tests.rs   | 265 ++++++++++
 crates/chorus-client-core/src/audio/mod.rs         |   5 +
 crates/chorus-client-core/src/audio/sound.rs       | 567 +++++++++++++++++++++
 crates/chorus-client-core/src/audio/spectrum.rs    | 103 ++++
 crates/chorus-client-core/src/discover.rs          |   2 +
 crates/chorus-client-core/src/explore.rs           |   9 +-
 crates/chorus-client-core/src/follow.rs            | 126 +++++
 crates/chorus-client-core/src/lib.rs               |   5 +-
 crates/chorus-client-core/src/library.rs           |  24 +
 crates/chorus-client-core/src/mirror.rs            |   1 +
 crates/chorus-client-core/src/mirror/offline.rs    | 157 ++++++
 crates/chorus-client-core/src/offline.rs           | 361 +++++++++++++
 crates/chorus-client-core/src/offline/worker.rs    | 415 +++++++++++++++
 crates/chorus-client-core/src/player.rs            |   6 +-
 crates/chorus-client-core/src/player/source.rs     |  16 +
 crates/chorus-client-core/src/player/tests.rs      |   1 +
 crates/chorus-client-core/src/playlists.rs         |  21 +-
 crates/chorus-client-core/src/queue_sync.rs        |   1 +
 crates/chorus-client-core/src/search.rs            |  38 +-
 crates/chorus-client-core/src/session.rs           |  28 +-
 crates/chorus-client-core/src/sorting.rs           | 256 ++++++++++
 crates/chorus-client-core/tests/it/layers.rs       |   1 +
 crates/chorus-domain/src/lib.rs                    |   2 +
 crates/chorus-domain/src/loudness.rs               |  81 +++
 crates/chorus-domain/src/num.rs                    |  37 ++
 crates/chorus-domain/src/queue.rs                  |  40 ++
 crates/chorus-domain/src/queue/tests.rs            |  25 +
 crates/chorus-server/src/lib.rs                    |   1 +
 crates/chorus-server/src/loudness.rs               |  44 ++
 crates/chorus-server/src/main.rs                   |  38 +-
 crates/chorus-server/src/playlists.rs              |  12 +-
 crates/chorus-services/src/discover/identify.rs    | 135 +++++
 crates/chorus-services/src/discover/mod.rs         |   1 +
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/loudness.rs             | 100 ++++
 .../chorus-services/src/playlist_files/import.rs   |  72 ++-
 crates/chorus-services/src/playlist_files/links.rs |  79 +++
 crates/chorus-services/src/playlist_files/mod.rs   |   1 +
 crates/chorus-services/src/playlists.rs            |  60 ++-
 crates/chorus-store/src/browse.rs                  |   5 +-
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/library.rs                 |   6 +-
 crates/chorus-store/src/loudness.rs                | 115 +++++
 crates/chorus-store/src/queue.rs                   |   3 +-
 crates/chorus-tui/src/action.rs                    |  10 +-
 crates/chorus-tui/src/app.rs                       | 107 ++--
 crates/chorus-tui/src/app/lookup.rs                | 148 ++++++
 crates/chorus-tui/src/app/sort.rs                  | 238 +++++++++
 crates/chorus-tui/src/config.rs                    |  12 +-
 crates/chorus-tui/src/event.rs                     |   2 +
 crates/chorus-tui/src/marks.rs                     |   7 +-
 crates/chorus-tui/src/page.rs                      |  20 +-
 crates/chorus-tui/src/playlist_edit.rs             |  14 +-
 crates/chorus-tui/src/services/playlists.rs        |  36 +-
 crates/chorus-tui/src/ui/details.rs                | 114 +++++
 crates/chorus-tui/src/ui/mod.rs                    |  18 +
 crates/chorus-tui/src/ui/overlay.rs                |  27 +-
 crates/chorus-tui/src/ui/views.rs                  |  29 +-
 crates/chorus-tui/tests/render.rs                  |  25 +-
 crates/chorus-wire/src/imports.rs                  |   3 +
 crates/chorus-wire/src/library.rs                  |   4 +
 crates/chorus-wire/src/playlists.rs                |  37 ++
 docs/DEBT.md                                       | 248 ++++-----
 docs/GAPS.md                                       |  46 +-
 docs/api/openapi.json                              | 214 ++++++++
 docs/debt-baseline.json                            |   8 +-
 docs/design/CAPABILITIES.md                        |   4 +-
 docs/design/CLIENT-CORE.md                         |   1 +
 docs/design/TUI.md                                 |  12 +
 docs/scripts/tui-demo.sh                           |  32 +-
 web/src/lib/api/schema.ts                          | 112 ++++
 92 files changed, 4931 insertions(+), 590 deletions(-)

### f8ba6ca7 — fix(client-core): the song shown is the song heard after a shuffle the server orders otherwise

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/player/tests.rs | 51 +++++++++++++++-
 crates/chorus-client-core/src/queue_sync.rs   | 86 ++++++++++++++++++++-------
 2 files changed, 115 insertions(+), 22 deletions(-)

### d9cbc718 — feat(metadata): ask AcoustID what a song sounds like; fingerprints documented [G-017, G-195 done] (not compiled yet)

- Author: alneb
- Date: 2026-12-12

 crates/chorus-api/src/metadata.rs                  |  34 +++++-
 crates/chorus-client-core/tests/it/layers.rs       |   1 +
 crates/chorus-metadata-sources/Cargo.toml          |   3 +-
 crates/chorus-metadata-sources/src/acoustid.rs     | 133 +++++++++++++++++++++
 crates/chorus-metadata-sources/src/lib.rs          |   2 +
 .../chorus-metadata-sources/tests/it/acoustid.rs   |  48 ++++++++
 crates/chorus-metadata-sources/tests/it/main.rs    |   1 +
 crates/chorus-metadata/src/hearing.rs              |  29 +++++
 crates/chorus-metadata/src/lib.rs                  |   2 +
 crates/chorus-server/Cargo.toml                    |   2 +-
 crates/chorus-server/src/main.rs                   |   3 +-
 crates/chorus-server/src/metadata.rs               |  22 ++++
 crates/chorus-services/src/hearing.rs              |  22 ++++
 crates/chorus-services/src/metadata/identify.rs    |  57 +++++++++
 crates/chorus-services/src/metadata/mod.rs         |  19 ++-
 crates/chorus-store/src/audio_facts.rs             |  31 ++++-
 crates/chorus-tui/src/action.rs                    |   2 +-
 crates/chorus-tui/src/app.rs                       |  16 ++-
 crates/chorus-tui/src/services.rs                  |  26 ++--
 crates/chorus-tui/src/sources.rs                   |  12 +-
 crates/chorus-tui/src/ui/mod.rs                    |   2 +-
 crates/chorus-tui/src/ui/overlay.rs                |   2 +-
 crates/chorus-wire/src/metadata.rs                 |   3 +
 docs/CREDITS.md                                    |   2 +
 docs/DEPLOY.md                                     |   4 +
 docs/GAPS.md                                       |  13 +-
 docs/INDEX.md                                      |   2 +
 docs/design/CAPABILITIES.md                        |   2 +
 docs/design/FINGERPRINTS.md                        |  77 ++++++++++++
 docs/design/IDENTITY.md                            |   5 +-
 docs/design/METADATA.md                            |   3 +
 docs/design/STORE.md                               |   3 +-
 docs/design/TUI.md                                 |   4 +-
 33 files changed, 539 insertions(+), 48 deletions(-)

### 04c92059 — feat(scanner): audio checksums and fingerprints in the background, moved files keep their rows [G-195, G-017 part] (not compiled yet)

- Author: alneb
- Date: 2026-12-12

 crates/chorus-server/src/hearing.rs                |  65 +++++++
 crates/chorus-server/src/lib.rs                    |   6 +-
 crates/chorus-server/src/main.rs                   |  11 +-
 crates/chorus-server/tests/it/read_only.rs         |   6 +-
 crates/chorus-services/src/hearing.rs              | 161 +++++++++++++++++
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/scanner.rs              |  63 ++++++-
 crates/chorus-services/src/scanner/lyrics_tests.rs |   6 +-
 crates/chorus-services/src/scanner/moved.rs        |  97 ++++++++++
 crates/chorus-services/src/scanner/moved_tests.rs  |  59 ++++++
 crates/chorus-services/src/scans.rs                |  18 +-
 crates/chorus-store/migrations/0001_schema.sql     |  16 +-
 crates/chorus-store/src/audio_facts.rs             | 200 +++++++++++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/library.rs                 |   2 +-
 15 files changed, 690 insertions(+), 23 deletions(-)

### 446afdbd — feat(metadata): covers, portraits, artist and album information [G-102 done, G-247 part] (not compiled yet)

- Author: alneb
- Date: 2026-12-12

 crates/chorus-api/src/info.rs                      |  91 +++++
 crates/chorus-api/src/lib.rs                       |   4 +
 crates/chorus-api/src/metadata.rs                  |   1 +
 crates/chorus-api/tests/it/library.rs              |  45 +++
 crates/chorus-api/tests/it/openapi.rs              |   1 +
 crates/chorus-client-core/src/cover.rs             | 109 ++++--
 crates/chorus-client-core/src/info.rs              | 118 ++++++
 crates/chorus-client-core/src/lib.rs               |   1 +
 crates/chorus-client-core/src/library.rs           |  14 +-
 crates/chorus-client-core/tests/it/explore.rs      |   8 +-
 crates/chorus-client-core/tests/it/layers.rs       |   3 +
 crates/chorus-client-core/tests/it/parity.rs       |   3 +
 crates/chorus-metadata-sources/Cargo.toml          |  10 +-
 crates/chorus-metadata-sources/src/coverart.rs     |  67 ++++
 crates/chorus-metadata-sources/src/fanart.rs       |  75 ++++
 crates/chorus-metadata-sources/src/lib.rs          |   8 +
 .../src/musicbrainz/records.rs                     |  84 ++++-
 crates/chorus-metadata-sources/src/web.rs          |  80 ++++
 crates/chorus-metadata-sources/src/wikidata.rs     | 382 +++++++++++++++++++
 crates/chorus-metadata-sources/tests/it/main.rs    |   1 +
 .../tests/it/musicbrainz_source.rs                 |   7 +-
 .../chorus-metadata-sources/tests/it/pictures.rs   |  96 +++++
 crates/chorus-metadata/src/consensus.rs            |   8 +-
 crates/chorus-metadata/src/lib.rs                  |   4 +
 crates/chorus-metadata/src/model.rs                |  12 +
 crates/chorus-metadata/src/picture.rs              |  30 ++
 crates/chorus-metadata/src/weblink.rs              |  79 ++++
 crates/chorus-providers/src/http.rs                |  30 +-
 crates/chorus-server/Cargo.toml                    |   2 +-
 crates/chorus-server/src/cli_parity.rs             |   1 +
 crates/chorus-server/src/main.rs                   |  11 +-
 crates/chorus-server/src/metadata.rs               | 141 ++++++-
 crates/chorus-server/src/musicbrainz.rs            |   5 +
 crates/chorus-services/src/art.rs                  |  72 +++-
 crates/chorus-services/src/info.rs                 | 160 ++++++++
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/library.rs              |   7 +-
 crates/chorus-services/src/metadata/explore.rs     |   4 +-
 crates/chorus-services/src/metadata/matching.rs    |  28 +-
 crates/chorus-services/src/metadata/mod.rs         |  13 +-
 crates/chorus-services/src/metadata/pictures.rs    | 267 +++++++++++++
 .../chorus-services/src/metadata/pictures_tests.rs | 129 +++++++
 crates/chorus-store/migrations/0001_schema.sql     |  21 +-
 crates/chorus-store/src/browse.rs                  |  31 +-
 crates/chorus-store/src/claim.rs                   |   9 +-
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/merge.rs                   |   1 +
 crates/chorus-store/src/picture.rs                 | 411 +++++++++++++++++++++
 crates/chorus-store/src/source_link.rs             |   1 +
 crates/chorus-subsonic/src/info.rs                 |  89 +++++
 crates/chorus-subsonic/src/lib.rs                  |  36 +-
 crates/chorus-subsonic/src/payload.rs              |   5 +
 crates/chorus-subsonic/tests/it/http.rs            |  23 ++
 crates/chorus-tui/src/action.rs                    |   4 +
 crates/chorus-tui/src/app.rs                       |  20 +-
 crates/chorus-tui/src/art.rs                       | 108 +++---
 crates/chorus-tui/src/event.rs                     |   8 +-
 crates/chorus-tui/src/info.rs                      |  34 ++
 crates/chorus-tui/src/lib.rs                       |   1 +
 crates/chorus-tui/src/reading.rs                   |   9 +-
 crates/chorus-tui/src/services.rs                  |  27 +-
 crates/chorus-tui/src/ui/mod.rs                    |   4 +-
 crates/chorus-tui/tests/render.rs                  |   4 +
 crates/chorus-tui/tests/render/info.rs             |  25 ++
 crates/chorus-wire/src/info.rs                     |  52 +++
 crates/chorus-wire/src/lib.rs                      |   1 +
 docs/CREDITS.md                                    |   2 +
 docs/DEPLOY.md                                     |  11 +
 docs/GAPS.md                                       |  15 +-
 docs/INDEX.md                                      |   2 +
 docs/design/API.md                                 |   3 +
 docs/design/ARTIST-INFO.md                         |  66 ++++
 docs/design/CAPABILITIES.md                        |   4 +-
 docs/design/CLIENT-CORE.md                         |   3 +
 docs/design/COVER-ART.md                           |  31 +-
 docs/design/METADATA.md                            |   4 +-
 docs/design/STORE.md                               |   3 +-
 docs/design/SUBSONIC.md                            |   4 +-
 docs/design/TUI.md                                 |   3 +
 docs/research/18-feature-inventory.md              |   9 +-
 docs/scripts/metadata-report.py                    |   4 +-
 81 files changed, 3093 insertions(+), 209 deletions(-)

### de7cc52d — feat(metadata): genres end to end [G-245 done, G-057 part] (not compiled yet)

- Author: alneb
- Date: 2026-12-12

 crates/chorus-api/src/genres.rs                    |  80 +++++
 crates/chorus-api/src/lib.rs                       |   4 +
 crates/chorus-api/src/library.rs                   |  14 +-
 crates/chorus-api/tests/it/connect.rs              |   1 +
 crates/chorus-api/tests/it/library.rs              |  23 ++
 crates/chorus-client-core/src/api.rs               |  13 +-
 crates/chorus-client-core/src/genres.rs            |  46 +++
 crates/chorus-client-core/src/lib.rs               |   1 +
 crates/chorus-client-core/tests/it/layers.rs       |   5 +-
 crates/chorus-client-core/tests/it/parity.rs       |   3 +
 crates/chorus-domain/src/entity.rs                 |   7 +-
 crates/chorus-domain/src/genre.rs                  |  90 ++++++
 crates/chorus-domain/src/id.rs                     |   1 +
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-metadata-sources/src/catalogue.rs    |   6 +-
 .../src/musicbrainz/records.rs                     |  41 ++-
 .../tests/it/musicbrainz_source.rs                 |   8 +
 crates/chorus-metadata/src/consensus.rs            |   4 +-
 crates/chorus-metadata/src/lookup.rs               |   4 +-
 crates/chorus-metadata/src/model.rs                |  34 +++
 crates/chorus-perf/src/main.rs                     |   1 +
 crates/chorus-perf/src/synth.rs                    |   1 +
 crates/chorus-services/src/genres.rs               |  25 ++
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/library.rs              |  14 +-
 crates/chorus-services/src/metadata/explore.rs     |   2 +-
 crates/chorus-services/src/model.rs                |   2 +-
 crates/chorus-services/src/scanner.rs              |  16 +
 crates/chorus-services/src/search.rs               |   1 +
 crates/chorus-store/migrations/0001_schema.sql     |  34 +++
 crates/chorus-store/src/browse.rs                  |  15 +-
 crates/chorus-store/src/claim.rs                   |  39 ++-
 crates/chorus-store/src/genre.rs                   | 323 +++++++++++++++++++++
 crates/chorus-store/src/lib.rs                     |   3 +
 crates/chorus-store/src/library.rs                 |   2 +
 crates/chorus-store/src/queue.rs                   |  23 +-
 crates/chorus-store/src/remote.rs                  |   1 +
 crates/chorus-store/src/scan.rs                    |   1 +
 crates/chorus-store/src/source_link.rs             |  30 +-
 crates/chorus-store/src/uid.rs                     |   1 +
 crates/chorus-subsonic/src/genres.rs               |  56 ++++
 crates/chorus-subsonic/src/lib.rs                  |  42 ++-
 crates/chorus-subsonic/src/payload.rs              |  23 ++
 crates/chorus-subsonic/tests/it/http.rs            |  35 ++-
 crates/chorus-tui/src/action.rs                    |   4 +
 crates/chorus-tui/src/app.rs                       |  32 +-
 crates/chorus-tui/src/event.rs                     |   4 +
 crates/chorus-tui/src/genres.rs                    | 142 +++++++++
 crates/chorus-tui/src/lib.rs                       |   1 +
 crates/chorus-tui/src/services.rs                  |  23 +-
 crates/chorus-tui/src/ui/genres.rs                 |  42 +++
 crates/chorus-tui/src/ui/mod.rs                    |   8 +
 crates/chorus-tui/src/ui/overlay.rs                |   4 +-
 crates/chorus-tui/tests/render.rs                  |   5 +
 crates/chorus-tui/tests/render/genres.rs           |  29 ++
 crates/chorus-wire/src/genres.rs                   |  17 ++
 crates/chorus-wire/src/lib.rs                      |   1 +
 docs/CREDITS.md                                    |   2 +
 docs/GAPS.md                                       |  18 +-
 docs/INDEX.md                                      |   2 +
 docs/design/API.md                                 |   5 +-
 docs/design/CAPABILITIES.md                        |   2 +
 docs/design/CLIENT-CORE.md                         |   4 +
 docs/design/GENRES.md                              |  73 +++++
 docs/design/METADATA.md                            |   3 +
 docs/design/SHUFFLE.md                             |   3 +-
 docs/design/STORE.md                               |   3 +-
 docs/design/SUBSONIC.md                            |   6 +-
 docs/design/TUI.md                                 |   3 +
 docs/research/18-feature-inventory.md              |   7 +-
 docs/scripts/metadata-report.py                    |   4 +-
 72 files changed, 1428 insertions(+), 97 deletions(-)

### 06897fe1 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 40 ++++++++++++++++++++++++++++++++++++----
 1 file changed, 36 insertions(+), 4 deletions(-)

### 2ed4cbd6 — feat(tui): mark several rows and act on all of them [G-091 part]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-tui/src/action.rs             |   6 ++
 crates/chorus-tui/src/app.rs                | 127 ++++++++++++++++++++++++----
 crates/chorus-tui/src/lib.rs                |   3 +-
 crates/chorus-tui/src/marks.rs              | 124 +++++++++++++++++++++++++++
 crates/chorus-tui/src/page.rs               |   7 +-
 crates/chorus-tui/src/playlist_edit.rs      |  31 +++++--
 crates/chorus-tui/src/services/playlists.rs |  25 +++---
 crates/chorus-tui/src/ui/mod.rs             |  27 ++++++
 crates/chorus-tui/src/ui/overlay.rs         |   8 +-
 crates/chorus-tui/src/ui/views.rs           |  12 +--
 crates/chorus-tui/tests/render.rs           |   5 ++
 crates/chorus-tui/tests/render/marks.rs     |  89 +++++++++++++++++++
 crates/chorus-tui/tests/render/playlists.rs |  21 ++++-
 docs/GAPS.md                                |   2 +-
 docs/design/TUI.md                          |  17 +++-
 15 files changed, 453 insertions(+), 51 deletions(-)

### 42dd280d — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 35 +++++++++++++++++++++++++++++++----
 1 file changed, 31 insertions(+), 4 deletions(-)

### a9b4e4bc — feat(tui,client-core): the general copy preference in Settings [G-212 done]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/copy_rules.rs | 108 ++++++++++++++++++++++++++++
 crates/chorus-client-core/src/lib.rs        |   1 +
 crates/chorus-tui/src/app.rs                |  13 +++-
 crates/chorus-tui/src/event.rs              |   2 +
 crates/chorus-tui/src/services.rs           |  11 +++
 crates/chorus-tui/src/ui/views.rs           |   7 ++
 crates/chorus-tui/tests/render.rs           |  20 ++++++
 docs/GAPS.md                                |  10 +--
 docs/design/CAPABILITIES.md                 |   3 +-
 docs/design/TUI.md                          |   9 ++-
 10 files changed, 176 insertions(+), 8 deletions(-)

### edc236d5 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 33 +++++++++++++++++++++++++++++----
 1 file changed, 29 insertions(+), 4 deletions(-)

### fb24630f — feat(tui,client-core): pin a copy on its own edition [G-212 part]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/details.rs | 21 ++++++++++++----
 crates/chorus-tui/src/action.rs          |  4 ++++
 crates/chorus-tui/src/app.rs             | 41 ++++++++++++++++++++++++--------
 crates/chorus-tui/src/services.rs        |  4 ++--
 crates/chorus-tui/src/ui/mod.rs          |  9 ++++---
 crates/chorus-tui/tests/render.rs        |  8 +++++++
 docs/GAPS.md                             | 14 +++++------
 docs/design/TUI.md                       | 10 +++++++-
 8 files changed, 83 insertions(+), 28 deletions(-)

### 53b73f36 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 33 +++++++++++++++++++++++++++++----
 1 file changed, 29 insertions(+), 4 deletions(-)

### 2e4e4e2d — feat(domain,server): chorusd shuffle-metrics [G-156 done]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-domain/src/shuffle.rs         |   2 +
 crates/chorus-domain/src/shuffle/metrics.rs | 142 ++++++++++++++++++++++++++++
 crates/chorus-server/src/cli_parity.rs      |   1 +
 crates/chorus-server/src/lib.rs             |   1 +
 crates/chorus-server/src/main.rs            |  21 +++-
 crates/chorus-server/src/shuffle_cmd.rs     |  99 +++++++++++++++++++
 docs/GAPS.md                                |  12 +--
 docs/design/SHUFFLE.md                      |  33 ++++++-
 8 files changed, 300 insertions(+), 11 deletions(-)

### c508dcc6 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 39 +++++++++++++++++++++++++++++++++++----
 1 file changed, 35 insertions(+), 4 deletions(-)

### b0f4a79b — feat(client-core): unconfirmed queue edits survive a restart [G-009 done]

- Author: alneb
- Date: 2026-12-12

 .../migrations/0007_queue_pending.sql              |  8 +++
 crates/chorus-client-core/src/mirror.rs            | 17 ++++++
 crates/chorus-client-core/src/mirror/pending.rs    | 59 ++++++++++++++++++++
 crates/chorus-client-core/src/player.rs            | 45 ++++++++++++++-
 crates/chorus-client-core/src/player/edits.rs      |  2 +-
 crates/chorus-client-core/src/player/pending.rs    | 52 +++++++++++++++++
 crates/chorus-client-core/src/player/tests.rs      | 65 ++++++++++++++++++++++
 crates/chorus-client-core/src/queue_sync.rs        | 43 +++++++++++++-
 crates/chorus-client-core/src/session.rs           |  3 +-
 crates/chorus-client-core/tests/it/connect.rs      |  1 +
 crates/chorus-client-core/tests/it/plays.rs        |  2 +
 docs/GAPS.md                                       | 10 ++--
 docs/design/CLIENT-CORE.md                         | 10 +++-
 docs/design/SHUFFLE.md                             |  4 +-
 14 files changed, 308 insertions(+), 13 deletions(-)

### 94c4206a — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 29 +++++++++++++++++++++++++----
 1 file changed, 25 insertions(+), 4 deletions(-)

### 895f9d53 — feat(domain,store): recency and play-through in the shuffle weights [G-152 part]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-domain/src/shuffle.rs |  49 +++++++++++-
 crates/chorus-store/src/queue.rs    | 146 ++++++++++++++++++++++++++++++++++--
 docs/GAPS.md                        |   4 +-
 docs/design/SHUFFLE.md              |  24 ++++++
 4 files changed, 210 insertions(+), 13 deletions(-)

### b068fb0c — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 29 +++++++++++++++++++++++++----
 1 file changed, 25 insertions(+), 4 deletions(-)

### d9e0fb91 — feat(client-core): the player moves on with the queue's Advance [G-151 done]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/player.rs       | 30 +++++++++++++++++++++++---
 crates/chorus-client-core/src/player/tests.rs | 31 +++++++++++++++++++++++++++
 docs/GAPS.md                                  | 10 ++++-----
 docs/design/SHUFFLE.md                        | 20 ++++++++++++++++-
 4 files changed, 82 insertions(+), 9 deletions(-)

### 8bfd2d6a — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 34 ++++++++++++++++++++++++++++++----
 1 file changed, 30 insertions(+), 4 deletions(-)

### 0f603f6b — feat(tui,client-core): the Queue view in sections [G-154 done]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/lib.rs        |   1 +
 crates/chorus-client-core/src/queue_view.rs | 181 ++++++++++++++++++++++++++++
 crates/chorus-tui/src/app.rs                |  56 +++++++--
 crates/chorus-tui/src/page.rs               |  38 +++---
 crates/chorus-tui/src/ui/views.rs           |  34 +++---
 crates/chorus-tui/tests/render.rs           |   7 ++
 docs/GAPS.md                                |   9 +-
 docs/design/SHUFFLE.md                      |  15 ++-
 docs/design/TUI.md                          |   8 +-
 9 files changed, 300 insertions(+), 49 deletions(-)

### 488f4e46 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 1037 +++++++++++++++++++++++++++++++++++++++++++++----------
 1 file changed, 857 insertions(+), 180 deletions(-)

### 91984503 — Merge the discovery lane into main (40 commits: B1–B3, SponsorBlock, the stream matcher)

- Author: alneb
- Date: 2026-12-12

### 73593bfe — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 41 +++++++++++++++++++++++++++++++++++++----
 1 file changed, 37 insertions(+), 4 deletions(-)

### c5be1545 — feat(tui,client-core): a source's record and the sources' status in the TUI [G-304 done]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/sources.rs | 123 +++++++++++++++++++++++++++++++
 crates/chorus-tui/src/action.rs          |   3 +
 crates/chorus-tui/src/app.rs             |  72 ++++++++++++++++--
 crates/chorus-tui/src/event.rs           |   2 +
 crates/chorus-tui/src/lib.rs             |   4 +-
 crates/chorus-tui/src/reading.rs         |  47 ++++++++++++
 crates/chorus-tui/src/services.rs        |  25 +++++++
 crates/chorus-tui/src/ui/mod.rs          |   2 +
 crates/chorus-tui/src/ui/overlay.rs      |  46 ++++++++----
 crates/chorus-tui/src/ui/views.rs        |   5 +-
 crates/chorus-tui/tests/render.rs        |  24 ++++++
 docs/DEBT.md                             |  49 ++++++------
 docs/GAPS.md                             |   8 +-
 docs/debt-baseline.json                  |   2 +-
 docs/design/CAPABILITIES.md              |   5 +-
 docs/design/TUI.md                       |  16 +++-
 16 files changed, 381 insertions(+), 52 deletions(-)

### 90a1112f — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 36 ++++++++++++++++++++++++++++++++----
 1 file changed, 32 insertions(+), 4 deletions(-)

### 931ed93c — feat(subsonic,store): the play queue over Subsonic, with OpenSubsonic indexBasedQueue [G-153]

- Author: alneb
- Date: 2026-12-12

 ...8c25aecf767872e82b1d16de1a63684676a819eea0.json |  50 +++++
 crates/chorus-store/src/queue.rs                   |  13 +-
 crates/chorus-subsonic/src/lib.rs                  |  23 +-
 crates/chorus-subsonic/src/payload.rs              |   1 +
 crates/chorus-subsonic/src/queue.rs                | 248 +++++++++++++++++++++
 crates/chorus-subsonic/src/scans.rs                |   9 +-
 crates/chorus-subsonic/tests/it/http.rs            |  36 +++
 docs/GAPS.md                                       |   8 +-
 docs/design/CAPABILITIES.md                        |   4 +-
 docs/design/SHUFFLE.md                             |   5 +-
 docs/design/SUBSONIC.md                            |   2 +
 11 files changed, 382 insertions(+), 17 deletions(-)

### 499d5426 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 39 +++++++++++++++++++++++++++++++++++----
 1 file changed, 35 insertions(+), 4 deletions(-)

### d855ef70 — feat(tui,client-core): match an unmatched playlist entry in the TUI [G-133 part 5]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/explore.rs    |   5 +
 crates/chorus-tui/src/app.rs                | 113 ++++++++++++------
 crates/chorus-tui/src/event.rs              |   2 +
 crates/chorus-tui/src/page.rs               |   1 +
 crates/chorus-tui/src/playlist_edit.rs      |  65 +++++++++--
 crates/chorus-tui/src/services.rs           |  18 ++-
 crates/chorus-tui/src/services/playlists.rs |  32 +++++
 crates/chorus-tui/src/ui/mod.rs             |   2 +
 crates/chorus-tui/src/ui/overlay.rs         |  16 +++
 crates/chorus-tui/tests/render.rs           | 150 ++++--------------------
 crates/chorus-tui/tests/render/playlists.rs | 173 ++++++++++++++++++++++++++++
 docs/GAPS.md                                |   2 +-
 docs/design/CAPABILITIES.md                 |   4 +-
 docs/design/TUI.md                          |  10 +-
 14 files changed, 410 insertions(+), 183 deletions(-)

### 29a49694 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 38 ++++++++++++++++++++++++++++++++++----
 1 file changed, 34 insertions(+), 4 deletions(-)

### b10052db — feat(tui,client-core): playlist sharing in the TUI: members, roles, hand-over [G-133 part 4]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/explore.rs    |  19 ++++-
 crates/chorus-tui/src/action.rs             |  17 +++-
 crates/chorus-tui/src/app.rs                | 118 ++++++++++++++++++++++++----
 crates/chorus-tui/src/event.rs              |   2 +
 crates/chorus-tui/src/page.rs               |   2 +
 crates/chorus-tui/src/playlist_edit.rs      |  68 ++++++++++++++++
 crates/chorus-tui/src/services/playlists.rs |  36 +++++++++
 crates/chorus-tui/src/ui/mod.rs             |  18 ++++-
 crates/chorus-tui/src/ui/overlay.rs         |  33 ++++++++
 crates/chorus-tui/tests/render.rs           |  34 +++++++-
 docs/GAPS.md                                |   2 +-
 docs/design/CAPABILITIES.md                 |   6 +-
 docs/design/TUI.md                          |  13 ++-
 13 files changed, 341 insertions(+), 27 deletions(-)

### 49db9dbc — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 40 ++++++++++++++++++++++++++++++++++++----
 1 file changed, 36 insertions(+), 4 deletions(-)

### 036ba5df — feat(tui,client-core): playlist history and undo in the TUI [G-133 part 3]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/explore.rs    |  33 +++++-
 crates/chorus-tui/src/action.rs             |   3 +
 crates/chorus-tui/src/app.rs                |  46 ++++++-
 crates/chorus-tui/src/event.rs              |   2 +
 crates/chorus-tui/src/playlist_edit.rs      |  46 ++++++-
 crates/chorus-tui/src/services.rs           | 127 +-------------------
 crates/chorus-tui/src/services/playlists.rs | 178 ++++++++++++++++++++++++++++
 crates/chorus-tui/src/ui/mod.rs             |   3 +
 crates/chorus-tui/src/ui/overlay.rs         |  20 ++++
 crates/chorus-tui/tests/render.rs           |  18 +++
 docs/DEBT.md                                |  39 +++---
 docs/GAPS.md                                |   2 +-
 docs/debt-baseline.json                     |   4 +-
 docs/design/CAPABILITIES.md                 |   4 +-
 docs/design/TUI.md                          |  12 +-
 15 files changed, 378 insertions(+), 159 deletions(-)

### 94206003 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 35 +++++++++++++++++++++++++++++++----
 1 file changed, 31 insertions(+), 4 deletions(-)

### 138268ac — feat(tui): playlist editing, part 2: rename, save a copy, delete [G-133]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-tui/src/action.rs        |  17 ++++-
 crates/chorus-tui/src/app.rs           | 122 +++++++++++++++++++++++++--------
 crates/chorus-tui/src/playlist_edit.rs |  26 +++++++
 crates/chorus-tui/src/services.rs      |  42 ++++++++++++
 crates/chorus-tui/src/ui/mod.rs        |  12 +++-
 crates/chorus-tui/src/ui/overlay.rs    |  17 +++++
 crates/chorus-tui/tests/render.rs      |  28 ++++++++
 docs/GAPS.md                           |   2 +-
 docs/design/CAPABILITIES.md            |   4 +-
 docs/design/TUI.md                     |  14 +++-
 10 files changed, 244 insertions(+), 40 deletions(-)

### d968c964 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 40 ++++++++++++++++++++++++++++++++++++----
 1 file changed, 36 insertions(+), 4 deletions(-)

### b286be81 — feat(tui,client-core): playlist editing, part 1: add, new playlist, move, remove [G-133]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/explore.rs | 30 +++++++++-
 crates/chorus-client-core/src/library.rs |  5 +-
 crates/chorus-tui/src/action.rs          | 19 +++++--
 crates/chorus-tui/src/app.rs             | 97 +++++++++++++++++++++++++++++++-
 crates/chorus-tui/src/event.rs           |  3 +
 crates/chorus-tui/src/lib.rs             |  4 +-
 crates/chorus-tui/src/page.rs            |  2 +
 crates/chorus-tui/src/playlist_edit.rs   | 64 +++++++++++++++++++++
 crates/chorus-tui/src/services.rs        | 83 ++++++++++++++++++++++++++-
 crates/chorus-tui/src/ui/mod.rs          | 44 ++++++++++-----
 crates/chorus-tui/src/ui/overlay.rs      | 30 ++++++++++
 crates/chorus-tui/tests/render.rs        | 51 +++++++++++++++++
 docs/GAPS.md                             |  8 +--
 docs/design/CAPABILITIES.md              |  6 +-
 docs/design/TUI.md                       | 21 ++++++-
 15 files changed, 436 insertions(+), 31 deletions(-)

### 6a466c7e — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 39 +++++++++++++++++++++++++++++++++++----
 1 file changed, 35 insertions(+), 4 deletions(-)

### f70cb97b — feat(tui,client-core): the Listens popup: history, unlinked texts, doubtful links [G-086 TUI part]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/listens.rs |  55 +++++++++++-
 crates/chorus-tui/src/action.rs          |  28 ++++++-
 crates/chorus-tui/src/app.rs             |  82 +++++++++++++++++-
 crates/chorus-tui/src/event.rs           |   4 +
 crates/chorus-tui/src/journal.rs         |   4 +-
 crates/chorus-tui/src/lib.rs             |   4 +-
 crates/chorus-tui/src/listens.rs         | 139 +++++++++++++++++++++++++++++++
 crates/chorus-tui/src/services.rs        |  94 +++++++++++++++++++++
 crates/chorus-tui/src/ui/mod.rs          |  10 ++-
 crates/chorus-tui/src/ui/overlay.rs      |  41 +++++++++
 crates/chorus-tui/tests/render.rs        |  76 +++++++++++++++++
 docs/GAPS.md                             |   8 +-
 docs/design/CAPABILITIES.md              |   5 +-
 docs/design/TUI.md                       |  13 +++
 14 files changed, 543 insertions(+), 20 deletions(-)

### 778237c8 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 41 +++++++++++++++++++++++++++++++++++++----
 1 file changed, 37 insertions(+), 4 deletions(-)

### d141c0e8 — feat(tui,client-core): the Journal: my changes, library history, review inbox [G-132]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/journal.rs | 311 +++++++++++++++++++++++++++++++
 crates/chorus-client-core/src/lib.rs     |   1 +
 crates/chorus-tui/src/action.rs          |  27 ++-
 crates/chorus-tui/src/app.rs             | 105 ++++++++---
 crates/chorus-tui/src/event.rs           |   2 +
 crates/chorus-tui/src/journal.rs         | 103 ++++++++++
 crates/chorus-tui/src/lib.rs             |   4 +-
 crates/chorus-tui/src/services.rs        |  77 ++++++++
 crates/chorus-tui/src/ui/mod.rs          |  12 +-
 crates/chorus-tui/src/ui/overlay.rs      |  44 ++++-
 crates/chorus-tui/tests/render.rs        |  39 ++++
 docs/DEBT.md                             | 126 +++++++------
 docs/GAPS.md                             |   8 +-
 docs/debt-baseline.json                  |   4 +-
 docs/design/CAPABILITIES.md              |   7 +-
 docs/design/TUI.md                       |  12 ++
 16 files changed, 781 insertions(+), 101 deletions(-)

### 3f48874c — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 38 +++++++++++++++++++++++++++++++++-----
 1 file changed, 33 insertions(+), 5 deletions(-)

### 9d6054d9 — feat(tui,client-core): play one chosen copy, this once [G-213]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/details.rs           | 10 +++-
 crates/chorus-client-core/src/player.rs            | 26 ++-------
 .../chorus-client-core/src/player/server_source.rs | 62 ++++++++++++++++++++++
 crates/chorus-client-core/src/session.rs           | 15 +++++-
 crates/chorus-client-core/tests/it/plays.rs        | 35 ++++++++++++
 crates/chorus-tui/src/action.rs                    |  3 ++
 crates/chorus-tui/src/app.rs                       | 16 ++++++
 crates/chorus-tui/tests/render.rs                  | 11 ++++
 docs/GAPS.md                                       |  8 +--
 docs/design/CAPABILITIES.md                        |  3 +-
 docs/design/TUI.md                                 |  7 +++
 11 files changed, 166 insertions(+), 30 deletions(-)

### 184c18f6 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 662 ++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 620 insertions(+), 42 deletions(-)

### 5d3adab6 — merge: metadata lane (MD1.1–MD1.9: claims, consensus, MusicBrainz and catalogue sources, sources API, TUI Sources popup, use-a-claim, metadata report)

- Author: alneb
- Date: 2026-12-12

### c27c481d — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 45 ++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 42 insertions(+), 3 deletions(-)

### 78dde845 — feat(metadata): "use this value": a source's claim becomes the field's manual edit [G-303 done]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-api/src/lib.rs                   |   1 +
 crates/chorus-api/src/metadata.rs              |  28 ++++-
 crates/chorus-api/tests/it/metadata.rs         |  51 +++++++++
 crates/chorus-client-core/src/sources.rs       |  15 ++-
 crates/chorus-client-core/tests/it/layers.rs   |   8 ++
 crates/chorus-domain/src/identity.rs           |   5 +
 crates/chorus-metadata/src/rules/mod.rs        |   1 +
 crates/chorus-services/src/metadata/explore.rs | 103 ++++++++++++++++-
 crates/chorus-store/src/edit.rs                |  13 +--
 crates/chorus-tui/src/app.rs                   |   6 +-
 crates/chorus-tui/src/services.rs              |  13 +++
 crates/chorus-tui/src/sources.rs               |  10 ++
 crates/chorus-tui/src/ui/overlay.rs            |   4 +-
 crates/chorus-tui/tests/render.rs              |  16 +++
 crates/chorus-wire/src/metadata.rs             |   9 ++
 docs/GAPS.md                                   |   8 +-
 docs/api/openapi.json                          | 147 +++++++++++++++++++++++++
 docs/design/CAPABILITIES.md                    |   1 +
 docs/design/CLIENT-CORE.md                     |   1 +
 docs/design/METADATA.md                        |   2 +-
 docs/design/TUI.md                             |   2 +-
 web/src/lib/api/schema.ts                      |  96 ++++++++++++++++
 22 files changed, 520 insertions(+), 20 deletions(-)

### 4cfe9b92 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 39 ++++++++++++++++++++++++++++++++-------
 1 file changed, 32 insertions(+), 7 deletions(-)

### ccf95e8f — feat(scripts): metadata-report.py: coverage, disagreements, decisions, lifted links, holdout audit [G-308 part, MD1.9]

- Author: alneb
- Date: 2026-12-12

 docs/GAPS.md                         |   8 +-
 docs/design/METADATA.md              |   2 +-
 docs/scripts/gate.sh                 |   2 +
 docs/scripts/metadata-report.py      | 203 +++++++++++++++++++++++++++++++++++
 docs/scripts/test_metadata_report.py | 161 +++++++++++++++++++++++++++
 5 files changed, 371 insertions(+), 5 deletions(-)

### 4130ac53 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 262 +++++++++++++++++++++++++++++++-------------------------
 1 file changed, 145 insertions(+), 117 deletions(-)

### 8d8020b0 — fix(scripts): prune-targets matches cargo 1.100's fingerprint file names (freed 0 MiB before)

- Author: alneb
- Date: 2026-12-12

 docs/scripts/prune-targets.sh | 9 ++++++---
 1 file changed, 6 insertions(+), 3 deletions(-)

### 385033c2 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 37 ++++++++++++++++++++++++++++++++++---
 1 file changed, 34 insertions(+), 3 deletions(-)

### e1daa8f3 — feat(tui): the Sources popup: where values came from, unlink, ask MusicBrainz, link [G-304 part, MD1.8c]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-tui/Cargo.toml        |   2 +-
 crates/chorus-tui/src/action.rs     |  31 +++++++-
 crates/chorus-tui/src/app.rs        |  87 +++++++++++++++++++++-
 crates/chorus-tui/src/event.rs      |   4 +
 crates/chorus-tui/src/lib.rs        |   3 +-
 crates/chorus-tui/src/services.rs   |  55 ++++++++++++++
 crates/chorus-tui/src/sources.rs    | 142 ++++++++++++++++++++++++++++++++++++
 crates/chorus-tui/src/ui/mod.rs     |   9 ++-
 crates/chorus-tui/src/ui/overlay.rs |  99 +++++++++++++++++++++++++
 crates/chorus-tui/tests/render.rs   |  46 +++++++++++-
 docs/GAPS.md                        |   9 ++-
 docs/design/CAPABILITIES.md         |   8 +-
 docs/design/METADATA.md             |   2 +-
 docs/design/TUI.md                  |   3 +
 14 files changed, 481 insertions(+), 19 deletions(-)

### 4acdf8eb — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 43 ++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 40 insertions(+), 3 deletions(-)

### 9427ea9d — feat(metadata): a source's record and the on-demand lookup over the API [G-303 part, MD1.8b]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-api/Cargo.toml                      |   2 +-
 crates/chorus-api/src/lib.rs                      |   2 +
 crates/chorus-api/src/metadata.rs                 | 177 +++++++-
 crates/chorus-api/tests/it/metadata.rs            |  59 +++
 crates/chorus-client-core/Cargo.toml              |   2 +-
 crates/chorus-client-core/src/sources.rs          |  16 +-
 crates/chorus-client-core/tests/it/layers.rs      |  13 +
 crates/chorus-client-core/tests/it/parity.rs      |   1 +
 crates/chorus-client-core/tests/it/support/mod.rs |  14 +-
 crates/chorus-services/Cargo.toml                 |   2 +
 crates/chorus-services/src/metadata/fixed.rs      |  58 +++
 crates/chorus-services/src/metadata/matching.rs   |  37 ++
 crates/chorus-services/src/metadata/mod.rs        |   8 +-
 crates/chorus-wire/src/metadata.rs                | 110 +++++
 docs/GAPS.md                                      |   2 +-
 docs/api/openapi.json                             | 518 ++++++++++++++++++++++
 docs/design/CAPABILITIES.md                       |   2 +
 docs/design/CLIENT-CORE.md                        |   2 +
 docs/design/METADATA.md                           |   2 +-
 web/src/lib/api/schema.ts                         | 266 +++++++++++
 20 files changed, 1284 insertions(+), 9 deletions(-)

### b3af3b99 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 47 ++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 44 insertions(+), 3 deletions(-)

### 34f83a48 — feat(metadata): the sources explorer's routes, wire and client calls [G-303 part, MD1.8a]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-api/src/lib.rs                   |   6 +
 crates/chorus-api/src/metadata.rs              | 192 ++++++++
 crates/chorus-api/src/ports.rs                 |  11 +
 crates/chorus-api/tests/it/main.rs             |   1 +
 crates/chorus-api/tests/it/metadata.rs         | 127 ++++++
 crates/chorus-client-core/src/lib.rs           |   1 +
 crates/chorus-client-core/src/sources.rs       |  42 ++
 crates/chorus-client-core/tests/it/layers.rs   |  11 +
 crates/chorus-client-core/tests/it/parity.rs   |   2 +
 crates/chorus-domain/src/openapi.rs            |   1 +
 crates/chorus-server/src/main.rs               |  60 ++-
 crates/chorus-services/src/metadata/explore.rs |  94 ++++
 crates/chorus-services/src/metadata/mod.rs     |   6 +
 crates/chorus-store/src/claim.rs               |  13 +-
 crates/chorus-store/src/merge.rs               |   7 +
 crates/chorus-store/src/source_link.rs         |   6 +-
 crates/chorus-wire/src/lib.rs                  |   1 +
 crates/chorus-wire/src/metadata.rs             | 114 +++++
 docs/GAPS.md                                   |   9 +-
 docs/api/openapi.json                          | 577 +++++++++++++++++++++++++
 docs/design/CAPABILITIES.md                    |   5 +
 docs/design/CLIENT-CORE.md                     |   5 +
 docs/design/METADATA.md                        |   2 +-
 web/src/lib/api/schema.ts                      | 360 +++++++++++++++
 24 files changed, 1620 insertions(+), 33 deletions(-)

### 4c23b873 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 639 +++++++++++++++++++++++++++++++++++++++++++++-----------
 1 file changed, 520 insertions(+), 119 deletions(-)

### 3765f8dc — feat(metadata): sources crate, MusicBrainz and catalogue sources, release matching, catalogue links [G-302, G-235 part, G-173 part, MD1.4–MD1.7]

- Author: alneb
- Date: 2026-12-12

 ...b7b1e961a1355ccb0ea725791251a36ae5f55a711e.json |  21 -
 ...84f68cbf920d6088908f80f9dad939ca44cb526d5c.json |  50 ++
 ...13b85a27620b8d9b99396f1bee65b4782240559319.json |  26 +
 ...0d04f7818bae0c52ba6797eb990c76fa1e2dcd623f.json |  26 +
 ...e27081ffb59f08c4ad99fb758c730ba3a2ffda6a6f.json |  54 ++
 ...496a9fb313e73f3f40356693be4e08ca335e115220.json |  26 +
 ...37815a07c22c96a5480646ac1f2064da7e9b10ee35.json | 112 +++
 ...fa820a9eaf7fac0f04b460d979f3c410e06c223dc7.json |  12 +
 ...99d7c0ad92c0861253886155a1f5f704ceaff1edef.json |  33 +
 ...9c662ac4b8f385ea037f347654be1ce82a4cf716c1.json |  12 +
 ...0cc80170abe447b73bb270e8ccef7bb9641f390f0c.json |  33 +
 ...6223b66ad8e17e85e12ed8a2cc56ac7132d41e137b.json |  12 +
 ...06f7114e93d2a96fbf9b219196410e8bb14fad34df.json |  21 +
 ...6b1068f8abfcd4ba0e1b5c8f60cd3efd4b5c4fb380.json |  74 ++
 ...e0dec70504dde96d2c69e0ea0b23e6d38b9ee92512.json |  38 +
 ...a86c52d212abad565c0bb9f642e41032d113f8464e.json |  26 +
 ...f51eff3449fce37ee90fc6c30e3c3880f407ba2768.json |  12 +
 ...37957274e5a01388490815d71db3bffba5432d0072.json | 105 +++
 ...7f983a36eae57585d825620e934c759366860e98d2.json |  26 +
 ...0891f7a6262b3f46ff966604a078ab92e574bb2cdb.json |  26 +
 Cargo.lock                                         |  22 +
 Cargo.toml                                         |   3 +-
 crates/chorus-domain/src/identity.rs               |   9 +
 crates/chorus-metadata-sources/Cargo.toml          |  38 +
 crates/chorus-metadata-sources/src/catalogue.rs    | 395 +++++++++
 crates/chorus-metadata-sources/src/lib.rs          |   8 +
 .../src/musicbrainz/mod.rs}                        |  43 +-
 .../src/musicbrainz/records.rs                     | 503 +++++++++++
 .../chorus-metadata-sources/tests/it/catalogue.rs  | 154 ++++
 crates/chorus-metadata-sources/tests/it/main.rs    |  11 +
 .../tests/it/musicbrainz_client.rs                 |  12 +-
 .../tests/it/musicbrainz_source.rs                 | 118 +++
 crates/chorus-metadata/Cargo.toml                  |   2 +-
 crates/chorus-metadata/src/lookup.rs               |  70 +-
 crates/chorus-metadata/src/model.rs                |  36 +
 crates/chorus-metadata/src/rules/mod.rs            |   7 +-
 crates/chorus-metadata/src/rules/recording.rs      |  66 ++
 crates/chorus-metadata/src/rules/release.rs        | 491 +++++++++++
 crates/chorus-metadata/tests/it/catalogue_cases.rs |  86 ++
 crates/chorus-metadata/tests/it/main.rs            |   2 +
 crates/chorus-metadata/tests/it/normal_forms.rs    |   2 +-
 crates/chorus-providers/Cargo.toml                 |   2 +-
 crates/chorus-providers/src/lib.rs                 |   2 -
 .../chorus-providers/tests/it/bounded_answers.rs   |  11 -
 crates/chorus-providers/tests/it/main.rs           |   1 -
 crates/chorus-server/Cargo.toml                    |   3 +
 crates/chorus-server/src/cli_parity.rs             |   7 +
 crates/chorus-server/src/lib.rs                    |   2 +
 crates/chorus-server/src/listens_cmd.rs            |  48 +-
 crates/chorus-server/src/main.rs                   |  64 +-
 crates/chorus-server/src/metadata.rs               | 156 ++++
 crates/chorus-server/src/musicbrainz.rs            |  88 +-
 crates/chorus-server/src/sweeping.rs               |  56 ++
 crates/chorus-services/Cargo.toml                  |   2 +
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/metadata/catalogue.rs   | 100 +++
 crates/chorus-services/src/metadata/matching.rs    | 341 ++++++++
 .../chorus-services/src/metadata/matching_tests.rs | 164 ++++
 crates/chorus-services/src/metadata/mod.rs         | 148 ++++
 crates/chorus-store/Cargo.toml                     |   2 +
 crates/chorus-store/src/claim.rs                   |  67 +-
 crates/chorus-store/src/edit.rs                    |   3 +-
 crates/chorus-store/src/lib.rs                     |   7 +-
 crates/chorus-store/src/merge.rs                   |  17 +-
 crates/chorus-store/src/packed.rs                  |  23 +
 crates/chorus-store/src/release_facts.rs           | 193 +++++
 crates/chorus-store/src/server_settings.rs         |   3 +-
 crates/chorus-store/src/source_link.rs             | 936 +++++++++++++++++++++
 docs/ARCHITECTURE.md                               |   5 +-
 docs/DEBT.md                                       | 179 ++--
 docs/GAPS.md                                       |  19 +-
 docs/api/openapi.json                              |  47 +-
 docs/debt-baseline.json                            |  10 +-
 docs/design/METADATA.md                            |  11 +-
 web/src/lib/api/schema.ts                          |  11 +-
 75 files changed, 5230 insertions(+), 322 deletions(-)

### c9581536 — Merge branch 'main' into metadata

- Author: alneb
- Date: 2026-12-12

### 191d9e0b — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 138 ++++++++++++++++++++++++++++++++++++++++++++------------
 1 file changed, 110 insertions(+), 28 deletions(-)

### 87a86624 — feat: gaps + debt batch 1 [G-218, G-138, G-066, G-065, G-216, G-217, G-212 part, G-221, G-115]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-client-core/src/connect.rs      |  28 +---
 crates/chorus-client-core/src/details.rs      |  20 ++-
 crates/chorus-client-core/src/lib.rs          |   5 +-
 crates/chorus-client-core/src/library.rs      |  14 +-
 crates/chorus-client-core/src/lyrics.rs       |  31 ++++
 crates/chorus-client-core/src/mirror.rs       | 161 +++++++++++--------
 crates/chorus-client-core/src/queue_sync.rs   |   4 -
 crates/chorus-client-core/src/reads.rs        |   4 +-
 crates/chorus-client-core/src/sleep.rs        | 134 ++++++++++++++++
 crates/chorus-client-core/src/sync.rs         |   4 +-
 crates/chorus-client-core/src/upkeep.rs       |  74 +++++++++
 crates/chorus-client-core/tests/it/connect.rs |  26 +++-
 crates/chorus-client-core/tests/it/sync.rs    |  17 +-
 crates/chorus-providers/src/import/maloja.rs  |  30 +++-
 crates/chorus-server/src/main.rs              |  32 ++--
 crates/chorus-services/src/scanner.rs         |   6 +-
 crates/chorus-store/src/catalog.rs            |   6 +-
 crates/chorus-store/src/jobs.rs               |   2 +-
 crates/chorus-store/src/library.rs            |  10 +-
 crates/chorus-store/src/links.rs              |  16 +-
 crates/chorus-store/src/scrobble.rs           |   2 +-
 crates/chorus-store/src/sink.rs               |  12 --
 crates/chorus-subsonic/src/lib.rs             |  19 ++-
 crates/chorus-subsonic/src/payload.rs         |   2 +-
 crates/chorus-subsonic/src/scans.rs           |  39 +++++
 crates/chorus-subsonic/tests/it/http.rs       |  37 ++++-
 crates/chorus-tui/src/action.rs               |   4 +
 crates/chorus-tui/src/app.rs                  | 213 ++++++++++++++++++++++++--
 crates/chorus-tui/src/deleted.rs              |  31 ++++
 crates/chorus-tui/src/event.rs                |   6 +
 crates/chorus-tui/src/hit.rs                  |   2 +
 crates/chorus-tui/src/lib.rs                  |   4 +-
 crates/chorus-tui/src/page.rs                 |  18 +++
 crates/chorus-tui/src/run.rs                  |   2 +-
 crates/chorus-tui/src/services.rs             | 122 ++++++++++++---
 crates/chorus-tui/src/tree.rs                 |  11 --
 crates/chorus-tui/src/ui/mod.rs               |  12 +-
 crates/chorus-tui/src/ui/overlay.rs           |  19 +++
 crates/chorus-tui/src/ui/views.rs             | 136 +++++++++++-----
 crates/chorus-tui/tests/render.rs             |  81 ++++++++++
 docs/GAPS.md                                  |  34 ++--
 docs/design/CAPABILITIES.md                   |   8 +-
 docs/design/CLIENT-CORE.md                    |   6 +-
 docs/design/LYRICS.md                         |  10 +-
 docs/design/SINKS-IMPORTS.md                  |   4 +-
 docs/design/STORE.md                          |   4 +-
 docs/design/SUBSONIC.md                       |   3 +
 docs/design/TUI.md                            |  30 +++-
 docs/research/18-feature-inventory.md         |   8 +-
 49 files changed, 1205 insertions(+), 298 deletions(-)

### 25882ff2 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 127 ++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 123 insertions(+), 4 deletions(-)

### ce7f6f55 — feat(discovery): hits play, are kept and go in playlist files; skips in the player [G-165, G-166, G-178, G-256, G-007 part]

- Author: alneb
- Date: 2026-12-12

 ...a8bf66868a6de7808d067fa57b9cf8c30677ae7e57.json |  12 +
 ...d6508128801fbdd17f3a19c8730ce3a686ec00f750.json |  64 ++++
 ...134773eded01dbbad1fedb6d13501625e2b6e35ec.json} |   4 +-
 ...56c3b9bc17c0379c1b055a7767cfbb9d19b945e04.json} |   4 +-
 ...bece59f3c4bcbed8c1c7a9af7b054571beb54db7d.json} |   4 +-
 ...5d9c89ec0d661f50d6004829057fdf2f736dea812a.json |  21 ++
 ...a269db44404fc12a5745205f02a50a2330bf24546.json} |   4 +-
 ...90985d52a45516a6fd38d825d5331c75af29f47e3a.json |  12 -
 ...ed506284fb1e76de3481c37c0d2a8560cc46ff3e28.json |  26 ++
 ...982cece57248653df9d02c63b94ab3a8cdd5f41096.json |  12 +
 ...67cdcbe26b5c2674c8818588fd75fbcb04cb8e99f.json} |   4 +-
 ...2de51832d735b9f162f34cfc55f41c84ddbd4380ed.json |  38 +++
 ...f85cd4023eb3e08cd10d53f1c2e4ba55cdfdf99f8.json} |   6 +-
 ...a8aade1f3cf958017b7061a16d2eec488dc5b4e59.json} |  34 +-
 ...99959fc389b2b52854a84d8e2e4732f14117fabb06.json |  26 ++
 ...dcfd5e588f45b8dfce15fbb68462204efe76716ca.json} |   4 +-
 ...04eab0eaeaaab4879ff337ef5ce910a89c0146cac6.json |  26 ++
 ...92fd11cec92078133dbf0d8314a1adf2cd9ee178bf.json |  50 +++
 ...94b272eb560e14cd17c40b01866655e2059322da48.json |  57 ----
 ...e72f440cb35d24281024426da405064350a8f9d03.json} |  44 ++-
 ...d8231cd47912e9bcba31eceec4e65b712375a32af.json} |  22 +-
 Cargo.lock                                         |   4 +
 crates/chorus-api/Cargo.toml                       |   1 +
 crates/chorus-api/src/discover.rs                  |  42 ++-
 crates/chorus-api/src/lib.rs                       |   7 +
 crates/chorus-api/src/library.rs                   |  42 ++-
 crates/chorus-api/src/queue.rs                     |  20 +-
 crates/chorus-api/tests/it/copy_pins.rs            |   6 +-
 crates/chorus-api/tests/it/discover.rs             |  96 +++++-
 crates/chorus-auth/Cargo.toml                      |   1 +
 crates/chorus-auth/src/lib.rs                      |  17 +
 crates/chorus-client-core/src/api.rs               |  14 +-
 crates/chorus-client-core/src/discover.rs          |   7 +-
 crates/chorus-client-core/src/library.rs           |  45 ++-
 crates/chorus-client-core/src/player.rs            | 283 ++++++----------
 crates/chorus-client-core/src/player/edits.rs      | 151 +++++++++
 crates/chorus-client-core/src/player/source.rs     |  95 ++++++
 crates/chorus-client-core/src/player/tests.rs      |  51 ++-
 crates/chorus-client-core/src/search.rs            |   3 +-
 crates/chorus-client-core/tests/it/layers.rs       |   6 +-
 crates/chorus-client-core/tests/it/parity.rs       |   1 +
 crates/chorus-client-core/tests/it/support/mod.rs  |  10 +-
 crates/chorus-domain/src/copy_rule.rs              |  24 +-
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-domain/src/queue.rs                  |   7 +
 crates/chorus-domain/src/stream.rs                 |  88 +++++
 crates/chorus-providers/Cargo.toml                 |   3 +
 crates/chorus-providers/src/http.rs                |   2 +-
 crates/chorus-providers/src/stream/bandcamp.rs     |   3 +-
 crates/chorus-providers/src/stream/canned.rs       |  42 ++-
 crates/chorus-providers/src/stream/fetch.rs        | 342 ++++++++++++++++++++
 crates/chorus-providers/src/stream/guard.rs        |   6 +
 crates/chorus-providers/src/stream/mod.rs          |  14 +
 .../chorus-providers/src/stream/resolve_cache.rs   |   7 +
 crates/chorus-providers/src/stream/sidecar.rs      |   3 +-
 crates/chorus-providers/tests/it/main.rs           |   1 +
 crates/chorus-providers/tests/it/stream_fetch.rs   | 187 +++++++++++
 crates/chorus-server/src/main.rs                   |   6 +-
 crates/chorus-services/src/discover/hits.rs        | 181 +++++++++++
 crates/chorus-services/src/discover/mod.rs         |  57 +++-
 crates/chorus-services/src/discover/search.rs      |  28 +-
 crates/chorus-services/src/library.rs              |  51 ++-
 crates/chorus-services/src/model.rs                |   4 +-
 crates/chorus-services/src/playback.rs             | 139 ++++++--
 crates/chorus-services/src/playlist_files/jspf.rs  |   6 +-
 crates/chorus-services/src/playlist_files/m3u8.rs  |  27 +-
 crates/chorus-services/src/playlist_files/mod.rs   |   4 +
 crates/chorus-services/src/playlist_files/sync.rs  |  73 +++--
 crates/chorus-services/src/playlist_files/xspf.rs  |   9 +-
 crates/chorus-services/src/transcode.rs            | 119 ++++++-
 crates/chorus-store/migrations/0001_schema.sql     |  20 +-
 crates/chorus-store/src/browse.rs                  |  99 ++++--
 crates/chorus-store/src/catalog.rs                 |  54 ++--
 crates/chorus-store/src/identify.rs                |  90 ++++--
 crates/chorus-store/src/lib.rs                     |   6 +-
 crates/chorus-store/src/library.rs                 | 140 ++++----
 crates/chorus-store/src/playlist_mirror.rs         |  15 +-
 crates/chorus-store/src/queue.rs                   |   7 +-
 crates/chorus-store/src/remote.rs                  | 355 +++++++++++++++++++++
 crates/chorus-store/src/write.rs                   |   4 +
 crates/chorus-subsonic/src/lib.rs                  |  18 +-
 crates/chorus-subsonic/src/payload.rs              |  38 ++-
 crates/chorus-subsonic/tests/it/http.rs            |   9 +-
 crates/chorus-tui/src/app.rs                       |  84 ++++-
 crates/chorus-tui/src/event.rs                     |  17 +
 crates/chorus-tui/src/services.rs                  |  30 +-
 crates/chorus-tui/src/ui/mod.rs                    |   8 +-
 crates/chorus-tui/src/ui/views.rs                  |   2 +-
 crates/chorus-tui/tests/render.rs                  |   8 +
 crates/chorus-wire/src/discover.rs                 |  29 +-
 crates/chorus-wire/src/library.rs                  |  29 ++
 docs/DEBT.md                                       | 144 +++++----
 docs/GAPS.md                                       |  22 +-
 docs/api/openapi.json                              | 220 ++++++++++++-
 docs/debt-baseline.json                            |   2 +-
 docs/design/API-LIBRARY-MODEL.md                   |   4 +-
 docs/design/CAPABILITIES.md                        |   3 +
 docs/design/CLIENT-CORE.md                         |   3 +
 docs/design/DISCOVERY.md                           |  47 ++-
 docs/design/TUI.md                                 |   5 +-
 web/src/lib/api/schema.ts                          | 158 ++++++++-
 101 files changed, 3776 insertions(+), 704 deletions(-)

### 3e5d8a9b — feat(store): claims per source and consensus on commit [G-302, MD1.4 part]

- Author: alneb
- Date: 2026-12-12

 ...e29281bd1d17d8720a8bb9fc7cedc9ec9ca0477435.json |  12 +
 ...5b1480ed6eca6b99b8553a732e58ea857c4393e6c1.json |  12 +
 ...acc8dd505341d7cff4463c7c83c20a4555426b6a25.json |  21 +
 ...e852740bf6d723bd575c8c0944bfd9bcd8001304ef.json |  12 +
 ...383bb377b408baacefcf09ecb0f153332b8a747e3f.json |  21 +
 ...f900efb1644ea66b76f034dacd3f5b0e3aeec30dfb.json |  40 ++
 crates/chorus-domain/src/curation.rs               |   2 +
 crates/chorus-metadata/src/consensus.rs            |  26 +-
 crates/chorus-store/migrations/0001_schema.sql     | 118 +++-
 crates/chorus-store/src/claim.rs                   | 635 +++++++++++++++++++++
 crates/chorus-store/src/edit.rs                    |  11 +
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/library.rs                 |  20 +-
 crates/chorus-store/src/merge.rs                   |  30 +-
 crates/chorus-store/src/write.rs                   |  15 +-
 15 files changed, 969 insertions(+), 8 deletions(-)

### 40e562e6 — docs: history

- Author: alneb
- Date: 2026-12-12

 docs/HISTORY.md | 45 ++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 40 insertions(+), 5 deletions(-)

### e41965eb — feat(discovery): SponsorBlock skips, server half, in chorus-providers::stream [G-256]

- Author: alneb
- Date: 2026-12-12

 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/skip.rs                   | 114 ++++++++++++
 crates/chorus-providers/src/stream/bandcamp.rs     |   1 +
 crates/chorus-providers/src/stream/guard.rs        |  94 +++++++++-
 crates/chorus-providers/src/stream/mod.rs          |   4 +
 .../chorus-providers/src/stream/resolve_cache.rs   |   1 +
 crates/chorus-providers/src/stream/sidecar.rs      |   1 +
 crates/chorus-providers/src/stream/skips.rs        |  29 +++
 crates/chorus-providers/src/stream/sponsorblock.rs | 197 +++++++++++++++++++++
 crates/chorus-server/src/discover.rs               |  48 ++++-
 docs/CREDITS.md                                    |   2 +
 docs/DEBT.md                                       |   6 +-
 docs/GAPS.md                                       |   9 +-
 docs/debt-baseline.json                            |   2 +-
 docs/design/DISCOVERY.md                           |  12 +-
 15 files changed, 505 insertions(+), 16 deletions(-)

### 0fe02621 — feat(metadata): one fixture for every normal form, the Python ports checked in the docs gate [G-301, MD1.3]

- Author: alneb
- Date: 2026-12-11

 .github/workflows/ci.yml                           |   3 +
 .../tests/fixtures/normal-forms.jsonl              | 326 +++++++++++++++++++++
 crates/chorus-metadata/tests/it/main.rs            |   2 +
 crates/chorus-metadata/tests/it/normal_forms.rs    |  74 +++++
 docs/scripts/gate.sh                               |   3 +
 docs/scripts/identity-report.py                    | 161 +++++-----
 docs/scripts/listen-merge.py                       |   9 +-
 docs/scripts/normal.py                             | 180 ++++++++++++
 8 files changed, 677 insertions(+), 81 deletions(-)

### 7796a13c — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 259 ++++++++++++++++++++++++++++++++------------------------
 1 file changed, 150 insertions(+), 109 deletions(-)

### 6f50d26a — feat(metadata): the chorus-metadata crate, rules only [G-300, MD1.2]

- Author: alneb
- Date: 2026-12-11

 Cargo.lock                                 |  12 ++
 Cargo.toml                                 |   2 +
 crates/chorus-domain/src/lib.rs            |   2 +
 crates/chorus-domain/src/source.rs         | 296 +++++++++++++++++++++++++++++
 crates/chorus-metadata/Cargo.toml          |  22 +++
 crates/chorus-metadata/src/aliases.rs      | 139 ++++++++++++++
 crates/chorus-metadata/src/consensus.rs    | 242 +++++++++++++++++++++++
 crates/chorus-metadata/src/lib.rs          |  25 +++
 crates/chorus-metadata/src/lookup.rs       |  68 +++++++
 crates/chorus-metadata/src/model.rs        | 273 ++++++++++++++++++++++++++
 crates/chorus-metadata/src/normal.rs       |  94 +++++++++
 crates/chorus-metadata/src/rules/length.rs | 111 +++++++++++
 crates/chorus-metadata/src/rules/mod.rs    | 214 +++++++++++++++++++++
 crates/chorus-metadata/tests/it/layers.rs  |  69 +++++++
 crates/chorus-metadata/tests/it/main.rs    |   7 +
 crates/chorus-store/Cargo.toml             |   2 +
 crates/chorus-store/src/identify.rs        |  10 +-
 docs/ARCHITECTURE.md                       |   4 +-
 docs/DEBT.md                               |   9 +-
 docs/GAPS.md                               |   9 +-
 docs/debt-baseline.json                    |   2 +-
 docs/design/METADATA.md                    |   3 +-
 22 files changed, 1599 insertions(+), 16 deletions(-)

### 877cbeac — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 91 ++++++++++++++++++++++++++++++++++++++++-----------------
 1 file changed, 65 insertions(+), 26 deletions(-)

### 7e019808 — feat(discovery): the owner's three answers, soundtrack wrappers, the metadata ports [G-170]

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/stream_evidence.rs        | 149 ++++++
 crates/chorus-domain/src/stream_match/aliases.rs   | 113 +++++
 .../src/{stream_match.rs => stream_match/mod.rs}   | 502 ++++++---------------
 crates/chorus-domain/src/stream_match/pick.rs      |  94 ++++
 crates/chorus-domain/src/stream_match/tests.rs     | 368 +++++++++++++++
 crates/chorus-providers/examples/search_eval.rs    | 127 +++++-
 docs/DEBT.md                                       |   6 +-
 docs/GAPS.md                                       |   3 +-
 docs/REFACTOR-discovery-speed.md                   |  14 +
 docs/debt-baseline.json                            |   2 +-
 docs/design/DISCOVERY.md                           |  93 +++-
 docs/research/19-stream-speed.md                   |  47 +-
 13 files changed, 1129 insertions(+), 390 deletions(-)

### 392a2647 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 396 ++++++++++++++++++++++++++++++++++++++++++--------------
 1 file changed, 296 insertions(+), 100 deletions(-)

### 9584a713 — merge: catalogue into metadata (MD1.1, owner session 016)

- Author: alneb
- Date: 2026-12-11

### 07f7a5f1 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 171 ++++++++++++++++++++++++++++++++------------------------
 1 file changed, 99 insertions(+), 72 deletions(-)

### 2bd1abc4 — docs(metadata): owner's answers to METADATA.md §17 — two crates (rules + sources), catalogue reader in MD1, C-day after both merges, all claims stored, values-only offline, badges, MB auto-link when sure, band members only via MB membership (others to review); Q14 open

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md            |  2 +-
 docs/design/METADATA.md | 31 ++++++++++++++++++++++++++++---
 2 files changed, 29 insertions(+), 4 deletions(-)

### b47bbd04 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 199 ++++++++++++++++++++++++++++++++++++--------------------
 1 file changed, 128 insertions(+), 71 deletions(-)

### 42304105 — feat(tui): play a mix, listen imports, library filter and sort [G-259, G-158, G-226, G-118 part]

- Author: alneb
- Date: 2026-12-11

 ...4c693855777365cad6d4f86031cf162d75e1d3d59.json} |  24 +-
 crates/chorus-api/src/catalog.rs                   |   1 +
 crates/chorus-client-core/src/arrange.rs           | 258 +++++++++++++++++++++
 crates/chorus-client-core/src/explore.rs           |   1 +
 crates/chorus-client-core/src/imports.rs           | 237 +++++++++++++++++++
 crates/chorus-client-core/src/lib.rs               |   2 +
 crates/chorus-client-core/src/library.rs           |   6 +
 crates/chorus-client-core/src/playing.rs           |  23 ++
 crates/chorus-client-core/src/search.rs            |   2 +
 crates/chorus-client-core/src/writes.rs            |   3 +-
 crates/chorus-domain/src/queue.rs                  |   3 +
 crates/chorus-store/src/catalog.rs                 |   5 +-
 crates/chorus-tui/src/accounts.rs                  |  18 +-
 crates/chorus-tui/src/action.rs                    |  30 ++-
 crates/chorus-tui/src/app.rs                       | 163 +++++++++++--
 crates/chorus-tui/src/event.rs                     |   4 +
 crates/chorus-tui/src/imports.rs                   | 108 +++++++++
 crates/chorus-tui/src/lib.rs                       |   3 +-
 crates/chorus-tui/src/services.rs                  |  62 ++++-
 crates/chorus-tui/src/tree.rs                      |  23 +-
 crates/chorus-tui/src/ui/mod.rs                    |  90 ++++---
 crates/chorus-tui/src/ui/overlay.rs                |  93 +++++++-
 crates/chorus-tui/src/ui/views.rs                  | 167 +++++++------
 crates/chorus-tui/tests/render.rs                  |  66 ++++++
 crates/chorus-wire/src/catalog.rs                  |   4 +
 docs/GAPS.md                                       |  14 +-
 docs/api/openapi.json                              |  37 +++
 docs/design/CAPABILITIES.md                        |  12 +-
 docs/design/CLIENT-CORE.md                         |   7 +-
 docs/design/TUI.md                                 |  16 +-
 web/src/lib/api/schema.ts                          |   5 +
 31 files changed, 1310 insertions(+), 177 deletions(-)

### 93e5c767 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 1036 ++++++++++++++++++++++++++++++++++++++++++++-----------
 1 file changed, 841 insertions(+), 195 deletions(-)

### 60d91207 — Merge main into discovery (68 commits: G-215 scrobble accounts popup, G-244, G-246 random mixes, TUI song page, measurement scripts)

- Author: alneb
- Date: 2026-12-11

### 22708375 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 32 +++++++++++++++++++++++++++-----
 1 file changed, 27 insertions(+), 5 deletions(-)

### ce035fca — docs(metadata): MD0 — design/METADATA.md: metadata as the brain every inflow passes through; inventory of normalisers, parsers, judges and source vocabularies on main, catalogue and discovery; chorus-metadata crate, per-field claims and consensus, one judge with a policy per purpose, the general lookup API, the two-way discovery contract, facade-first/move-last order, MD1–MD8 steps, prior art, 14 owner questions; G-300–G-308 registered, G-173 re-homed

- Author: alneb
- Date: 2026-12-11

 docs/CREDITS.md         |   2 +
 docs/GAPS.md            |  29 +-
 docs/INDEX.md           |   2 +
 docs/ROADMAP.md         |  17 +
 docs/design/METADATA.md | 866 ++++++++++++++++++++++++++++++++++++++++++++++++
 5 files changed, 907 insertions(+), 9 deletions(-)

### 35d85327 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 48 ++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 44 insertions(+), 4 deletions(-)

### f4a930f6 — feat: random mixes [G-246] — getRandomSongs and GET /api/library/random-tracks pick by the user's shuffler (shuffle::mix over Store::mix_candidates; the taste SQL shared with the queue's facts via taste_columns!/taste_at); genre is a clear error until G-057 (owner); the seed is answered and repeats a mix; client-core random_tracks (online-only); TUI/client play-a-mix registered as G-259

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/lib.rs                 |   1 +
 crates/chorus-api/src/library.rs             |  42 +++++++-
 crates/chorus-api/tests/it/library.rs        |  21 ++++
 crates/chorus-client-core/src/api.rs         |   9 +-
 crates/chorus-client-core/tests/it/layers.rs |   1 +
 crates/chorus-client-core/tests/it/parity.rs |   1 +
 crates/chorus-domain/src/shuffle.rs          |  34 ++++++
 crates/chorus-services/src/library.rs        |  44 +++++++-
 crates/chorus-services/src/model.rs          |   2 +-
 crates/chorus-store/src/lib.rs               |   2 +-
 crates/chorus-store/src/queue.rs             | 153 ++++++++++++++++++++++-----
 crates/chorus-subsonic/src/lib.rs            |  38 ++++++-
 crates/chorus-subsonic/tests/it/http.rs      |  20 ++++
 crates/chorus-wire/src/library.rs            |  11 ++
 docs/GAPS.md                                 |  13 +--
 docs/api/openapi.json                        | 106 +++++++++++++++++++
 docs/design/API.md                           |   2 +
 docs/design/CAPABILITIES.md                  |   1 +
 docs/design/CLIENT-CORE.md                   |   2 +
 docs/design/SHUFFLE.md                       |  23 ++++
 docs/design/SUBSONIC.md                      |   2 +
 docs/research/18-feature-inventory.md        |   2 +-
 web/src/lib/api/schema.ts                    |  67 ++++++++++++
 23 files changed, 557 insertions(+), 40 deletions(-)

### 224379cd — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 32 ++++++++++++++++++++++++++++----
 1 file changed, 28 insertions(+), 4 deletions(-)

### d1cb5014 — feat(subsonic): getAlbumList, search2 and search, the non-ID3 forms [G-244] — same reads as the ID3 handlers, albums as directories (isDir, parent = album artist); search (1.0) lists songs from any or artist+album+title; Method::kind() is the one exhaustive method list (access and lists_media derive from it), list methods nested in Listing

- Author: alneb
- Date: 2026-12-11

 crates/chorus-subsonic/src/lib.rs       | 213 ++++++++++++++++++++------------
 crates/chorus-subsonic/src/payload.rs   |  83 +++++++++++++
 crates/chorus-subsonic/tests/it/http.rs |  35 ++++++
 docs/GAPS.md                            |   8 +-
 docs/design/CAPABILITIES.md             |   5 +-
 docs/design/SUBSONIC.md                 |   2 +
 docs/research/18-feature-inventory.md   |   7 +-
 7 files changed, 267 insertions(+), 86 deletions(-)

### 52e52a2e — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 48 +++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 43 insertions(+), 5 deletions(-)

### 121b4cda — feat(tui): scrobble accounts popup [G-215] — Settings row opens it; Enter toggles or connects, r retries, x twice removes; ListenBrainz token box (masked, bracketed paste), Last.fm link with typed NotApproved (client-core finish_lastfm); format::plural shared; test_only_pub_fns 28 → 24

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/account_settings.rs |  87 +++++++++++-
 crates/chorus-client-core/src/format.rs           |  12 ++
 crates/chorus-tui/src/accounts.rs                 | 158 ++++++++++++++++++++++
 crates/chorus-tui/src/action.rs                   |  13 +-
 crates/chorus-tui/src/app.rs                      | 132 ++++++++++++++++--
 crates/chorus-tui/src/event.rs                    |   7 +-
 crates/chorus-tui/src/lib.rs                      |   4 +-
 crates/chorus-tui/src/main.rs                     |   6 +
 crates/chorus-tui/src/run.rs                      |   5 +-
 crates/chorus-tui/src/services.rs                 |  90 ++++++++++--
 crates/chorus-tui/src/ui/mod.rs                   |  17 ++-
 crates/chorus-tui/src/ui/overlay.rs               |  88 +++++++++++-
 crates/chorus-tui/src/ui/views.rs                 |  36 ++---
 crates/chorus-tui/tests/render.rs                 | 107 ++++++++++++++-
 docs/DEBT.md                                      |  40 +++---
 docs/GAPS.md                                      |   8 +-
 docs/debt-baseline.json                           |   2 +-
 docs/design/CAPABILITIES.md                       |  11 +-
 docs/design/TUI.md                                |  12 +-
 19 files changed, 749 insertions(+), 86 deletions(-)

### e798931f — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 33 +++++++++++++++++++++++++++++----
 1 file changed, 29 insertions(+), 4 deletions(-)

### 043bc637 — feat(eval): search_eval profiles (stream/own), alias book, video-sourced labels, sure-and-right; docs: owner feedback on the misses recorded (research/19, DISCOVERY §10, REFACTOR-discovery-speed, G-170)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-providers/examples/search_eval.rs | 97 +++++++++++++++++++++----
 docs/GAPS.md                                    |  3 +-
 docs/REFACTOR-discovery-speed.md                | 14 ++++
 docs/design/DISCOVERY.md                        | 12 +++
 docs/research/19-stream-speed.md                | 40 ++++++++++
 docs/scripts/search-eval-aliases.py             | 22 +++---
 6 files changed, 161 insertions(+), 27 deletions(-)

### ac6f4a43 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 34 +++++++++++++++++++++++++++++-----
 1 file changed, 29 insertions(+), 5 deletions(-)

### 6da38cb7 — feat(tui): About sections on artist and album pages (client-core's about facts, built but never drawn) [G-258]; one fact_line for every page

- Author: alneb
- Date: 2026-12-11

 crates/chorus-tui/src/page.rs     | 26 +++++++++++++++++++-
 crates/chorus-tui/src/ui/views.rs | 52 +++++++++++++++++++--------------------
 crates/chorus-tui/tests/render.rs |  2 ++
 docs/COMPLEXITY.md                |  4 +--
 docs/design/TUI.md                |  2 +-
 5 files changed, 55 insertions(+), 31 deletions(-)

### 7b68e48b — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 30 ++++++++++++++++++++++++++----
 1 file changed, 26 insertions(+), 4 deletions(-)

### d40a56f5 — feat(domain): stream_match — MatchProfile {Stream, Own} with length tolerance max(3 s, 1 %) / max(6 s, 2.5 %); one Aliases evidence book (same artist / band member, any source); album weak evidence only; tests; eval: nearest-length dump, alias gathering script

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/stream_match.rs        | 364 +++++++++++++++++++-----
 crates/chorus-providers/examples/search_eval.rs |  14 +-
 docs/scripts/search-eval-aliases.py             | 119 ++++++++
 3 files changed, 428 insertions(+), 69 deletions(-)

### be746e31 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 44 +++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 39 insertions(+), 5 deletions(-)

### 8317ffb2 — feat(tui): the song page [G-258] — I opens the selected (else playing) track's facts, credits, editions (Enter opens one) and every copy with its facts, from client-core details::song_page; complexity kept at 42 (song_rows/song_row, Page::selected_album/shown_edition)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-tui/src/action.rs   |  4 ++
 crates/chorus-tui/src/app.rs      | 26 +++++++++--
 crates/chorus-tui/src/page.rs     | 69 +++++++++++++++++++++++++++++
 crates/chorus-tui/src/services.rs |  9 ++++
 crates/chorus-tui/src/ui/views.rs | 33 +++++++++++++-
 crates/chorus-tui/tests/render.rs | 11 ++++-
 docs/COHESION.md                  | 14 +++---
 docs/COMPLEXITY.md                | 26 +++++------
 docs/DEBT.md                      | 91 +++++++++++++++++++--------------------
 docs/DUPLICATES.md                | 11 +++--
 docs/GAPS.md                      |  7 +--
 docs/UNUSED.md                    |  3 +-
 docs/debt-baseline.json           |  4 +-
 docs/design/CAPABILITIES.md       |  4 +-
 docs/design/TUI.md                | 11 +++++
 15 files changed, 237 insertions(+), 86 deletions(-)

### da1beea0 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 52 ++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 48 insertions(+), 4 deletions(-)

### 4b4b7722 — feat(discover): B2 — SoundCloud (its search API via yt-dlp's extractor, DRM/preview rows dropped, HLS resolve via resolve_item) and Bandcamp (native search, album pages and MP3 resolve from data-tralbum, yt-dlp fallback); Bandcamp album/artist refs; canary SoundCloud probe; breaker isolation test; provider_smoke; REFACTOR-discovery-b2

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/stream.rs                 |  79 +++-
 crates/chorus-providers/examples/provider_smoke.rs |  92 ++++
 crates/chorus-providers/src/extract/protocol.rs    |  44 +-
 .../chorus-providers/src/extract/update/canary.rs  |  27 ++
 crates/chorus-providers/src/stream/bandcamp.rs     | 463 +++++++++++++++++++++
 crates/chorus-providers/src/stream/innertube.rs    |   5 +-
 crates/chorus-providers/src/stream/mod.rs          |   9 +-
 crates/chorus-providers/src/stream/soundcloud.rs   |  79 ++++
 crates/chorus-providers/src/stream/ytmusic.rs      |   8 +-
 .../tests/data/bandcamp/album.html                 |   3 +
 .../tests/data/bandcamp/search.json                |   7 +
 .../tests/data/bandcamp/track.html                 |   3 +
 crates/chorus-server/src/discover.rs               |  15 +-
 crates/chorus-services/src/discover/search.rs      |  25 ++
 docs/CREDITS.md                                    |   2 +
 docs/GAPS.md                                       |   5 +-
 docs/INDEX.md                                      |   1 +
 docs/REFACTOR-discovery-b2.md                      |  78 ++++
 docs/design/DISCOVERY.md                           |  12 +-
 extract/src/chorus_extract/handlers.py             |  79 ++++
 extract/src/chorus_extract/items.py                |  50 ++-
 extract/src/chorus_extract/protocol.py             |  44 +-
 extract/tests/test_protocol.py                     |  49 ++-
 23 files changed, 1148 insertions(+), 31 deletions(-)

### fb9d2d8a — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 26 ++++++++++++++++++++++----
 1 file changed, 22 insertions(+), 4 deletions(-)

### 78317e03 — docs(gaps): G-257 — Pano Scrobbler sends no player/service/URL (measured on the owner's 2026-12-11 export)

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)

### 1c28104e — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 73 +++++++++++++++++++++++++++++++++++++--------------------
 1 file changed, 47 insertions(+), 26 deletions(-)

### 7521087b — docs: owner's stream-matching decisions; G-257 listens keep where they were played (ListenBrainz origin_url)

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md                          | 7 ++++---
 docs/research/18-feature-inventory.md | 1 +
 2 files changed, 5 insertions(+), 3 deletions(-)

### e345ffdf — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 39 ++++++++++++++++++++++++++++++++++-----
 1 file changed, 34 insertions(+), 5 deletions(-)

### cfba0bea — feat(discover): the owner's answers — deno first with QuickJS fallback (deno shipped in the image); a fan upload is sure only on the strict match (exact title/artist, length within 3 s) and is marked fan_upload; tests

- Author: alneb
- Date: 2026-12-11

 Dockerfile                                    | 16 ++++-
 crates/chorus-domain/src/stream_match.rs      | 98 +++++++++++++++++++++++++--
 crates/chorus-providers/src/extract/launch.rs |  4 +-
 docs/REFACTOR-discovery-b1.md                 |  2 +-
 docs/research/19-stream-speed.md              | 16 +++++
 extract/src/chorus_extract/options.py         |  7 +-
 6 files changed, 128 insertions(+), 15 deletions(-)

### c34c574c — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 27 +++++++++++++++++++++++----
 1 file changed, 23 insertions(+), 4 deletions(-)

### 46ebc432 — docs: owner decisions (deno + QuickJS fallback, fan uploads with strict matching, catalogue ≥ 1 default, Subsonic chat/avatar won't); G-256 SponsorBlock

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md                          |  7 ++++---
 docs/research/18-feature-inventory.md | 12 +++++++-----
 2 files changed, 11 insertions(+), 8 deletions(-)

### 48e4b838 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 54 ++++++++++++++++++++++++++++++++++++++++++++++++------
 1 file changed, 48 insertions(+), 6 deletions(-)

### e832c751 — feat(subsonic): tokenInfo [G-242] and getUser for the caller's own user [G-250]; main's Rust gate green again (rustfmt 1.100 reformat, details.rs format_push_string, views::settings split under 100 lines, the settings test's shuffle_algorithm default, fetch_recording_lyrics in the client-core sweep and offline plan); G-172 done with the catalogue branch's final numbers

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/lyrics.rs              |  2 +-
 crates/chorus-api/src/settings.rs            |  6 ++-
 crates/chorus-api/tests/it/settings.rs       |  2 +-
 crates/chorus-client-core/src/details.rs     | 13 +++++--
 crates/chorus-client-core/src/lyrics.rs      |  8 ++--
 crates/chorus-client-core/src/playing.rs     |  6 ++-
 crates/chorus-client-core/tests/it/layers.rs |  1 +
 crates/chorus-server/src/lyrics.rs           |  4 +-
 crates/chorus-server/src/main.rs             |  8 ++--
 crates/chorus-store/src/settings.rs          |  4 +-
 crates/chorus-subsonic/src/lib.rs            | 11 +++++-
 crates/chorus-subsonic/src/user.rs           | 56 ++++++++++++++++++++++++++++
 crates/chorus-subsonic/tests/it/http.rs      | 29 ++++++++++++++
 crates/chorus-tui/src/ui/views.rs            | 23 +++++++++---
 docs/GAPS.md                                 | 16 ++++----
 docs/design/CLIENT-CORE.md                   |  1 +
 docs/research/18-feature-inventory.md        |  6 +--
 17 files changed, 160 insertions(+), 36 deletions(-)

### eeb25f68 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 94 +++++++++++++++++++++++++++++++++++++++++++--------------
 1 file changed, 71 insertions(+), 23 deletions(-)

### d0f33b85 — docs(catalogue): final files verified and benched — ≥ 10 5.20 GB, ≥ 1 18.80 GB (47.4M tracks, 2.19M rescued, extras merged), coverage 97.2 / 99.2 %, artist-first text search warm p95 0.73 / 2.4 ms; staging and schema-1 files deleted

- Author: alneb
- Date: 2026-12-11

 docs/INDEX.md                       |  2 +-
 docs/design/CATALOGUE.md            | 39 ++++++++++++++--------------
 docs/research/17-catalogue-tiers.md | 52 +++++++++++++++++++++++++++++++++----
 3 files changed, 67 insertions(+), 26 deletions(-)

### 169cd649 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 1fac4bbb — docs(index): REFACTOR-discovery-speed

- Author: alneb
- Date: 2026-12-11

 docs/INDEX.md | 1 +
 1 file changed, 1 insertion(+)

### 71c3e21d — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 42 ++++++++++++++++++++++++++++++++----------
 1 file changed, 32 insertions(+), 10 deletions(-)

### 61fc8479 — feat(domain): stream_match — the stream matcher (G-170 partial) measured on 500 of the owner's songs: top-1 92.2 %, 99.8 % where YouTube Music has the song, 0 confident-wrong; search_capture/search_eval tools, sample script; DISCOVERY §10 target > 95 %; REFACTOR-discovery-speed

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/stream_match.rs           | 577 +++++++++++++++++++++
 crates/chorus-providers/examples/search_capture.rs | 123 +++++
 crates/chorus-providers/examples/search_eval.rs    | 286 ++++++++++
 crates/chorus-providers/src/extract/protocol.rs    |   6 +-
 crates/chorus-providers/src/stream/mod.rs          |   3 +-
 docs/CREDITS.md                                    |   5 +-
 docs/GAPS.md                                       |   5 +-
 docs/REFACTOR-discovery-speed.md                   |  69 +++
 docs/design/DISCOVERY.md                           |  34 +-
 docs/research/19-stream-speed.md                   |  95 +++-
 docs/scripts/search-eval-sample.py                 |  54 ++
 12 files changed, 1239 insertions(+), 19 deletions(-)

### 971674a3 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 74 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 69 insertions(+), 5 deletions(-)

### 4b7b1d91 — feat(discover): speed — native InnerTube search first (sidecar fallback), URL cache + in-flight dedup, pre-resolve of the top hit, boot warm-up, DNS cache; stream_bench; research/19 (Rust vs Python, wrappers and JS engines measured)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-providers/Cargo.toml                 |   2 +-
 crates/chorus-providers/examples/stream_bench.rs   | 244 +++++++++++++++++++++
 crates/chorus-providers/src/http.rs                |  46 ++++
 crates/chorus-providers/src/stream/guard.rs        |  85 ++++++-
 crates/chorus-providers/src/stream/innertube.rs    |  30 ++-
 .../chorus-providers/src/stream/resolve_cache.rs   | 146 ++++++++++++
 crates/chorus-providers/src/stream/ytmusic.rs      |  27 ++-
 crates/chorus-server/src/discover.rs               |  71 +++++-
 crates/chorus-services/src/discover/mod.rs         |  22 +-
 crates/chorus-services/src/discover/search.rs      |  64 +++++-
 docs/INDEX.md                                      |   2 +
 docs/REFACTOR-discovery-b1.md                      |   2 +-
 docs/research/13-discovery.md                      |  17 ++
 docs/research/19-stream-speed.md                   | 199 +++++++++++++++++
 14 files changed, 934 insertions(+), 23 deletions(-)

### 15504e67 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 28 ++++++++++++++++++++++++----
 1 file changed, 24 insertions(+), 4 deletions(-)

### a6d09cb5 — docs(research): 18 — missing features and API inventory: all 87 OpenSubsonic endpoints vs the dispatcher (26 built, 58 missing, 3 proposed won't), comparable servers; gaps G-242–G-255

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md                          |  34 ++++--
 docs/INDEX.md                         |   1 +
 docs/research/18-feature-inventory.md | 191 ++++++++++++++++++++++++++++++++++
 3 files changed, 216 insertions(+), 10 deletions(-)

### 261d0625 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 27 +++++++++++++++++++++++----
 1 file changed, 23 insertions(+), 4 deletions(-)

### 0494f756 — fix(scripts): debt.py --accept names the metrics it raises; bare --accept only adds new metrics (it had silently raised duplicate_blocks with a new metric)

- Author: alneb
- Date: 2026-12-11

 docs/DEBT.md         |  2 +-
 docs/scripts/debt.py | 26 +++++++++++++++-----------
 2 files changed, 16 insertions(+), 12 deletions(-)

### c8956ed8 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 31 +++++++++++++++++++++++++++----
 1 file changed, 27 insertions(+), 4 deletions(-)

### 88292dfb — refactor(scripts): one report_cli in rustscan for unused/complexity (their copied main() was jscpd clone #77); duplicate_blocks baseline back to 76

- Author: alneb
- Date: 2026-12-11

 docs/DEBT.md               |  6 ++----
 docs/DUPLICATES.md         |  9 +++++----
 docs/debt-baseline.json    |  2 +-
 docs/scripts/complexity.py | 20 +++-----------------
 docs/scripts/rustscan.py   | 19 +++++++++++++++++++
 docs/scripts/unused.py     | 20 +++-----------------
 6 files changed, 33 insertions(+), 43 deletions(-)

### d2ed2c2d — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 33 +++++++++++++++++++++++++++++----
 1 file changed, 29 insertions(+), 4 deletions(-)

### 9674e5ac — feat(scripts): complexity.py [G-241] — cyclomatic complexity per Rust function (lizard's rules) → docs/COMPLEXITY.md; 42 of 3173 over 15, ratcheted

- Author: alneb
- Date: 2026-12-11

 docs/COMPLEXITY.md         | 71 ++++++++++++++++++++++++++++++++++
 docs/CREDITS.md            |  1 +
 docs/DEBT.md               | 93 ++++++++++++++++++++++++++++++++++++++++++--
 docs/GAPS.md               |  7 ++--
 docs/INDEX.md              |  2 +
 docs/debt-baseline.json    |  3 +-
 docs/scripts/complexity.py | 96 ++++++++++++++++++++++++++++++++++++++++++++++
 docs/scripts/debt.py       | 10 ++++-
 8 files changed, 275 insertions(+), 8 deletions(-)

### a88f83b4 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 32 ++++++++++++++++++++++++++++----
 1 file changed, 28 insertions(+), 4 deletions(-)

### f490b314 — feat(scripts): unused.py [G-240] — bare-pub Rust fns nothing names (6) or only tests call (28) → docs/UNUSED.md; both ratcheted in debt.py

- Author: alneb
- Date: 2026-12-11

 docs/DEBT.md            |  67 ++++++++++++++++++++++++-
 docs/GAPS.md            |   7 +--
 docs/INDEX.md           |   2 +
 docs/UNUSED.md          |  58 ++++++++++++++++++++++
 docs/debt-baseline.json |   2 +
 docs/scripts/debt.py    |  16 +++++-
 docs/scripts/unused.py  | 128 ++++++++++++++++++++++++++++++++++++++++++++++++
 7 files changed, 275 insertions(+), 5 deletions(-)

### 5e39954e — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 26 ++++++++++++++++++++++----
 1 file changed, 22 insertions(+), 4 deletions(-)

### d364b243 — feat(scripts): gaps.py --check covers source code — a TODO/FIXME/XXX/HACK comment needs a registered G-id (none today; keeps it at zero)

- Author: alneb
- Date: 2026-12-11

 docs/scripts/gaps.py | 26 ++++++++++++++++++++++++++
 1 file changed, 26 insertions(+)

### 6501b958 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 27 +++++++++++++++++++++++----
 1 file changed, 23 insertions(+), 4 deletions(-)

### 02aba8f5 — ci: run the docs gate stage (gap registry + debt ratchet) as its own job; rustscan.scan_file accepts files outside the repo (the cohesion self-test failed in a clean clone with no target/)

- Author: alneb
- Date: 2026-12-11

 .github/workflows/ci.yml | 18 +++++++++++++++++-
 docs/scripts/rustscan.py |  3 ++-
 2 files changed, 19 insertions(+), 2 deletions(-)

### 66cc8bf0 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 30 ++++++++++++++++++++++++++----
 1 file changed, 26 insertions(+), 4 deletions(-)

### 88bdd1e2 — feat(scripts): gapburn.py [G-239] — the gap registry over time from git (per-version chart, closing commit per gap, open ages) → docs/GAPS-BURNDOWN.md; gaps.py --check requires a done row to name its evidence

- Author: alneb
- Date: 2026-12-11

 docs/GAPS-BURNDOWN.md   | 249 ++++++++++++++++++++++++++++++++++++++++++++++++
 docs/GAPS.md            |  11 ++-
 docs/INDEX.md           |   2 +
 docs/scripts/gapburn.py | 184 +++++++++++++++++++++++++++++++++++
 docs/scripts/gaps.py    |   7 ++
 5 files changed, 448 insertions(+), 5 deletions(-)

### 625828cf — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 30 ++++++++++++++++++++++++++----
 1 file changed, 26 insertions(+), 4 deletions(-)

### 3f3313b9 — feat(scripts): coupling.py [G-238] — change coupling (code-maat's degree, reimplemented) and commits × lines hotspots from git history → docs/COUPLING.md; 32 coupled pairs, 11 across crates

- Author: alneb
- Date: 2026-12-11

 docs/COUPLING.md         |  99 ++++++++++++++++++++++++
 docs/CREDITS.md          |   2 +
 docs/GAPS.md             |   7 +-
 docs/INDEX.md            |   2 +
 docs/scripts/coupling.py | 195 +++++++++++++++++++++++++++++++++++++++++++++++
 5 files changed, 302 insertions(+), 3 deletions(-)

### 4f67c414 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 36 ++++++++++++++++++++++++++++++++----
 1 file changed, 32 insertions(+), 4 deletions(-)

### 6ab6df92 — feat(scripts): duplicates.py [G-237] — jscpd 5.4.3 pinned in docs/scripts/jscpd; generated files (by header) and migrations skipped; 76 production clones ratcheted in debt.py (duplicate_blocks), both places in docs/DUPLICATES.md; the docs gate installs jscpd when missing

- Author: alneb
- Date: 2026-12-11

 docs/CREDITS.md                      |   3 +
 docs/DEBT.md                         | 125 ++++++++++++++++++++++
 docs/DUPLICATES.md                   | 159 ++++++++++++++++++++++++++++
 docs/GAPS.md                         |   7 +-
 docs/INDEX.md                        |   2 +
 docs/debt-baseline.json              |   1 +
 docs/scripts/debt.py                 |  12 ++-
 docs/scripts/duplicates.py           | 195 +++++++++++++++++++++++++++++++++++
 docs/scripts/gate.sh                 |   1 +
 docs/scripts/jscpd/package-lock.json | 164 +++++++++++++++++++++++++++++
 docs/scripts/jscpd/package.json      |   9 ++
 11 files changed, 674 insertions(+), 4 deletions(-)

### 3dea6e57 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 71 ++++++++++++++++++++++++++++++++++++++++-----------------
 1 file changed, 50 insertions(+), 21 deletions(-)

### b7dd4c1f — feat(scripts): cohesion.py [G-236] — function groups per file (shared calls, self fields, file types, SQL tables; LCOM4 components + Louvain communities tested against a shuffled null model); 9 split candidates, ratcheted in debt.py and gated by a self-test; docs/COHESION.md; LISTEN-MERGE's stale TODO fixed; session 015 log

- Author: alneb
- Date: 2026-12-11

 docs/COHESION.md            | 130 ++++++++++++++
 docs/CREDITS.md             |   3 +
 docs/DEBT.md                |  33 ++--
 docs/GAPS.md                |   7 +-
 docs/INDEX.md               |   8 +-
 docs/debt-baseline.json     |   1 +
 docs/design/LISTEN-MERGE.md |   2 +-
 docs/scripts/cohesion.py    | 400 ++++++++++++++++++++++++++++++++++++++++++++
 docs/scripts/debt.py        |  13 +-
 docs/scripts/gate.sh        |   1 +
 10 files changed, 582 insertions(+), 16 deletions(-)

### ca1fd530 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 133 +++++++++++++++++++++++++++++++++++++++++++++++++-------
 1 file changed, 118 insertions(+), 15 deletions(-)

### 8cdcd64b — docs(research/17): schema 2 measured — ≥ 10 3.65 GB (−14 %), ≥ 1 13.24 GB with 2.19M rescued tracks; the rescue's extras round

- Author: alneb
- Date: 2026-12-11

 docs/research/17-catalogue-tiers.md | 23 ++++++++++++++++++++++-
 1 file changed, 22 insertions(+), 1 deletion(-)

### c6bd7d56 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 62 +++++++++++++++++++++++++++++++++++++++------------------
 1 file changed, 43 insertions(+), 19 deletions(-)

### 646b3898 — refactor(scripts): rustscan.py, the Rust scan shared by the measurement scripts; bodies end at their closing brace (a small lexer skips strings, chars, comments), line spans, file items; a #[cfg(test)] on one fn now marks it test

- Author: alneb
- Date: 2026-12-11

 docs/LAYERS.md           |   2 +-
 docs/scripts/layers.py   |  88 +-----------------
 docs/scripts/rustscan.py | 232 +++++++++++++++++++++++++++++++++++++++++++++++
 3 files changed, 238 insertions(+), 84 deletions(-)

### 02314ec9 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 34 +++++++++++++++++++++++++++++++---
 1 file changed, 31 insertions(+), 3 deletions(-)

### 9349e7ab — wip(discover speed): native YouTube Music search client (stream::innertube: the InnerTube search POST from Rust, rows parsed by shape, gzip), play counts carried as a popularity hint (sidecar + native), recorded fixtures (session 014)

- Author: alneb
- Date: 2026-12-11

 Cargo.lock                                         |  34 ++
 crates/chorus-providers/Cargo.toml                 |   2 +-
 crates/chorus-providers/src/extract/protocol.rs    |   3 +
 crates/chorus-providers/src/stream/canned.rs       |   1 +
 crates/chorus-providers/src/stream/innertube.rs    | 387 +++++++++++++++++++++
 crates/chorus-providers/src/stream/mod.rs          |   5 +
 .../tests/data/innertube/albums.json               |   1 +
 .../tests/data/innertube/artists.json              |   1 +
 .../tests/data/innertube/songs.json                |   1 +
 crates/chorus-services/src/discover/search.rs      |   1 +
 extract/src/chorus_extract/items.py                |  17 +-
 11 files changed, 451 insertions(+), 2 deletions(-)

### c7f6d34a — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 101 +++++++++++++++++++++++++++++++++++++++++++++++---------
 1 file changed, 86 insertions(+), 15 deletions(-)

### dab2d5a7 — feat(discover): the owner's answers to B1 — extractor update state in the database (extractor_env, extractor_hold, extractor_step behind a StateStore port; chorusd extract works without a server; update.json gone); RecordingVersion gains Cover and Unknown; extractor alerts (new: broken) for every user; the image ships qjs, python3, bwrap, uv and a hash-pinned baseline extractor env (session 014)

- Author: alneb
- Date: 2026-12-11

 .dockerignore                                      |   8 +-
 ...0571d5afc7f461404b35b48e1cc79cada96053d236.json |  12 +
 ...70f11331fa0e936105d0a51f9ece09796f34238262.json |  12 +
 ...2e584c68c23dd506f594684bf55340687312b4a5b7.json |  74 ++++++
 ...adcfc48da330645e56bd778f6f82b849917fb5322d.json |  12 +
 ...a5aa542f0d27b6f4b74e2bf92105f45d8dce4a120d.json |  12 +
 ...d387f23d59374b628590f4d5f1cab054ba6eb599f9.json |  12 +
 ...5ad10b1a230bd985c3b776182d345216156a25faf4.json |  12 +
 ...00854138d267082324d72e2578132464fc548e86ad.json | 110 +++++++++
 ...7bbd5e2b0b271e608b75549b1eff0337804ecf89a3.json |  62 +++++
 ...57e954744cabec06e7a17406eb90c7a76e992dd218.json |  12 +
 Dockerfile                                         |  27 ++-
 crates/chorus-api/src/alerts.rs                    |   9 +-
 crates/chorus-api/src/discover.rs                  |  81 ++++---
 crates/chorus-client-core/src/discover.rs          |   3 +-
 crates/chorus-domain/src/stream.rs                 |  18 ++
 crates/chorus-domain/src/title.rs                  |  12 +
 .../chorus-providers/src/extract/update/layout.rs  |  83 +------
 crates/chorus-providers/src/extract/update/mod.rs  | 122 +++++++---
 .../chorus-providers/src/extract/update/state.rs   | 129 ++++++++++
 crates/chorus-providers/src/stream/mod.rs          |  10 +-
 crates/chorus-providers/tests/it/extract_update.rs |  26 +-
 crates/chorus-server/src/discover.rs               |  37 ++-
 crates/chorus-server/src/main.rs                   |   4 +-
 .../src/discover/extractor_state.rs                | 139 +++++++++++
 crates/chorus-services/src/discover/mod.rs         |   3 +
 crates/chorus-store/migrations/0001_schema.sql     |  40 +++-
 crates/chorus-store/src/extractor.rs               | 264 +++++++++++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-wire/src/alerts.rs                   |  11 +-
 docs/GAPS.md                                       |   2 +-
 docs/REFACTOR-discovery-b1.md                      |  38 ++-
 docs/api/openapi.json                              |   9 +-
 docs/design/DISCOVERY.md                           |  13 +-
 34 files changed, 1212 insertions(+), 208 deletions(-)

### 28641cfd — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 27 +++++++++++++++++++++++----
 1 file changed, 23 insertions(+), 4 deletions(-)

### 50a24527 — feat(scripts): layers.py: receivers named api are Api (the syncer, outbox, player paths); TUI reach 31 certain / 51 upper of 151

- Author: alneb
- Date: 2026-12-11

 docs/LAYERS.md         | 42 +++++++++++++++++++++---------------------
 docs/scripts/layers.py |  2 +-
 2 files changed, 22 insertions(+), 22 deletions(-)

### 0f72c713 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 27 +++++++++++++++++++++++----
 1 file changed, 23 insertions(+), 4 deletions(-)

### 48d4297f — feat(scripts): layers.py resolves calls by impl type, module path and known receivers (.api(), .reads()); TUI reach 12 certain / 51 upper of 151 ops; client-core fns reached 136 certain / 250 upper of 365

- Author: alneb
- Date: 2026-12-11

 docs/LAYERS.md         | 236 ++++++++++++++++++++++++-------------------------
 docs/scripts/layers.py | 103 +++++++++++++++------
 2 files changed, 195 insertions(+), 144 deletions(-)

### 1c2a816c — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 36 +++++++++++++++++++++++++++++++-----
 1 file changed, 31 insertions(+), 5 deletions(-)

### 33ba0e3e — feat(client-core): details — facts about songs, editions, artists and copies (credits with sources, ids, provenance, file, dates); song_page; album/artist pages carry their facts; UnixMs::date/iso8601 shared with Subsonic; docs/scripts/layers.py measures API → client-core → TUI/web reach (owner, session 014)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/details.rs | 320 +++++++++++++++++++++++++++++++
 crates/chorus-client-core/src/explore.rs |  17 +-
 crates/chorus-client-core/src/lib.rs     |   1 +
 crates/chorus-domain/src/time.rs         |  45 +++++
 crates/chorus-subsonic/src/payload.rs    |  18 +-
 crates/chorus-tui/src/page.rs            |   1 +
 docs/LAYERS.md                           | 175 +++++++++++++++++
 docs/scripts/layers.py                   | 279 +++++++++++++++++++++++++++
 8 files changed, 839 insertions(+), 17 deletions(-)

### db8c4e04 — docs(research/17): the extras measured; the library songs ≥ 1 missed and why; the rescue as built (68 of 805 parts by footer stats, 2,185,573 tracks); sections for schema 2 and fast search

- Author: alneb
- Date: 2026-12-11

 docs/research/17-catalogue-tiers.md | 97 ++++++++++++++++++++++++++++++++-----
 1 file changed, 85 insertions(+), 12 deletions(-)

### d11aa5b3 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 29 ++++++++++++++++++++++++-----
 1 file changed, 24 insertions(+), 5 deletions(-)

### 2dbe5ec2 — docs(roadmap): two lines — A main line (TUI first) by the main session, B discovery + metadata + clean and complete by agents (owner, session 014)

- Author: alneb
- Date: 2026-12-11

 docs/ROADMAP.md | 10 ++++++++++
 1 file changed, 10 insertions(+)

### d6051277 — docs(catalogue): CATALOGUE.md — the file format (schema 2, encodings, merged extras, meta) and the search paths with measured latency, for the lookup layer; notes for the future metadata API (member credits, ISRC fallback)

- Author: alneb
- Date: 2026-12-11

 docs/INDEX.md            |   2 +
 docs/design/CATALOGUE.md | 173 +++++++++++++++++++++++++++++++++++++++++++++++
 docs/design/DISCOVERY.md |   4 +-
 3 files changed, 178 insertions(+), 1 deletion(-)

### 0e90d5ff — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 31 ++++++++++++++++++++++++++-----
 1 file changed, 26 insertions(+), 5 deletions(-)

### 1850ab74 — feat(imports): listen-merge rule 8 — same play reported twice (overlapping starts, renamed at the same second, start- vs end-stamped double scrobbles); Spotify skips no longer steal scrobbles; generic examples in comments (session 014)

- Author: alneb
- Date: 2026-12-11

 docs/design/LISTEN-MERGE.md  |  43 ++++++++++---
 docs/scripts/listen-merge.py | 143 +++++++++++++++++++++++++++++++++++++++++--
 2 files changed, 174 insertions(+), 12 deletions(-)

### 480c1359 — feat(catalogue): catalogue-bench.py — seek and text-candidate latency on a schema-2 file; artist-first (name key → index) beats FTS bm25 by ~100× at equal recall

- Author: alneb
- Date: 2026-12-11

 docs/scripts/catalogue-bench.py | 163 ++++++++++++++++++++++++++++++++++++++++
 1 file changed, 163 insertions(+)

### 7d122cd8 — docs(discovery): §8 schema 2 encodings, merged extras, the rescue of new releases, the ISRC-mismatch text fallback (G-172)

- Author: alneb
- Date: 2026-12-11

 docs/design/DISCOVERY.md | 67 ++++++++++++++++++++++++++++++++++++++----------
 1 file changed, 53 insertions(+), 14 deletions(-)

### 5d4a26bd — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 52 +++++++++++++++++++++++++++++++++++++---------------
 1 file changed, 37 insertions(+), 15 deletions(-)

### 71b1e414 — feat(imports): listen-merge second-chance merges (end-stamped scrobbles, version suffixes), Spotify duplicate rows, merges.txt for review; spotify-playlists-to-jspf.py converts every Spotify playlist export (Exportify, account data, SpotMyBackup) to JSPF (session 014)

- Author: alneb
- Date: 2026-12-11

 docs/design/LISTEN-MERGE.md               |  32 ++++
 docs/scripts/listen-merge.py              |  69 ++++++++
 docs/scripts/spotify-playlists-to-jspf.py | 258 ++++++++++++++++++++++++++++++
 3 files changed, 359 insertions(+)

### 8f74cee3 — feat(catalogue): rescue new popularity-0 releases by known artists (owner, 2026-12-11) — ranking parts chosen from Parquet footer stats, rescue_* stages fetch only the new tracks/albums/credits/artists/genres, an extras round covers what joined the tier after the extras were staged; rule kept in the staging config and meta; 3 tests

- Author: alneb
- Date: 2026-12-11

 docs/scripts/catalogue-prepare.py      | 349 ++++++++++++++++++++++++++-------
 docs/scripts/test_catalogue_prepare.py | 109 ++++++++--
 2 files changed, 372 insertions(+), 86 deletions(-)

### 55ac2a8e — feat(catalogue): text fallback for library songs whose ISRC the catalogue lacks — identity::best_match over RecordingFacts generic in the artist identity (name keys against the catalogue); the owner's remaster rule checked on the 25 real misses (King Crimson 1999 vs 2014 merge, Jethro Tull and Adriian go to review); catalogue-link-cases.py gathers the fixture

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/identity.rs               |  78 ++++++++++++++-
 crates/chorus-domain/tests/catalogue_link_cases.rs | 105 +++++++++++++++++++++
 .../tests/fixtures/catalogue-link-cases.jsonl      |  25 +++++
 crates/chorus-domain/tests/name_key_fixture.rs     |   5 +-
 docs/scripts/catalogue-link-cases.py               |  82 ++++++++++++++++
 5 files changed, 288 insertions(+), 7 deletions(-)

### b909ccc7 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 48 ++++++++++++++++++++++++++++++++++++++++++------
 1 file changed, 42 insertions(+), 6 deletions(-)

### f9a76d6e — feat(imports): listen-merge.py merges ListenBrainz + Last.fm CSV + Spotify extended history into one LB-format import zip; LISTEN-MERGE.md documents every export format met and the dedup rules (session 014)

- Author: alneb
- Date: 2026-12-11

 docs/INDEX.md                |   1 +
 docs/design/LISTEN-MERGE.md  |  52 ++++++
 docs/scripts/listen-merge.py | 371 +++++++++++++++++++++++++++++++++++++++++++
 3 files changed, 424 insertions(+)

### 4f44c14c — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 60 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 56 insertions(+), 4 deletions(-)

### d11874bd — wip(discover B1): client-core test server — the admin-session mapping and the session itself as helpers (too_many_lines)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/tests/it/support/mod.rs | 55 ++++++++++++-----------
 1 file changed, 30 insertions(+), 25 deletions(-)

### af3b6940 — wip(discover B1): debt paid back — the sidecar sends whole kbps and milliseconds (no float casts, two clippy allows gone); client-core admin_extractor/set_extractor_hold/check_extractor; the layers sweep also runs as an admin browser session so admin routes' 2xx bodies decode (layer exemptions 60 → 55)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/api.rs               | 16 +++++++
 crates/chorus-client-core/tests/it/layers.rs       | 15 +++---
 crates/chorus-client-core/tests/it/support/mod.rs  | 35 ++++++++++++++
 crates/chorus-providers/src/extract/protocol.rs    |  6 ++-
 crates/chorus-providers/src/extract/update/mod.rs  |  7 +--
 crates/chorus-providers/src/stream/youtube.rs      |  5 +-
 .../tests/data/extract/resolve-ytmusic.json        | 53 +++++++++++-----------
 docs/design/CAPABILITIES.md                        |  2 +-
 docs/design/CLIENT-CORE.md                         |  6 +--
 extract/src/chorus_extract/handlers.py             |  4 +-
 10 files changed, 103 insertions(+), 46 deletions(-)

### ffbce599 — docs(discover B1): REFACTOR-discovery-b1.md (as built, findings, open questions), DISCOVERY.md B1 as-built notes, GAPS (G-160/G-189 done; G-161/G-162/G-186 partial with what is left), CREDITS (sidecar libraries, uv, bubblewrap, the coldstore ytm_helper port), ARCHITECTURE crate map, INDEX

- Author: alneb
- Date: 2026-12-11

 docs/ARCHITECTURE.md          |   8 +-
 docs/CREDITS.md               |   3 +
 docs/GAPS.md                  |  17 +--
 docs/INDEX.md                 |   2 +
 docs/REFACTOR-discovery-b1.md | 244 ++++++++++++++++++++++++++++++++++++++++++
 docs/design/DISCOVERY.md      |  19 ++++
 6 files changed, 282 insertions(+), 11 deletions(-)

### f98f45f2 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 31 +++++++++++++++++++++++++++----
 1 file changed, 27 insertions(+), 4 deletions(-)

### 4697d832 — wip: catalogue schema 2 — compact encodings (Spotify ids as 16-byte blobs, ISRC base-36 integers, UPC/date integers, type/label/genre dictionaries, FTS without columnsize), verbatim fallback counted; extras merged into the tier's catalogue in one transaction; tests

- Author: alneb
- Date: 2026-12-11

 docs/scripts/catalogue-prepare.py      | 265 +++++++++++++++++++++++++++------
 docs/scripts/test_catalogue_prepare.py |  87 +++++++++--
 2 files changed, 295 insertions(+), 57 deletions(-)

### 9be95f61 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 30 +++++++++++++++++++++++++++---
 1 file changed, 27 insertions(+), 3 deletions(-)

### e51f9828 — wip(discover B1): YouTube URLs answer 403 until 'available_at' (yt-dlp sleeps for it): the sidecar returns it, Resolved carries it, the canary waits before its ranged GET; the canary shares the live cache and logs a per-probe summary with excused probes marked (found by a real update run)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-providers/src/extract/protocol.rs    |  2 ++
 .../chorus-providers/src/extract/update/canary.rs  | 31 +++++++++++++++++++++-
 crates/chorus-providers/src/extract/update/mod.rs  | 19 +++++++------
 crates/chorus-providers/src/stream/mod.rs          |  2 ++
 crates/chorus-providers/src/stream/youtube.rs      |  1 +
 crates/chorus-providers/tests/it/extract_update.rs |  2 ++
 extract/src/chorus_extract/handlers.py             |  3 +++
 7 files changed, 49 insertions(+), 11 deletions(-)

### 9004b39e — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 48 +++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 43 insertions(+), 5 deletions(-)

### da56c44f — wip(discover B1): extractor updates wired (G-161/G-189): chorusd serve runs the updater's background task (daily check, early on Broken, watch, follows an outside swap; --extract-updates/--extract-index/--extract-uv), chorusd extract status|hold|release|update, GET /api/admin/extractor + POST hold/check (admin, OpenAPI), extractor-update alerts for admins in /api/alerts, UpdateStage wire enum; parity/capability rows

- Author: alneb
- Date: 2026-12-11

 Cargo.lock                                         |   1 +
 crates/chorus-api/src/alerts.rs                    |  10 +-
 crates/chorus-api/src/discover.rs                  | 149 +++++++--
 crates/chorus-api/src/lib.rs                       |   3 +
 crates/chorus-api/tests/it/discover.rs             |  23 ++
 crates/chorus-client-core/tests/it/layers.rs       |   3 +
 crates/chorus-client-core/tests/it/parity.rs       |   1 +
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-domain/src/stream.rs                 |  18 +
 .../chorus-providers/src/extract/update/layout.rs  |  18 +-
 crates/chorus-server/src/cli_parity.rs             |   4 +
 crates/chorus-server/src/discover.rs               | 155 ++++++++-
 crates/chorus-server/src/main.rs                   |   8 +
 crates/chorus-services/src/discover/mod.rs         |  21 +-
 crates/chorus-wire/src/alerts.rs                   |  23 ++
 crates/chorus-wire/src/discover.rs                 |  52 ++-
 docs/api/openapi.json                              | 370 ++++++++++++++++++++-
 docs/design/CAPABILITIES.md                        |   2 +
 docs/design/CLIENT-CORE.md                         |   5 +-
 web/src/lib/api/schema.ts                          | 244 +++++++++++++-
 20 files changed, 1065 insertions(+), 46 deletions(-)

### 41e58045 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 40 ++++++++++++++++++++++++++++++++--------
 1 file changed, 32 insertions(+), 8 deletions(-)

### 709b3d1f — docs: G-172 done — GAPS/ROADMAP status, INDEX entry for research/17, CREDITS for the preparation's libraries, DISCOVERY §8 trailer

- Author: alneb
- Date: 2026-12-11

 docs/CREDITS.md          | 2 ++
 docs/GAPS.md             | 9 +++++----
 docs/INDEX.md            | 2 ++
 docs/ROADMAP.md          | 5 +++--
 docs/design/DISCOVERY.md | 1 +
 5 files changed, 13 insertions(+), 6 deletions(-)

### 4afdda01 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 52 +++++++++++++++++++++++++++++++++++++++++++---------
 1 file changed, 43 insertions(+), 9 deletions(-)

### ae01e189 — wip(discover B1): extractor updater (G-161): PyPI newest + SHA-256-verified wheels (no digest = failure), uv venv per version set with hash-pinned deps, canary in a second sidecar (YTM search, YouTube Opus resolve + ranged GET, degrading warnings; a probe failing on the old set too is excused), atomic current/previous swap with drained relaunch, 30-min watch rolling back on Broken or 2x rates, failed-set memory, prune, hold; fake-PyPI tests

- Author: alneb
- Date: 2026-12-11

 crates/chorus-providers/Cargo.toml                 |   2 +
 crates/chorus-providers/src/extract/mod.rs         |   1 +
 .../chorus-providers/src/extract/update/canary.rs  | 160 ++++++
 .../chorus-providers/src/extract/update/install.rs |  76 +++
 .../chorus-providers/src/extract/update/layout.rs  | 281 +++++++++++
 crates/chorus-providers/src/extract/update/mod.rs  | 531 +++++++++++++++++++
 crates/chorus-providers/src/extract/update/pypi.rs | 227 +++++++++
 .../data/extract/fake/chorus_extract/__main__.py   |  22 +-
 crates/chorus-providers/tests/it/extract_update.rs | 250 +++++++++
 crates/chorus-providers/tests/it/main.rs           |   1 +
 extract/requirements-deps.txt                      | 561 +++++++++++++++++++++
 11 files changed, 2110 insertions(+), 2 deletions(-)

### 17ed7755 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 37 ++++++++++++++++++++++++++++++++-----
 1 file changed, 32 insertions(+), 5 deletions(-)

### 7e73925b — wip: research/17 — both catalogue tiers measured on the home server (rows, sizes, times, library ISRC coverage 97.2 % / 98.8 %, lookup latency); DISCOVERY §8 updated to the built script

- Author: alneb
- Date: 2026-12-11

 docs/design/DISCOVERY.md            |  61 ++++++++-----
 docs/research/17-catalogue-tiers.md | 177 ++++++++++++++++++++++++++++++++++++
 2 files changed, 216 insertions(+), 22 deletions(-)

### 33fb36d8 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 25 ++++++++++++++++++++-----
 1 file changed, 20 insertions(+), 5 deletions(-)

### 1587e9ab — feat(lyrics): on-demand LRCLIB lookup done (G-220): services test for lookup_now (asks once, answers stand, transient failures store nothing); LYRICS.md §8 as built; capability row; G-220 done

- Author: alneb
- Date: 2026-12-11

 crates/chorus-services/src/lyrics_fetch.rs | 34 ++++++++++++++
 docs/GAPS.md                               |  9 ++--
 docs/HISTORY.md                            | 71 +++++++++++++++++++++++++++---
 docs/ROADMAP.md                            |  3 +-
 docs/design/CAPABILITIES.md                |  2 +
 docs/design/LYRICS.md                      | 23 ++++++++--
 6 files changed, 128 insertions(+), 14 deletions(-)

### ec3c018e — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 128 +++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 123 insertions(+), 5 deletions(-)

### 00013c99 — test(store): name the new lyrics-candidate test files (G-220)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-store/src/lyrics.rs | 2 ++
 1 file changed, 2 insertions(+)

### eef2f546 — wip(discover B1): search surfaces (G-162): services discover::search (per-provider deadline, late answers fill a 10-min cache), GET /api/discover/search + /api/discover/providers (OpenAPI), chorus-wire DTOs, client-core discover_search/discover_providers + discover::search rows, TUI Discover view on key 5 (type, Enter, rows with source badge, kind, version, duration; a late provider is asked again once); chorusd --extract-* flags start the sidecar under bwrap; canned provider for tests; CAPABILITIES/CLIENT-CORE rows

- Author: alneb
- Date: 2026-12-11

 Cargo.lock                                        |   1 +
 crates/chorus-api/src/discover.rs                 | 159 +++++++
 crates/chorus-api/src/lib.rs                      |   6 +
 crates/chorus-api/src/openapi.rs                  |   1 +
 crates/chorus-api/tests/it/common/mod.rs          |   1 +
 crates/chorus-api/tests/it/connect.rs             |   1 +
 crates/chorus-api/tests/it/discover.rs            |  60 +++
 crates/chorus-api/tests/it/library.rs             |   1 +
 crates/chorus-api/tests/it/main.rs                |   1 +
 crates/chorus-api/tests/it/sync.rs                |   1 +
 crates/chorus-client-core/src/api.rs              |  17 +
 crates/chorus-client-core/src/discover.rs         | 189 ++++++++
 crates/chorus-client-core/src/lib.rs              |   1 +
 crates/chorus-client-core/tests/it/layers.rs      |   2 +
 crates/chorus-client-core/tests/it/parity.rs      |   2 +
 crates/chorus-client-core/tests/it/support/mod.rs |   1 +
 crates/chorus-providers/src/stream/canned.rs      |  83 ++++
 crates/chorus-providers/src/stream/mod.rs         |   1 +
 crates/chorus-server/src/discover.rs              | 155 +++++++
 crates/chorus-server/src/lib.rs                   |   4 +-
 crates/chorus-server/src/main.rs                  |   7 +
 crates/chorus-services/Cargo.toml                 |   2 +
 crates/chorus-services/src/discover/cache.rs      |  95 ++++
 crates/chorus-services/src/discover/mod.rs        |  75 +++
 crates/chorus-services/src/discover/search.rs     | 219 +++++++++
 crates/chorus-services/src/lib.rs                 |   1 +
 crates/chorus-tui/src/action.rs                   |   2 +-
 crates/chorus-tui/src/app.rs                      | 101 ++++-
 crates/chorus-tui/src/event.rs                    |   8 +
 crates/chorus-tui/src/services.rs                 |  27 ++
 crates/chorus-tui/src/ui/mod.rs                   |   2 +-
 crates/chorus-tui/src/ui/views.rs                 |  63 ++-
 crates/chorus-tui/tests/render.rs                 |  26 +-
 crates/chorus-wire/src/discover.rs                | 144 ++++++
 crates/chorus-wire/src/lib.rs                     |   1 +
 docs/api/openapi.json                             | 528 ++++++++++++++++++++++
 docs/design/CAPABILITIES.md                       |   2 +
 docs/design/CLIENT-CORE.md                        |   3 +
 web/src/lib/api/schema.ts                         | 225 +++++++++
 39 files changed, 2200 insertions(+), 18 deletions(-)

### ada81dbd — wip(lyrics): Background::start takes the shared LRCLIB client and period (clippy)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-server/src/main.rs | 9 +++++----
 1 file changed, 5 insertions(+), 4 deletions(-)

### 7b4d03e8 — wip(lyrics): client-core LyricsStore asks the server to look a song up now when it has nothing synced, once per song per session (G-220); OpenAPI + web types for the fetch route

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/lyrics.rs | 69 ++++++++++++++++++++++++-
 docs/api/openapi.json                   | 90 +++++++++++++++++++++++++++++++++
 web/src/lib/api/schema.ts               | 74 +++++++++++++++++++++++++++
 3 files changed, 231 insertions(+), 2 deletions(-)

### 3fc98022 — wip(lyrics): on-demand LRCLIB lookup (G-220): POST /api/library/recordings/{id}/lyrics/fetch through an API port sharing the sweep's client; sweep gate now 'no synced version and no instrumental verdict' (plain-only songs asked after wordless ones); store lyrics_lookup reader — OpenAPI bless, client-core call, tests pending

- Author: alneb
- Date: 2026-12-11

 ...eb7504e691038b8b836f745e820127316c2bcd506e.json | 38 +++++++++
 ...ea7f442696ba337546bde68183475d3e72f474ed8.json} |  4 +-
 crates/chorus-api/src/lib.rs                       |  1 +
 crates/chorus-api/src/lyrics.rs                    | 39 +++++++++-
 crates/chorus-api/src/ports.rs                     | 36 ++++++++-
 crates/chorus-server/src/lyrics.rs                 | 32 ++++++--
 crates/chorus-server/src/main.rs                   | 12 ++-
 crates/chorus-services/src/lyrics_fetch.rs         | 90 ++++++++++++++++++----
 crates/chorus-store/src/lyrics.rs                  | 62 ++++++++++++---
 crates/chorus-wire/src/lyrics.rs                   | 33 ++++++++
 10 files changed, 312 insertions(+), 35 deletions(-)

### e80fa527 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 34 +++++++++++++++++++++++++++++-----
 1 file changed, 29 insertions(+), 5 deletions(-)

### 855d57e8 — wip: catalogue-prepare.py --extras (owner: Spotify for metadata and discovery): audio features, track info + roles, artist–album edges, images as separate compact SQLite files per tier, cut from one download; tests on the miniature

- Author: alneb
- Date: 2026-12-11

 docs/scripts/catalogue-prepare.py      | 383 +++++++++++++++++++++++++++++++++
 docs/scripts/test_catalogue_prepare.py |  93 ++++++++
 2 files changed, 476 insertions(+)

### 39755064 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 71 ++++++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 65 insertions(+), 6 deletions(-)

### b02072e0 — feat(tui): Now view and help rework (G-222): the track named once (no caption, bar shows the queue place), Up next under the visualiser, bigger art, Settings as tab 6, help in purpose sections packed into columns; shuffle hints; docs for G-224

- Author: alneb
- Date: 2026-12-11

 crates/chorus-tui/src/action.rs     | 131 ++++++++++++++++++++++++++++++------
 crates/chorus-tui/src/app.rs        |   6 +-
 crates/chorus-tui/src/ui/mod.rs     |  31 +++++++--
 crates/chorus-tui/src/ui/overlay.rs | 116 ++++++++++++++++++++++++-------
 crates/chorus-tui/src/ui/views.rs   |  40 ++++++-----
 crates/chorus-tui/tests/render.rs   |   6 +-
 docs/GAPS.md                        |  13 ++--
 docs/design/SHUFFLE.md              |   9 +++
 docs/design/TUI.md                  |  33 +++++++--
 9 files changed, 303 insertions(+), 82 deletions(-)

### 520049b4 — feat(shuffle): OpenAPI + web types for the shuffle_algorithm setting (G-224); tests green on domain, store, wire, client-core, tui

- Author: alneb
- Date: 2026-12-11

 docs/api/openapi.json     | 14 ++++++++++++++
 web/src/lib/api/schema.ts |  3 +++
 2 files changed, 17 insertions(+)

### a12e69d0 — wip(discover B1): chorus-domain stream types (ProviderId, StreamRef + validated ids, RemoteRef, ExtractorHealth, warning classes); chorus-providers extract supervisor (bwrap/systemd-run sandbox, deadlines, hang/crash restart with backoff, RSS memory cap, health) and StreamProvider with YouTube Music + YouTube adapters behind breaker + rate bucket; fake-extractor tests

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/lib.rs                    |   2 +
 crates/chorus-domain/src/openapi.rs                |   4 +
 crates/chorus-domain/src/stream.rs                 | 507 +++++++++++++++++++
 crates/chorus-providers/Cargo.toml                 |   3 +-
 crates/chorus-providers/src/extract/launch.rs      | 278 +++++++++++
 crates/chorus-providers/src/extract/mod.rs         | 544 +++++++++++++++++++++
 crates/chorus-providers/src/extract/proc.rs        |  62 +++
 crates/chorus-providers/src/extract/protocol.rs    | 329 +++++++++++++
 crates/chorus-providers/src/lib.rs                 |   7 +-
 crates/chorus-providers/src/stream/guard.rs        | 366 ++++++++++++++
 crates/chorus-providers/src/stream/mod.rs          | 317 ++++++++++++
 crates/chorus-providers/src/stream/youtube.rs      | 112 +++++
 crates/chorus-providers/src/stream/ytmusic.rs      | 136 ++++++
 .../data/extract/fake/chorus_extract/__init__.py   |   0
 .../data/extract/fake/chorus_extract/__main__.py   |  76 +++
 .../tests/data/extract/resolve-ytmusic.json        |  28 ++
 .../tests/data/extract/search-youtube-videos.json  |  44 ++
 .../tests/data/extract/search-ytmusic-songs.json   |  71 +++
 .../tests/data/extract/version.json                |  14 +
 .../chorus-providers/tests/it/extract_sidecar.rs   | 183 +++++++
 crates/chorus-providers/tests/it/main.rs           |   1 +
 21 files changed, 3082 insertions(+), 2 deletions(-)

### 5b9f0c0c — wip(shuffle): r toggles shuffle with the user's shuffler (new per-user setting shuffle_algorithm: domain, store, wire, API, client-core, TUI Settings row); g r shuffles the whole library (client-core playing::shuffle_all); Algorithm::cycle removed (G-224) — OpenAPI bless + web types pending

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/settings.rs                 |  8 ++-
 crates/chorus-client-core/src/account_settings.rs | 41 ++++++++++++++
 crates/chorus-client-core/src/playing.rs          | 68 ++++++++++++++++++++++-
 crates/chorus-domain/src/settings.rs              |  6 ++
 crates/chorus-domain/src/shuffle.rs               | 11 ----
 crates/chorus-store/src/settings.rs               |  8 +++
 crates/chorus-tui/src/action.rs                   |  5 +-
 crates/chorus-tui/src/app.rs                      | 50 ++++++++++++++---
 crates/chorus-tui/src/services.rs                 |  9 +++
 crates/chorus-tui/src/ui/views.rs                 |  4 ++
 crates/chorus-wire/src/settings.rs                |  5 ++
 11 files changed, 191 insertions(+), 24 deletions(-)

### 791b3202 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 36 +++++++++++++++++++++++++++++++-----
 1 file changed, 31 insertions(+), 5 deletions(-)

### 3b5aa5fb — wip: catalogue-prepare.py (G-172): Spotify metadata → catalogue.db by tier, resumable per part; name-key fixture shared by a Rust and a Python test; miniature-dataset tests

- Author: alneb
- Date: 2026-12-11

 .../chorus-domain/tests/fixtures/name-keys.jsonl   | 220 +++++
 crates/chorus-domain/tests/name_key_fixture.rs     |  59 ++
 docs/scripts/catalogue-prepare.py                  | 915 +++++++++++++++++++++
 docs/scripts/test_catalogue_prepare.py             | 232 ++++++
 4 files changed, 1426 insertions(+)

### cb76e41f — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 30 ++++++++++++++++++++++++++----
 1 file changed, 26 insertions(+), 4 deletions(-)

### d6e6a076 — docs: metadata as a parallel track (MD0–MD8, G-235 MusicBrainz matching of the owned library); roadmap tables regenerated

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md            |  7 ++++---
 docs/ROADMAP.md         | 14 +++++++++++++-
 docs/design/IDENTITY.md |  7 +++++++
 3 files changed, 24 insertions(+), 4 deletions(-)

### 93424c2f — wip(discover B1): chorus-extract sidecar — JSON-lines protocol (search/resolve/album/artist/watch/health/version), one ydl_options(), warnings as data, uv lockfile, offline tests

- Author: alneb
- Date: 2026-12-11

 .gitignore                             |   2 +
 extract/pyproject.toml                 |  23 ++
 extract/src/chorus_extract/__init__.py |  18 +
 extract/src/chorus_extract/__main__.py |  91 +++++
 extract/src/chorus_extract/handlers.py | 252 ++++++++++++
 extract/src/chorus_extract/items.py    | 142 +++++++
 extract/src/chorus_extract/options.py  | 106 +++++
 extract/src/chorus_extract/protocol.py | 164 ++++++++
 extract/tests/test_protocol.py         |  99 +++++
 extract/uv.lock                        | 688 +++++++++++++++++++++++++++++++++
 10 files changed, 1585 insertions(+)

### 9b860f76 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 31 +++++++++++++++++++++++++++----
 1 file changed, 27 insertions(+), 4 deletions(-)

### f6c74322 — docs: the audit of all 13 sessions applied — session-013 decisions recorded (superseded entries marked), G-227–G-234 (Takeout import, Wrapped, organiser AI, slskd, web UI served, perf findings, real-client checks, Last.fm without Pro), stale gap statuses fixed, roadmap order: discovery in parallel, clean and complete after it

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md                    | 50 ++++++++++++++++++++++++-----------------
 docs/ROADMAP.md                 | 48 ++++++++++++++++++++++++++-------------
 docs/design/SHUFFLE.md          |  2 +-
 docs/design/SINKS-IMPORTS.md    | 12 ++++++++++
 docs/design/TAGS-AND-RENAMER.md |  2 +-
 docs/design/TUI.md              |  4 ++--
 6 files changed, 77 insertions(+), 41 deletions(-)

### 9c2ac3cb — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 34 ++++++++++++++++++++++++++++++----
 1 file changed, 30 insertions(+), 4 deletions(-)

### f92535fa — docs: ROADMAP v6 — one order document from the history of every earlier roadmap; every open gap in exactly one stage; G-220–G-226 (owner's TUI feedback, server-held keys, core audit); old roadmap to plan-history

- Author: alneb
- Date: 2026-12-11

 docs/AUDIT-owner-requests.md                       |   2 +-
 docs/GAPS.md                                       |  29 +-
 docs/INDEX.md                                      |   2 +-
 docs/PLAN.md                                       |   3 +-
 docs/ROADMAP.md                                    | 696 +++++++++++++--------
 docs/design/LYRICS.md                              |  15 +
 docs/design/SHUFFLE.md                             |   7 +
 docs/design/TUI.md                                 |   9 +
 .../plan-history/roadmap-2026-12-09-to-12-11.md    | 280 +++++++++
 9 files changed, 751 insertions(+), 292 deletions(-)

### b5859ee5 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 28 ++++++++++++++++++++++++----
 1 file changed, 24 insertions(+), 4 deletions(-)

### 80cf2373 — fix(scan): plain .txt lyrics sidecars are read (stray .txt ignored); chorusd scan --root seeds the root and imports its playlist files, so a CLI-scanned library served without --scan has its playlists

- Author: alneb
- Date: 2026-12-11

 crates/chorus-server/src/lib.rs                    | 11 ++++++----
 crates/chorus-services/src/scanner.rs              | 17 +++++++++++++--
 crates/chorus-services/src/scanner/lyrics_tests.rs | 24 ++++++++++++++++++++++
 3 files changed, 46 insertions(+), 6 deletions(-)

### 841efb89 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 28 ++++++++++++++++++++++++----
 1 file changed, 24 insertions(+), 4 deletions(-)

### 5c54df51 — docs: the owner's answers on the tag writer/renamer and discovery (portable names, ID3v2.4, chorus id in files, like_owns setting, strict matcher, LB opt-in, dial, retire-not-delete); G-219 Bandcamp purchases

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md                    |  7 ++++---
 docs/design/DISCOVERY.md        | 31 +++++++++++++++++++++++++++++
 docs/design/TAGS-AND-RENAMER.md | 43 ++++++++++++++++++++++++++++++++---------
 3 files changed, 69 insertions(+), 12 deletions(-)

### 21ca956d — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 28 ++++++++++++++++++++++++----
 1 file changed, 24 insertions(+), 4 deletions(-)

### a6bd588d — feat(shuffle): the server reads each track's artist, album and the user's taste for a shuffle (love/hate, ratings with √ inheritance, stars, shuffle exclusions); Taste::weight (G-152 partial: recency and play-through left)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/shuffle.rs |  61 +++++++++++++++++++++
 crates/chorus-store/src/queue.rs    | 105 +++++++++++++++++++++++++++++++++++-
 docs/GAPS.md                        |   8 +--
 3 files changed, 168 insertions(+), 6 deletions(-)

### cbaf00e8 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 42 ++++++++++++++++++++++++++++++++++++++----
 1 file changed, 38 insertions(+), 4 deletions(-)

### c63a38c5 — feat(tui): r cycles shuffle (off → spread → weighted → random), ⇄ in the player bar, + marks the user queue in the Queue view (G-154 partial)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/playing.rs |  6 ++++++
 crates/chorus-domain/src/shuffle.rs      | 22 ++++++++++++++++++++++
 crates/chorus-tui/src/action.rs          |  4 ++--
 crates/chorus-tui/src/app.rs             | 12 ++++++++++--
 crates/chorus-tui/src/ui/mod.rs          | 18 +++++++++++-------
 crates/chorus-tui/src/ui/views.rs        | 13 +++++++++++--
 crates/chorus-tui/tests/render.rs        |  4 ++--
 docs/GAPS.md                             |  8 ++++----
 8 files changed, 68 insertions(+), 19 deletions(-)

### 8c1d0297 — docs(connect): gap ids on the two-layer note

- Author: alneb
- Date: 2026-12-11

 docs/design/CONNECT.md | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)

### adad9e95 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 65 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 61 insertions(+), 4 deletions(-)

### cda810d7 — feat(queue): Spotify's two-layer queue (context + user queue) with stored shuffle orders; QueueDto.state; tests adapted to the new semantics (G-113, G-151 partial)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/queue.rs                |   1 +
 crates/chorus-client-core/src/mirror.rs       |  10 +-
 crates/chorus-client-core/src/playing.rs      |  40 +-
 crates/chorus-client-core/src/queue_sync.rs   |  15 +-
 crates/chorus-client-core/tests/it/connect.rs |   7 +-
 crates/chorus-domain/src/queue.rs             |  23 +-
 crates/chorus-domain/src/shuffle.rs           |   1 +
 crates/chorus-wire/src/queue.rs               |   6 +
 docs/GAPS.md                                  |  10 +-
 docs/api/openapi.json                         | 516 +++++++++++++++++++++++++-
 docs/design/CONNECT.md                        |   3 +
 docs/design/SHUFFLE.md                        |   3 +-
 web/src/lib/api/schema.ts                     | 135 +++++++
 13 files changed, 726 insertions(+), 44 deletions(-)

### 045ffe1e — wip(queue): workspace compiles on the two-layer queue; 4 tests to adapt (TUI reorder within the user queue, v1 dangling current, the DTO must carry the layers, openapi)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/queue.rs                |  2 +-
 crates/chorus-client-core/src/queue_sync.rs   | 11 ++++++---
 crates/chorus-client-core/tests/it/connect.rs |  2 +-
 crates/chorus-domain/src/queue.rs             | 35 ++++++++++++---------------
 crates/chorus-domain/src/queue/tests.rs       |  2 +-
 crates/chorus-domain/src/shuffle.rs           |  1 +
 crates/chorus-store/src/queue.rs              |  9 ++++++-
 crates/chorus-tui/src/app.rs                  |  4 +--
 8 files changed, 37 insertions(+), 29 deletions(-)

### 6c714c62 — wip(queue): the two-layer queue in chorus-domain (context + user queue, shuffle order, Advance/Previous, v1 read path); 16 tests incl. a 5000-case proptest (G-113, G-151)

- Author: alneb
- Date: 2026-12-11

 .../proptest-regressions/queue/tests.txt           |   9 +
 crates/chorus-domain/src/queue.rs                  | 866 ++++++++++++++++-----
 crates/chorus-domain/src/queue/tests.rs            | 300 +++++++
 3 files changed, 998 insertions(+), 177 deletions(-)

### 846da297 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 56 ++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 52 insertions(+), 4 deletions(-)

### 78182ec1 — feat(shuffle): chorus-domain::shuffle — pure, spread and weighted shufflers as seeded pure functions, the no-adjacent pass, the repeat-all boundary rule, Weight; golden vector + property and seeded statistical tests (G-150)

- Author: alneb
- Date: 2026-12-11

 Cargo.lock                          |   1 +
 crates/chorus-domain/Cargo.toml     |   2 +
 crates/chorus-domain/src/lib.rs     |   1 +
 crates/chorus-domain/src/shuffle.rs | 509 ++++++++++++++++++++++++++++++++++++
 docs/CREDITS.md                     |   2 +-
 docs/GAPS.md                        |   8 +-
 docs/design/SHUFFLE.md              |   5 +-
 7 files changed, 521 insertions(+), 7 deletions(-)

### 30c837ae — feat(tui): library totals on Settings (G-214)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-tui/src/app.rs      |  3 +++
 crates/chorus-tui/src/event.rs    |  2 ++
 crates/chorus-tui/src/services.rs | 49 +++++++++++++++++++++++++++++++++++++++
 crates/chorus-tui/src/ui/views.rs |  8 +++++++
 docs/GAPS.md                      |  8 +++----
 docs/design/CAPABILITIES.md       |  2 +-
 6 files changed, 67 insertions(+), 5 deletions(-)

### 93f20341 — refactor(tui): App::run dispatches to named methods (repeat, enqueue mode, remove, search, settings, cover); long functions back to 26

- Author: alneb
- Date: 2026-12-11

 crates/chorus-tui/src/app.rs | 72 ++++++++++++++++++++++++++------------------
 docs/DEBT.md                 |  8 ++---
 2 files changed, 46 insertions(+), 34 deletions(-)

### 5f28803f — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 32 ++++++++++++++++++++++++++++----
 1 file changed, 28 insertions(+), 4 deletions(-)

### afd76235 — feat(tui): rate (s1–s5, s0), star the album (S), hide from shuffle (H) — G-157, G-210, G-211; client-core Library marks + rate/toggle ops

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/library.rs      | 52 +++++++++++++++++++++++++++
 crates/chorus-client-core/tests/it/session.rs | 15 ++++++++
 crates/chorus-tui/src/action.rs               | 17 +++++++++
 crates/chorus-tui/src/app.rs                  | 50 ++++++++++++++++++++++++++
 docs/GAPS.md                                  | 12 +++----
 docs/design/CAPABILITIES.md                   |  6 ++--
 docs/design/TUI.md                            |  3 +-
 7 files changed, 145 insertions(+), 10 deletions(-)

### d90551de — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 65 +++++++++++++++++++++++++++++++++++++++++++++++++++------
 1 file changed, 59 insertions(+), 6 deletions(-)

### f7161837 — Merge branch 'worktree-agent-a0e0518cb83ece16f'

- Author: alneb
- Date: 2026-12-11

### df3deee4 — perf(client-core): read a whole document kind in one ordered query, not OFFSET pages (research/16 #7.2)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/library.rs | 16 ++--------------
 crates/chorus-client-core/src/mirror.rs  | 16 ++++++++++++++++
 docs/research/16-perf-static-review.md   |  3 ++-
 3 files changed, 20 insertions(+), 15 deletions(-)

### ea44b3a3 — perf(subsonic): cache each user's marks, keyed by their newest private change and the library generation (research/16 #6); SubsonicState::new

- Author: alneb
- Date: 2026-12-11

 ...c8a15ed3bd2859e600d5e36e659aa6fdf03e96efb6.json | 26 ++++++++++++++++++
 crates/chorus-server/src/main.rs                   | 12 ++------
 crates/chorus-services/src/per_user.rs             | 32 ++++++++++++++++++++++
 crates/chorus-store/src/like.rs                    | 14 ++++++++++
 crates/chorus-subsonic/src/lib.rs                  | 20 ++++++++++++--
 crates/chorus-subsonic/tests/it/http.rs            | 11 ++------
 docs/research/16-perf-static-review.md             |  5 +++-
 7 files changed, 99 insertions(+), 21 deletions(-)

### 7ccdddb6 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 101 +++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 96 insertions(+), 5 deletions(-)

### 5782e6d8 — docs(capabilities): a matrix row for every API operation (capability_gaps 137 → 0), gaps G-200–G-218 for the missing layers, what the matrix shows; G-112 done

- Author: alneb
- Date: 2026-12-11

 docs/DEBT.md                | 286 +-------------------------------------------
 docs/GAPS.md                |  35 ++++--
 docs/debt-baseline.json     |   2 +-
 docs/design/CAPABILITIES.md | 108 ++++++++++++++++-
 4 files changed, 133 insertions(+), 298 deletions(-)

### 55b4edd6 — perf(caches): keep a cache's size in memory and walk only when over budget (art and transcode; research/16 #9: filling the cache was O(N²))

- Author: alneb
- Date: 2026-12-11

 crates/chorus-services/src/art.rs        |  8 ++--
 crates/chorus-services/src/disk_cache.rs | 69 ++++++++++++++++++++++++++++----
 crates/chorus-services/src/transcode.rs  | 14 +++----
 docs/research/16-perf-static-review.md   |  3 +-
 4 files changed, 74 insertions(+), 20 deletions(-)

### 5b2eca21 — test(capabilities): the feature-propagation matrix (G-112): CAPABILITIES.md's table checked by a test, capability_gaps ratcheted in debt.py (137), TUI gaps G-157/G-158

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/tests/it/capabilities.rs | 146 +++++++++
 crates/chorus-client-core/tests/it/main.rs         |   1 +
 docs/DEBT.md                                       | 347 +++++++++++++++++++--
 docs/GAPS.md                                       |  14 +-
 docs/debt-baseline.json                            |   1 +
 docs/design/CAPABILITIES.md                        |  16 +-
 docs/scripts/debt.py                               |  19 +-
 7 files changed, 497 insertions(+), 47 deletions(-)

### 94e974bb — docs(perf): the search p99 tail is the first index build after start-up (by design)

- Author: alneb
- Date: 2026-12-11

 docs/design/PERF.md | 8 ++++++--
 1 file changed, 6 insertions(+), 2 deletions(-)

### fb96a9fd — perf(harness): sample public uuids from the run DB (integer ids 404ed since the public-ids refactor), synthetic rows under the real library root (v3); A7 100k rerun recorded in PERF.md: all budgets met but PSS 282 MiB, search p99 tail ~790 ms

- Author: alneb
- Date: 2026-12-11

 Cargo.lock                      |  1 +
 crates/chorus-perf/Cargo.toml   |  2 +
 crates/chorus-perf/src/main.rs  | 97 ++++++++++++++++++++++++++++++-----------
 crates/chorus-perf/src/synth.rs |  9 ++--
 docs/design/PERF.md             | 46 +++++++++++++++++++
 5 files changed, 127 insertions(+), 28 deletions(-)

### e5efeed4 — docs(capabilities): the feature-propagation matrix design (G-112)

- Author: alneb
- Date: 2026-12-11

 docs/INDEX.md               |  1 +
 docs/design/CAPABILITIES.md | 52 +++++++++++++++++++++++++++++++++++++++++++++
 2 files changed, 53 insertions(+)

### a3b892fe — perf: the profile is perf-release (target/perf/ is the harness work dir); capped.sh starts sccache.service before a build

- Author: alneb
- Date: 2026-12-11

 Cargo.toml                             | 2 +-
 docs/design/PERF.md                    | 4 ++--
 docs/research/16-perf-static-review.md | 2 +-
 docs/scripts/perf.sh                   | 4 ++--
 4 files changed, 6 insertions(+), 6 deletions(-)

### 5df381b1 — docs(build): sccache as its own service (a build-spawned server holds the build lock forever)

- Author: alneb
- Date: 2026-12-11

 docs/REFACTOR-build-setup.md | 10 ++++++++++
 1 file changed, 10 insertions(+)

### f2e023c1 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 80 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 76 insertions(+), 4 deletions(-)

### 135075cd — feat(imports): resumable listen imports (G-002): jobs and file reports in the database, the spool kept per job, imports::resume at chorusd serve start-up, public ImportJobUid ids

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/imports.rs             | 203 ++++++++++++++++-----------
 crates/chorus-api/src/ports.rs               |  48 +------
 crates/chorus-api/tests/it/accounts.rs       |  40 +++++-
 crates/chorus-client-core/tests/it/admin.rs  |   2 +-
 crates/chorus-client-core/tests/it/layers.rs |   8 +-
 crates/chorus-domain/src/id.rs               |   2 +-
 crates/chorus-server/src/main.rs             |   2 +
 crates/chorus-services/src/imports.rs        |  35 +++++
 crates/chorus-services/src/lib.rs            |   1 +
 crates/chorus-services/src/model.rs          |   1 +
 crates/chorus-store/src/import_job.rs        |   8 +-
 crates/chorus-wire/src/imports.rs            |   8 +-
 docs/GAPS.md                                 |   8 +-
 docs/api/openapi.json                        |  21 +--
 docs/design/API-ADMIN.md                     |   6 +-
 web/src/lib/api/schema.ts                    |  22 +--
 16 files changed, 245 insertions(+), 170 deletions(-)

### f7db8e93 — wip(imports): store layer for resumable imports (G-002): import_job + import_file tables, ImportJobRow, create/finish/end, running jobs for the start-up resume

- Author: alneb
- Date: 2026-12-11

 ...96fa1eaaffcbcc9c15e0280ea20c34a5ca9cef34ba.json |  12 +
 ...13f201e0de275d6208d7d6b68237b85ec578d2952c.json | 110 +++++++++
 ...72f53c295a5afda2f8b1efe98431de863134362907.json |  50 ++++
 ...b04dfb6315e511299380d6743939a626eb38a248f4.json |  12 +
 ...8fd0dc538ca0cdb5ef9830099b597b5b143933aa68.json |  12 +
 ...d8e3bd581d8b860140a4bab1c1a7d5901360e31e7b.json |  26 ++
 ...289644175c6bf69b9e847988d1a8cccdccba755e84.json | 110 +++++++++
 ...8371a1ec56adc485ec312d24598a248ac7e50c3442.json | 110 +++++++++
 crates/chorus-domain/src/entity.rs                 |   6 +-
 crates/chorus-domain/src/id.rs                     |   2 +
 crates/chorus-store/migrations/0001_schema.sql     |  33 +++
 crates/chorus-store/src/import_job.rs              | 261 +++++++++++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +
 13 files changed, 745 insertions(+), 1 deletion(-)

### 9c3b7999 — docs(api-admin): resumable imports: where the loop lives

- Author: alneb
- Date: 2026-12-11

 docs/design/API-ADMIN.md | 5 +++--
 1 file changed, 3 insertions(+), 2 deletions(-)

### beac4578 — docs(api-admin): resumable imports designed (G-002, owner 2026-12-11)

- Author: alneb
- Date: 2026-12-11

 docs/design/API-ADMIN.md | 26 +++++++++++++++++++++++++-
 1 file changed, 25 insertions(+), 1 deletion(-)

### b80c5352 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 44 ++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 40 insertions(+), 4 deletions(-)

### b1636942 — perf: change_library and review_item_by_subjects indexes; skip the relink sweep after a scan that didn't change the library; the TUI reloads only when mirrored documents changed; [profile.perf] for perf.sh (research/16 #2, #3, #5, #7, B3)

- Author: alneb
- Date: 2026-12-11

 Cargo.toml                                     |  9 +++++++++
 crates/chorus-client-core/src/session.rs       | 10 ++++++++--
 crates/chorus-services/src/scans.rs            | 26 ++++++++++++++++++++++----
 crates/chorus-store/migrations/0001_schema.sql |  7 +++++++
 crates/chorus-store/src/search.rs              |  5 +++--
 docs/design/PERF.md                            |  6 ++++--
 docs/research/16-perf-static-review.md         | 11 +++++++++++
 docs/scripts/perf.sh                           |  9 ++++++---
 8 files changed, 70 insertions(+), 13 deletions(-)

### 0862ae52 — debt: layer exemptions count only the excuse lists (EXEMPT, NO_2XX_*), not ONLINE_ONLY decisions: 57

- Author: alneb
- Date: 2026-12-11

 docs/DEBT.md            | 129 +++++++++++++-----------------------------------
 docs/debt-baseline.json |   2 +-
 docs/scripts/debt.py    |   4 +-
 3 files changed, 39 insertions(+), 96 deletions(-)

### 48a846d0 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 74 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 70 insertions(+), 4 deletions(-)

### 347c0ee4 — feat(alerts): the server raises alerts (G-033): GET /api/alerts (a scrobble account needing new credentials), an 'alerts' sync change from sink writes, client-core Api::alerts + SyncView::alerts, the TUI shows them

- Author: alneb
- Date: 2026-12-11

 ...7718938929739ffec56618a66a70fa52a4ff8342c9.json |  26 +++++
 crates/chorus-api/src/alerts.rs                    |  34 ++++++
 crates/chorus-api/src/lib.rs                       |   2 +
 crates/chorus-api/src/sync.rs                      |  11 +-
 crates/chorus-api/tests/it/alerts.rs               |  65 +++++++++++
 crates/chorus-api/tests/it/main.rs                 |   1 +
 crates/chorus-client-core/src/api.rs               |   6 +
 crates/chorus-client-core/src/session.rs           |  15 ++-
 crates/chorus-client-core/src/sync.rs              |  16 ++-
 crates/chorus-client-core/tests/it/layers.rs       |   1 +
 crates/chorus-client-core/tests/it/parity.rs       |   4 +-
 crates/chorus-domain/src/change.rs                 |  14 ++-
 crates/chorus-services/src/sinks.rs                |   9 ++
 crates/chorus-store/src/sink.rs                    |  26 ++++-
 crates/chorus-store/src/uid.rs                     |   6 +-
 crates/chorus-tui/src/app.rs                       |  18 +++
 crates/chorus-tui/src/event.rs                     |   2 +
 crates/chorus-tui/src/services.rs                  |  10 ++
 crates/chorus-tui/src/ui/views.rs                  |   1 +
 crates/chorus-tui/tests/render.rs                  |   2 +-
 crates/chorus-wire/src/alerts.rs                   |  46 ++++++++
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/sync.rs                     |   2 +
 docs/GAPS.md                                       |   8 +-
 docs/api/openapi.json                              | 126 +++++++++++++++++++++
 docs/design/CLIENT-CORE.md                         |   6 +-
 docs/design/SCROBBLES.md                           |   3 +-
 web/src/lib/api/schema.ts                          |  75 ++++++++++++
 28 files changed, 516 insertions(+), 20 deletions(-)

### 2f0953cd — feat(client-core, tui): this device's own stream quality: Api::{device_stream_quality, set_device_stream_quality}, account_settings::{device_quality, set_device_quality, step_device}, a cycling TUI Settings row; two layer exemptions gone

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/account_settings.rs | 58 ++++++++++++--
 crates/chorus-client-core/src/api.rs              | 19 ++++-
 crates/chorus-client-core/src/session.rs          |  3 +
 crates/chorus-client-core/tests/it/layers.rs      |  9 +--
 crates/chorus-client-core/tests/it/support/mod.rs | 14 +++-
 crates/chorus-tui/src/app.rs                      | 19 ++++-
 crates/chorus-tui/src/event.rs                    |  2 +
 crates/chorus-tui/src/services.rs                 | 13 +++
 crates/chorus-tui/src/ui/views.rs                 | 12 ++-
 docs/DEBT.md                                      | 98 +++++++++++------------
 docs/debt-baseline.json                           |  2 +-
 docs/design/CLIENT-CORE.md                        |  3 +-
 docs/design/TUI.md                                |  3 +-
 13 files changed, 184 insertions(+), 71 deletions(-)

### 5661ab84 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 115 ++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 111 insertions(+), 4 deletions(-)

### b877c84e — feat(playlists): admins may hand over any user's playlist (browser session); store TransferBy::{Owner, Admin}; the previous owner stays an editor

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/playlists.rs      | 26 +++++++----
 crates/chorus-api/tests/it/playlists.rs | 27 ++++++++++++
 crates/chorus-services/src/model.rs     |  2 +-
 crates/chorus-services/src/playlists.rs |  5 ++-
 crates/chorus-store/src/lib.rs          |  2 +-
 crates/chorus-store/src/playlist.rs     | 77 ++++++++++++++++++++++++++-------
 docs/api/openapi.json                   |  2 +-
 docs/design/API-SURFACE.md              |  7 +--
 web/src/lib/api/schema.ts               | 11 ++---
 9 files changed, 121 insertions(+), 38 deletions(-)

### c2e706cb — docs(gaps): G-128 done

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md | 8 ++++----
 1 file changed, 4 insertions(+), 4 deletions(-)

### f085da78 — docs(build): one test binary per crate measured: edit loop 162 s → 26 s, build dir 16 → 7.7 GB

- Author: alneb
- Date: 2026-12-11

 docs/REFACTOR-build-setup.md | 42 +++++++++++++++++++++++++++++++-----------
 1 file changed, 31 insertions(+), 11 deletions(-)

### 7529d220 — debt: drop 47 per-file unwrap/expect allows (the tests/it crate root allows them once); accept ignored_tests 5 → 6: lyrics' real-data test needs a folder of real .lrc files (run by hand)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/tests/it/accounts.rs             |   1 -
 crates/chorus-api/tests/it/admin.rs                |   1 -
 crates/chorus-api/tests/it/auth.rs                 |   1 -
 crates/chorus-api/tests/it/connect.rs              |   1 -
 crates/chorus-api/tests/it/copy_pins.rs            |   1 -
 crates/chorus-api/tests/it/curation.rs             |   1 -
 crates/chorus-api/tests/it/edits.rs                |   1 -
 crates/chorus-api/tests/it/journal.rs              |   1 -
 crates/chorus-api/tests/it/layers.rs               |   1 -
 crates/chorus-api/tests/it/library.rs              |   1 -
 crates/chorus-api/tests/it/library_dirs.rs         |   1 -
 crates/chorus-api/tests/it/library_model.rs        |   1 -
 crates/chorus-api/tests/it/likes.rs                |   1 -
 crates/chorus-api/tests/it/links.rs                |   1 -
 crates/chorus-api/tests/it/modes.rs                |   1 -
 crates/chorus-api/tests/it/openapi.rs              |   1 -
 crates/chorus-api/tests/it/ownership.rs            |   1 -
 crates/chorus-api/tests/it/pairing.rs              |   1 -
 crates/chorus-api/tests/it/password.rs             |   1 -
 crates/chorus-api/tests/it/per_user.rs             |   1 -
 crates/chorus-api/tests/it/playlists.rs            |   1 -
 crates/chorus-api/tests/it/plays.rs                |   1 -
 crates/chorus-api/tests/it/scopes.rs               |   1 -
 crates/chorus-api/tests/it/settings.rs             |   1 -
 crates/chorus-api/tests/it/sync.rs                 |   1 -
 crates/chorus-api/tests/it/wire_parity.rs          |   1 -
 crates/chorus-client-core/tests/it/admin.rs        |   1 -
 crates/chorus-client-core/tests/it/audio.rs        |   1 -
 crates/chorus-client-core/tests/it/catalog.rs      |   1 -
 crates/chorus-client-core/tests/it/client.rs       |   1 -
 crates/chorus-client-core/tests/it/connect.rs      |   1 -
 crates/chorus-client-core/tests/it/explore.rs      |   1 -
 crates/chorus-client-core/tests/it/layers.rs       |   1 -
 crates/chorus-client-core/tests/it/lyrics.rs       |   1 -
 crates/chorus-client-core/tests/it/parity.rs       |   1 -
 crates/chorus-client-core/tests/it/per_user.rs     |   1 -
 crates/chorus-client-core/tests/it/playlists.rs    |   1 -
 crates/chorus-client-core/tests/it/plays.rs        |   1 -
 crates/chorus-client-core/tests/it/session.rs      |   1 -
 crates/chorus-client-core/tests/it/sync.rs         |   1 -
 crates/chorus-client-core/tests/it/tui_deps.rs     |   1 -
 crates/chorus-client-core/tests/it/writes.rs       |   1 -
 crates/chorus-lb/tests/it/http.rs                  |   1 -
 .../chorus-providers/tests/it/bounded_answers.rs   |   1 -
 crates/chorus-providers/tests/it/lastfm_sink.rs    |   1 -
 .../chorus-providers/tests/it/listenbrainz_sink.rs |   1 -
 crates/chorus-providers/tests/it/lrclib_client.rs  |   1 -
 .../tests/it/musicbrainz_client.rs                 |   1 -
 crates/chorus-server/tests/it/e2e.rs               |   1 -
 crates/chorus-server/tests/it/import.rs            |   1 -
 crates/chorus-server/tests/it/read_only.rs         |   1 -
 crates/chorus-server/tests/it/sinks.rs             |   1 -
 crates/chorus-subsonic/tests/it/http.rs            |   1 -
 docs/DEBT.md                                       | 366 ++++++++-------------
 docs/debt-baseline.json                            |   4 +-
 55 files changed, 135 insertions(+), 288 deletions(-)

### 241a2915 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 551 +++++++++++++++++++++++++++++++++++++++++++++-----------
 1 file changed, 445 insertions(+), 106 deletions(-)

### 2b2e452a — test: one integration-test binary per crate (tests/it/main.rs) for api, client-core, providers, server, subsonic, lb; snapshot_queries stays separate (process-wide tracing subscriber)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/tests/{ => it}/accounts.rs       |   3 +-
 crates/chorus-api/tests/{ => it}/admin.rs          |   3 +-
 crates/chorus-api/tests/{ => it}/auth.rs           |   3 +-
 crates/chorus-api/tests/{ => it}/common/mod.rs     |   0
 crates/chorus-api/tests/{ => it}/connect.rs        |   0
 crates/chorus-api/tests/{ => it}/copy_pins.rs      |   3 +-
 crates/chorus-api/tests/{ => it}/curation.rs       |   3 +-
 crates/chorus-api/tests/{ => it}/edits.rs          |   3 +-
 crates/chorus-api/tests/{ => it}/journal.rs        |   3 +-
 crates/chorus-api/tests/{ => it}/layers.rs         |   0
 crates/chorus-api/tests/{ => it}/library.rs        |   0
 crates/chorus-api/tests/{ => it}/library_dirs.rs   |   3 +-
 crates/chorus-api/tests/{ => it}/library_model.rs  |   3 +-
 crates/chorus-api/tests/{ => it}/likes.rs          |   3 +-
 crates/chorus-api/tests/{ => it}/links.rs          |   3 +-
 crates/chorus-api/tests/it/main.rs                 |  38 ++
 crates/chorus-api/tests/{ => it}/modes.rs          |   3 +-
 crates/chorus-api/tests/{ => it}/openapi.rs        |   4 +-
 crates/chorus-api/tests/{ => it}/ownership.rs      |   3 +-
 crates/chorus-api/tests/{ => it}/pairing.rs        |   3 +-
 crates/chorus-api/tests/{ => it}/password.rs       |   3 +-
 crates/chorus-api/tests/{ => it}/per_user.rs       |   3 +-
 crates/chorus-api/tests/{ => it}/playlists.rs      |   3 +-
 crates/chorus-api/tests/{ => it}/plays.rs          |   3 +-
 crates/chorus-api/tests/{ => it}/scopes.rs         |   3 +-
 crates/chorus-api/tests/{ => it}/settings.rs       |   3 +-
 crates/chorus-api/tests/{ => it}/sync.rs           |   0
 crates/chorus-api/tests/{ => it}/wire_parity.rs    |   0
 crates/chorus-api/tests/snapshot_queries.rs        |   2 +-
 crates/chorus-client-core/tests/{ => it}/admin.rs  |   3 +-
 crates/chorus-client-core/tests/{ => it}/audio.rs  |   3 +-
 .../chorus-client-core/tests/{ => it}/catalog.rs   |   3 +-
 crates/chorus-client-core/tests/{ => it}/client.rs |   3 +-
 .../chorus-client-core/tests/{ => it}/connect.rs   |   3 +-
 .../chorus-client-core/tests/{ => it}/explore.rs   |   3 +-
 crates/chorus-client-core/tests/{ => it}/layers.rs |   3 +-
 crates/chorus-client-core/tests/{ => it}/lyrics.rs |   3 +-
 crates/chorus-client-core/tests/it/main.rs         |  26 +
 crates/chorus-client-core/tests/{ => it}/parity.rs |   3 +-
 .../chorus-client-core/tests/{ => it}/per_user.rs  |   3 +-
 .../chorus-client-core/tests/{ => it}/playlists.rs |   3 +-
 crates/chorus-client-core/tests/{ => it}/plays.rs  |   3 +-
 .../chorus-client-core/tests/{ => it}/session.rs   |   3 +-
 .../tests/{ => it}/support/mod.rs                  |   0
 crates/chorus-client-core/tests/{ => it}/sync.rs   |   3 +-
 .../chorus-client-core/tests/{ => it}/tui_deps.rs  |   0
 crates/chorus-client-core/tests/{ => it}/writes.rs |   3 +-
 crates/chorus-lb/tests/{ => it}/http.rs            |   0
 crates/chorus-lb/tests/it/main.rs                  |  13 +
 crates/chorus-lb/tests/layers.rs                   |   5 -
 .../tests/{ => it}/bounded_answers.rs              |   3 +-
 .../chorus-providers/tests/{ => it}/lastfm_sink.rs |   5 +-
 .../tests/{ => it}/listenbrainz_sink.rs            |   3 +-
 .../tests/{ => it}/lrclib_client.rs                |   3 +-
 crates/chorus-providers/tests/it/main.rs           |  15 +
 crates/chorus-providers/tests/{ => it}/mock/mod.rs |   0
 .../tests/{ => it}/musicbrainz_client.rs           |   3 +-
 crates/chorus-server/tests/{ => it}/e2e.rs         |   3 +-
 crates/chorus-server/tests/{ => it}/import.rs      |   0
 crates/chorus-server/tests/it/main.rs              |  15 +
 crates/chorus-server/tests/{ => it}/read_only.rs   |   0
 crates/chorus-server/tests/{ => it}/sinks.rs       |   3 +-
 crates/chorus-subsonic/tests/{ => it}/http.rs      |   0
 crates/chorus-subsonic/tests/it/main.rs            |  13 +
 crates/chorus-subsonic/tests/layers.rs             |   5 -
 docs/CONTRIBUTING.md                               |   3 +-
 docs/DEBT.md                                       | 650 +++++++++------------
 docs/INDEX.md                                      |   2 +-
 docs/debt-baseline.json                            |   2 +-
 docs/design/OPENAPI.md                             |   3 +-
 70 files changed, 452 insertions(+), 472 deletions(-)

### e75a40e5 — Merge synced lyrics (C2): scanner, services, LRCLIB, native + Subsonic routes, client-core, TUI

- Author: alneb
- Date: 2026-12-11

### fcf99286 — perf(store): WriteTx::record dedups with a HashSet (was Vec::contains, quadratic in changes per transaction; research/16 #1)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/change.rs |  4 ++--
 crates/chorus-store/src/write.rs   | 10 ++++++++--
 2 files changed, 10 insertions(+), 4 deletions(-)

### da375764 — docs(index): research/16

- Author: alneb
- Date: 2026-12-11

 docs/INDEX.md | 2 ++
 1 file changed, 2 insertions(+)

### 32c3934f — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 77 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 72 insertions(+), 5 deletions(-)

### c450066e — feat(ratings): a song's star rating wins over love/hate (G-143): 5★ love, 1★ hate, 2–4★ clear; native API and Subsonic share Scrobbles::rate_recording

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/per_user.rs            | 11 ++++++-
 crates/chorus-api/tests/journal.rs           |  9 +++---
 crates/chorus-api/tests/per_user.rs          | 33 +++++++++++++++++++++
 crates/chorus-domain/src/rating.rs           | 14 ++++-----
 crates/chorus-services/src/scrobble/likes.rs | 44 ++++++++++++++++------------
 crates/chorus-subsonic/src/lib.rs            |  4 +--
 crates/chorus-subsonic/tests/http.rs         | 14 ++++-----
 docs/GAPS.md                                 |  8 ++---
 docs/design/SCROBBLES.md                     |  3 +-
 9 files changed, 96 insertions(+), 44 deletions(-)

### b32e11c3 — docs(perf): cold static performance review

- Author: alneb
- Date: 2026-12-11

 docs/research/16-perf-static-review.md | 513 +++++++++++++++++++++++++++++++++
 1 file changed, 513 insertions(+)

### 27c8d1aa — fix(domain): drop orphan combining marks in name keys (key::tests::idempotent failed on "I.¯A["); regression test

- Author: alneb
- Date: 2026-12-11

 crates/chorus-domain/src/key.rs | 18 +++++++++++++++++-
 1 file changed, 17 insertions(+), 1 deletion(-)

### 5db73ee3 — debt: docs/scripts/debt.py measures the debt into a generated docs/DEBT.md; the gate ratchets it (G-110, first slice)

- Author: alneb
- Date: 2026-12-11

 docs/DEBT.md            | 547 ++++++++++++++++++++++++++++++++++++++++++++++++
 docs/INDEX.md           |   3 +
 docs/debt-baseline.json |  10 +
 docs/scripts/debt.py    | 308 +++++++++++++++++++++++++++
 docs/scripts/gate.sh    |   2 +
 5 files changed, 870 insertions(+)

### 1867a7f3 — fix(tui): clippy match_same_arms in the lyrics test helper

- Author: alneb
- Date: 2026-12-11

 crates/chorus-tui/src/ui/views.rs | 3 +--
 1 file changed, 1 insertion(+), 2 deletions(-)

### fb3290d1 — docs(build): measured before/after; the bottleneck is 28 test crates, not linking

- Author: alneb
- Date: 2026-12-11

 docs/REFACTOR-build-setup.md | 23 +++++++++++++++++------
 1 file changed, 17 insertions(+), 6 deletions(-)

### 09b8cc69 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 109 +++++++++++++++++++++++++++++++++++++++++++++++---------
 1 file changed, 92 insertions(+), 17 deletions(-)

### 4e5a94df — Merge the phase B discovery design (research/13, DISCOVERY.md, G-160–G-189)

- Author: alneb
- Date: 2026-12-11

### 7b14cbbd — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 138 +++++++++++++++++++++++++++++++++++++-------------------
 1 file changed, 92 insertions(+), 46 deletions(-)

### 534c4637 — docs(discovery): DISCOVERY.md (phase B design applying the owner's answers: extractor sidecar with canary + rollback, remote hits, 25 GB cache, owning = library file, local catalogue, merged search and the search-quality target, real discovery without charts, LB playlists, B0–B12); G-160–G-189 registered, G-142 done; ROADMAP §B, INDEX, CREDITS

- Author: alneb
- Date: 2026-12-11

 docs/CREDITS.md          |   10 +
 docs/GAPS.md             |   51 ++-
 docs/INDEX.md            |    3 +
 docs/ROADMAP.md          |   80 ++--
 docs/design/DISCOVERY.md | 1039 ++++++++++++++++++++++++++++++++++++++++++++++
 5 files changed, 1148 insertions(+), 35 deletions(-)

### ffdaae1d — Merge the tag writer / renamer / reorganiser design (TAGS-AND-RENAMER.md, research/15, G-190–G-199)

- Author: alneb
- Date: 2026-12-11

### b2abebec — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 237 ++++++++++++++++++++++++++++++++++----------------------
 1 file changed, 143 insertions(+), 94 deletions(-)

### 63205315 — docs: ROADMAP, INDEX and CREDITS for the tag writer and reorganiser design (manual tag writes, G-196 playlist toggle)

- Author: alneb
- Date: 2026-12-11

 docs/CREDITS.md |  2 ++
 docs/INDEX.md   |  3 +++
 docs/ROADMAP.md | 13 +++++++++++--
 3 files changed, 16 insertions(+), 2 deletions(-)

### d6bb3b48 — docs(design): TAGS-AND-RENAMER, the tag writer, renamer and reorganiser; gaps G-190–G-199

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md                    |  30 ++-
 docs/design/TAGS-AND-RENAMER.md | 532 ++++++++++++++++++++++++++++++++++++++++
 2 files changed, 553 insertions(+), 9 deletions(-)

### 4272692f — Merge main into lyrics (doc conflicts: kept both sides; GAPS tables regenerated)

- Author: alneb
- Date: 2026-12-11

### 817a9243 — docs(discovery): B0 survey (research/13): discovery methods, LB playlists and tuna's F8, sources, yt-dlp updates, remote-query measurement of the Spotify Parquet mirror, search-quality baseline

- Author: alneb
- Date: 2026-12-11

 docs/research/13-discovery.md | 653 ++++++++++++++++++++++++++++++++++++++++++
 1 file changed, 653 insertions(+)

### 54652aa1 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 33 +++++++++++++++++++++++++++++----
 1 file changed, 29 insertions(+), 4 deletions(-)

### 697f32fa — docs(shuffle): owner's answers in SHUFFLE.md (skip/completion factor, main-artist exclusion, all-excluded plays in order); link from ROADMAP, INDEX, CONNECT; credits

- Author: alneb
- Date: 2026-12-11

 docs/CREDITS.md        |   2 +
 docs/INDEX.md          |   3 ++
 docs/ROADMAP.md        |   5 ++-
 docs/design/CONNECT.md |   7 ++--
 docs/design/SHUFFLE.md | 108 ++++++++++++++++++++-----------------------------
 5 files changed, 56 insertions(+), 69 deletions(-)

### f4f1a15e — docs(research): 15, prior art for the tag writer, renamer and reorganiser; the owner's layout measured

- Author: alneb
- Date: 2026-12-11

 docs/research/15-tag-writing-renaming.md | 263 +++++++++++++++++++++++++++++++
 1 file changed, 263 insertions(+)

### 054fd650 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 26 ++++++++++++++++++++++----
 1 file changed, 22 insertions(+), 4 deletions(-)

### 18b592dc — docs(gaps): register the shuffle design's G-150–G-156

- Author: alneb
- Date: 2026-12-11

 docs/GAPS.md | 19 +++++++++++++------
 1 file changed, 13 insertions(+), 6 deletions(-)

### deb52ce8 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 27 ++++++++++++++++++++++-----
 1 file changed, 22 insertions(+), 5 deletions(-)

### e9e3918a — docs(shuffle): SHUFFLE.md draft as written when the agent was stopped (registry/ROADMAP/INDEX left)

- Author: alneb
- Date: 2026-12-11

 docs/design/SHUFFLE.md | 728 +++++++++++++++++++++++++++++++++++++++++++++++++
 1 file changed, 728 insertions(+)

### 6a06b9c6 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 339 +++++++++++++++++++++++++++++++++++++++++++++++---------
 1 file changed, 289 insertions(+), 50 deletions(-)

### 266cd26c — docs(shuffle): prior-art survey for the shuffle algorithms (research/14)

- Author: alneb
- Date: 2026-12-11

 docs/research/14-shuffle.md | 211 ++++++++++++++++++++++++++++++++++++++++++++
 1 file changed, 211 insertions(+)

### 5627aef1 — test(api,subsonic): HTTP tests for the lyrics route, getLyricsBySongId and getLyrics

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/tests/library_model.rs | 52 ++++++++++++++++++++++++++++++++
 crates/chorus-subsonic/tests/http.rs     | 47 ++++++++++++++++++++++++++++-
 2 files changed, 98 insertions(+), 1 deletion(-)

### 89400ef0 — merge: fast first sync (batched snapshot pages, pipelined 500-row pages, put_many, progressive TUI library) (session 012)

- Author: alneb
- Date: 2026-12-11

### b5ca2046 — merge: owner answers (read-only flag locks the setting, playlist ownership transfer, deleted-before display text; G-093 → G-129–G-131) (session 012)

- Author: alneb
- Date: 2026-12-11

### 58a4cfe3 — docs(perf): first sync before/after (snapshot pages, whole sync, first albums on screen, second start)

- Author: alneb
- Date: 2026-12-11

 docs/design/MIRROR.md |  2 +-
 docs/design/PERF.md   | 41 +++++++++++++++++++++++++++++++++++++++++
 2 files changed, 42 insertions(+), 1 deletion(-)

### 5b455a81 — docs(scrobbles): how a client shows an import's "deleted before" count; the web import page is G-093

- Author: alneb
- Date: 2026-12-11

 docs/design/SCROBBLES.md | 3 ++-
 1 file changed, 2 insertions(+), 1 deletion(-)

### 7fb20554 — feat(playlists): the owner hands a playlist over (PUT /api/playlists/{id}/owner); scanned playlists stay the oldest admin's

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/playlists.rs   |  3 +-
 crates/chorus-api/src/settings.rs    |  9 ++--
 crates/chorus-api/tests/ownership.rs |  1 +
 crates/chorus-api/tests/playlists.rs |  6 ++-
 crates/chorus-store/src/playlist.rs  | 17 ++++---
 docs/CREDITS.md                      |  2 +
 docs/GAPS.md                         |  8 ++--
 docs/api/openapi.json                | 91 ++++++++++++++++++++++++++++++++++++
 docs/design/API-SURFACE.md           | 17 +++++++
 docs/design/SETTINGS.md              |  6 ++-
 web/src/lib/api/schema.ts            | 79 +++++++++++++++++++++++++++++++
 11 files changed, 221 insertions(+), 18 deletions(-)

### d1dbff2c — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 26 ++++++++++++++++++++++----
 1 file changed, 22 insertions(+), 4 deletions(-)

### 734f0043 — docs(audit): ROADMAP carries the owner's order (debt first, shuffle + queue, offline, sort, recent/most played, smart playlists; B designed in parallel) and the vanilla parity list

- Author: alneb
- Date: 2026-12-11

 docs/ROADMAP.md | 45 ++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 42 insertions(+), 3 deletions(-)

### 9f0d7f9a — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 47 ++++++++++++++++++++++++++++++++++++++++-------
 1 file changed, 40 insertions(+), 7 deletions(-)

### a5679a53 — docs(audit): owner-request audit; G-110–G-143 registered; answers written back (MIRROR, SCROBBLES, API-LIBRARY-MODEL, SCHEMA-AUDIT, TUI)

- Author: alneb
- Date: 2026-12-11

 docs/AUDIT-owner-requests.md     | 263 +++++++++++++++++++++++++++++++++++++++
 docs/GAPS.md                     |  66 +++++++---
 docs/INDEX.md                    |   2 +
 docs/design/API-LIBRARY-MODEL.md |   8 +-
 docs/design/IDENTITY.md          |   4 +-
 docs/design/MIRROR.md            |  10 +-
 docs/design/SCHEMA-AUDIT.md      |   4 +
 docs/design/SCROBBLES.md         |  20 +--
 docs/design/SINKS-IMPORTS.md     |   4 +-
 docs/design/TUI.md               |   8 +-
 10 files changed, 354 insertions(+), 35 deletions(-)

### 60799600 — test: assert_eq on empty lyrics (clippy assert_is_empty)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/tests/lyrics.rs | 2 +-
 crates/chorus-store/src/lyrics.rs         | 6 +++---
 crates/chorus-tui/src/ui/views.rs         | 2 +-
 3 files changed, 5 insertions(+), 5 deletions(-)

### 09e7c7ba — feat(api): lyrics in the OpenAPI snapshot and the web client types

- Author: alneb
- Date: 2026-12-11

 docs/api/openapi.json     | 245 ++++++++++++++++++++++++++++++++++++++++++++++
 web/src/lib/api/schema.ts | 118 ++++++++++++++++++++++
 2 files changed, 363 insertions(+)

### 4da0bf2b — docs: first sync speed and progressive display (MIRROR), credits, tui-demo --work keeps the mirror

- Author: alneb
- Date: 2026-12-11

 docs/CREDITS.md          |  2 ++
 docs/design/MIRROR.md    | 20 ++++++++++++++++++++
 docs/scripts/tui-demo.sh |  4 +++-
 3 files changed, 25 insertions(+), 1 deletion(-)

### 573926a0 — perf(client-core): put_many writes a snapshot page in three statements

- Author: alneb
- Date: 2026-12-11

 crates/chorus-client-core/src/mirror.rs | 65 ++++++++++++++++++++++++---------
 crates/chorus-client-core/src/sync.rs   |  8 +---
 2 files changed, 49 insertions(+), 24 deletions(-)

### 2446dfb9 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 30 ++++++++++++++++++++++++------
 1 file changed, 24 insertions(+), 6 deletions(-)

### f0536a32 — docs(art): owner decided embedded cover always wins, even over a larger sidecar

- Author: alneb
- Date: 2026-12-11

 docs/design/COVER-ART.md | 13 +++++++------
 1 file changed, 7 insertions(+), 6 deletions(-)

### f48ee080 — docs: history

- Author: alneb
- Date: 2026-12-11

 docs/HISTORY.md | 171 +++++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 156 insertions(+), 15 deletions(-)

### 24041c42 — merge: embedded cover art + server art cache, ?size= thumbnails (session 012)

- Author: alneb
- Date: 2026-12-11

### 1706a36b — style: rustfmt the files main brought in unformatted (settings, chorus-lb, scrobble likes, tests)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/settings.rs            | 4 +++-
 crates/chorus-lb/src/audioscrobbler.rs       | 2 +-
 crates/chorus-lb/src/lib.rs                  | 2 +-
 crates/chorus-lb/src/listenbrainz.rs         | 2 +-
 crates/chorus-server/tests/import.rs         | 2 +-
 crates/chorus-services/src/model.rs          | 4 +++-
 crates/chorus-services/src/scrobble/likes.rs | 7 ++++++-
 crates/chorus-subsonic/tests/http.rs         | 5 ++++-
 8 files changed, 20 insertions(+), 8 deletions(-)

### 7a9c14bf — fix(services): clippy pedantic on the lyrics scan (LyricsKey enum, let-else, scanner stage doc)

- Author: alneb
- Date: 2026-12-11

 crates/chorus-services/src/lyrics.rs       | 10 +++++-----
 crates/chorus-services/src/lyrics_fetch.rs |  2 ++
 crates/chorus-services/src/rawtags.rs      | 32 ++++++++++++++++++++----------
 crates/chorus-services/src/scanner.rs      |  4 ++--
 4 files changed, 30 insertions(+), 18 deletions(-)

### cf16fa8b — wip(tui): syncing line in the Library header, progressive reload, render test

- Author: alneb
- Date: 2026-12-11

 crates/chorus-tui/src/services.rs | 13 +++++++++-
 crates/chorus-tui/src/ui/views.rs | 50 ++++++++++++++++++++++++++++++++++++---
 crates/chorus-tui/tests/render.rs | 24 +++++++++++++++++--
 3 files changed, 81 insertions(+), 6 deletions(-)

### 42bd7230 — style: rustfmt the snapshot batching

- Author: alneb
- Date: 2026-12-11

 crates/chorus-api/src/catalog.rs         | 40 ++++++++++++++++++++++++--------
 crates/chorus-api/src/snapshot.rs        | 18 ++++++++------
 crates/chorus-client-core/src/catalog.rs |  6 ++++-
 crates/chorus-client-core/src/sync.rs    | 10 +++++---
 crates/chorus-store/src/browse.rs        |  6 ++---
 crates/chorus-store/src/catalog.rs       |  6 ++++-
 6 files changed, 61 insertions(+), 25 deletions(-)

### f5c89720 — merge: main into the cover-art branch (GAPS status table regenerated, both doc trailers kept)

- Author: alneb
- Date: 2026-12-10

### fec92e41 — wip(client-core): SyncView::synced (generation moves mid-snapshot now); progress test

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/src/session.rs   | 8 ++++++++
 crates/chorus-client-core/tests/explore.rs | 4 ++--
 crates/chorus-client-core/tests/session.rs | 4 ++--
 3 files changed, 12 insertions(+), 4 deletions(-)

### fa0aa9bd — test(services): the scan's lyrics fixture uses the test store with a library dir

- Author: alneb
- Date: 2026-12-10

 crates/chorus-services/src/scanner/lyrics_tests.rs | 27 +++++++++++-----------
 1 file changed, 13 insertions(+), 14 deletions(-)

### 6b955a87 — wip(client-core): pipelined 500-row snapshot pages, one-statement refs, SnapshotProgress per page

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/src/catalog.rs |  11 +-
 crates/chorus-client-core/src/client.rs  |   7 +-
 crates/chorus-client-core/src/mirror.rs  |  22 ++--
 crates/chorus-client-core/src/session.rs |  52 ++++++++-
 crates/chorus-client-core/src/sync.rs    | 176 +++++++++++++++++++++++++++----
 crates/chorus-client-core/tests/sync.rs  |  36 ++++++-
 6 files changed, 262 insertions(+), 42 deletions(-)

### 55676154 — wip(api): openapi and web types for SnapshotPage

- Author: alneb
- Date: 2026-12-10

 docs/api/openapi.json     | 1682 ++++++++++++++++++++++-----------------------
 web/src/lib/api/schema.ts |  275 ++++----
 2 files changed, 986 insertions(+), 971 deletions(-)

### d5c935a7 — wip: playlist ownership transfer (store, services, API, client-core); gates pending

- Author: alneb
- Date: 2026-12-10

 ...d2aa1e52dd9186fffe9a7aa8867166da2efe6aa805.json | 12 +++
 ...cc1b9453964c1eb2ccf46a452d996fc890669e3741.json | 12 +++
 ...86bf6ac5ce089e355eb957aefe46a3630dc8f4d14c.json | 21 +++++
 crates/chorus-api/src/lib.rs                       |  1 +
 crates/chorus-api/src/playlists.rs                 | 47 +++++++++--
 crates/chorus-api/tests/playlists.rs               | 30 +++++++
 crates/chorus-client-core/src/playlists.rs         |  9 ++-
 crates/chorus-client-core/tests/layers.rs          |  2 +
 crates/chorus-client-core/tests/playlists.rs       |  2 +
 crates/chorus-services/src/playlists.rs            |  2 +
 crates/chorus-services/src/scans.rs                | 20 +++++
 crates/chorus-store/src/playlist.rs                | 94 ++++++++++++++++++++++
 crates/chorus-wire/src/playlists.rs                |  7 ++
 docs/design/CLIENT-CORE.md                         |  2 +
 14 files changed, 253 insertions(+), 8 deletions(-)

### 54695650 — style: rustfmt the lyrics changes

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/src/session.rs           |  2 +-
 crates/chorus-client-core/tests/parity.rs          |  5 +++-
 crates/chorus-providers/src/lrclib.rs              |  5 +++-
 crates/chorus-providers/tests/lrclib_client.rs     |  8 ++----
 crates/chorus-services/src/lyrics.rs               | 11 +++-----
 crates/chorus-services/src/lyrics_fetch.rs         | 33 ++++++++++++++++++----
 crates/chorus-services/src/model.rs                |  4 ++-
 crates/chorus-services/src/rawtags.rs              |  2 +-
 crates/chorus-services/src/scanner.rs              | 14 +++++++--
 crates/chorus-services/src/scanner/lyrics_tests.rs |  5 +++-
 crates/chorus-store/src/lib.rs                     |  4 +--
 crates/chorus-store/src/library_dir.rs             |  7 +++--
 crates/chorus-store/src/lyrics.rs                  | 20 ++++++-------
 crates/chorus-subsonic/src/lyrics.rs               |  7 +++--
 crates/chorus-tui/src/ui/views.rs                  |  8 +++++-
 crates/chorus-wire/src/lyrics.rs                   | 11 ++++----
 16 files changed, 95 insertions(+), 51 deletions(-)

### 8e7cdd25 — refactor(server): forwarded_for and open_caches helpers keep serve() under clippy's line limit

- Author: alneb
- Date: 2026-12-10

 crates/chorus-server/src/main.rs | 46 ++++++++++++++++++++++++++++------------
 1 file changed, 32 insertions(+), 14 deletions(-)

### 72040798 — wip(api): snapshot pages built in one batch per page, SnapshotPage with a total, cap 500, statement-count test

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/catalog.rs            | 191 +++++++++++++++++++++-------
 crates/chorus-api/src/snapshot.rs           |  78 +++++++-----
 crates/chorus-api/tests/snapshot_queries.rs |  99 ++++++++++++++
 crates/chorus-services/src/catalog.rs       |  30 +++--
 crates/chorus-wire/src/sync.rs              |  16 +++
 5 files changed, 321 insertions(+), 93 deletions(-)

### 4fddaab8 — wip(store): batched detail reads for the snapshot pages (fixed statements per page)

- Author: alneb
- Date: 2026-12-10

 ...b126bdd6fb7f527ded3551a006f221990241a8e271.json |  38 ++
 ...365b15fbd2887522f554c9b7e657727c25143eccd0.json |  26 --
 ...388d498e75f40be06c5dff5e3faeadb15e2a83de6a.json |  26 --
 ...fd0147236d55f3badd99acb6a2a3dec00ee41cbf0c.json |  21 +
 ...328ae9df980976c66a6700d5827c1b332b4f9ae7d.json} |  24 +-
 ...2abd97005563e174961121a7925f26d8805755698.json} |  29 +-
 ...b8361f839fe07879699547f96212b173fe1bb92ac.json} |  26 +-
 ...9a9bce27d4f1c86ffa7ce029a745325bcaa0bdd652.json |  21 +
 ...28759f7c5d2a75e8a76c1c06d1d7849ce67d47bb14.json |  38 ++
 ...eb4353e4f4f9b947a980b7518251fbc078271a747.json} |  42 +-
 ...c09945300f9ae71f50be933faed679cea44f35b7aa.json |  21 +
 ...45fcc4153cdcddc50b0749fdcb89655bd8d7b77894.json |  38 --
 ...c6adf7d53007e9537f186060299e2840373d242251.json |  38 ++
 ...386471ac3fa492d43f8973dbc417ce8e41dce4bb4.json} |  60 ++-
 ...e826632dc9243ffbfa5d9164baffb54d26e540646.json} |  32 +-
 ...4a83a07c5350fa2b40e39d22ca45f61d1dc79499e.json} |   4 +-
 ...e492369b46620150fb838e72f72f5532c4535cb69.json} |  30 +-
 ...3221f7be593ba7c8c082c18b0450aa1f3e5325835.json} |  26 +-
 ...3c66b259e17bbe5e40de1372f2bd97839bf79ba92.json} |  30 +-
 ...9102196efabb45a6015aadd2057f804d341d71173.json} |  32 +-
 ...3fe373a0b05704d0b7e696e7312986eddd94802aca.json |  50 +++
 ...85b2594e9a330fa1b35664e7e11892bc22a0757965.json |  21 +
 crates/chorus-store/src/browse.rs                  | 172 ++++----
 crates/chorus-store/src/catalog.rs                 | 486 ++++++++++++++-------
 crates/chorus-store/src/copy_pin.rs                |  30 +-
 25 files changed, 918 insertions(+), 443 deletions(-)

### 548447ac — wip(docs): lyrics as built

- Author: alneb
- Date: 2026-12-10

 docs/ARCHITECTURE.md       | 11 +++++----
 docs/CREDITS.md            |  3 +++
 docs/GAPS.md               |  5 ++--
 docs/ROADMAP.md            |  3 ++-
 docs/design/CLIENT-CORE.md |  4 ++++
 docs/design/LYRICS.md      | 57 +++++++++++++++++++++++++++++++---------------
 docs/design/SUBSONIC.md    |  3 +++
 docs/design/TUI.md         | 15 ++++++++----
 8 files changed, 71 insertions(+), 30 deletions(-)

### d16374fd — wip(tui): synced lyrics on Now playing

- Author: alneb
- Date: 2026-12-10

 crates/chorus-tui/src/app.rs      |  41 +++++++++++++
 crates/chorus-tui/src/event.rs    |   6 ++
 crates/chorus-tui/src/services.rs |  10 +++
 crates/chorus-tui/src/ui/views.rs | 124 +++++++++++++++++++++++++++++++++++---
 crates/chorus-tui/tests/render.rs |  15 ++++-
 5 files changed, 187 insertions(+), 9 deletions(-)

### c94b5d69 — wip(server): lyrics wiring (LRCLIB task, --lrclib)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-server/src/lib.rs    |   1 +
 crates/chorus-server/src/lyrics.rs | 154 +++++++++++++++++++++++++++++++++++++
 crates/chorus-server/src/main.rs   |  13 +++-
 crates/chorus-server/tests/e2e.rs  |   5 +-
 4 files changed, 170 insertions(+), 3 deletions(-)

### e094019a — wip(client-core): lyrics cache and current line

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/src/cover.rs    |   4 +-
 crates/chorus-client-core/src/lib.rs      |   1 +
 crates/chorus-client-core/src/lyrics.rs   | 120 ++++++++++++++++++++++++++++++
 crates/chorus-client-core/src/session.rs  |   5 ++
 crates/chorus-client-core/tests/layers.rs |   1 +
 crates/chorus-client-core/tests/lyrics.rs |  42 +++++++++++
 crates/chorus-client-core/tests/parity.rs |   1 +
 7 files changed, 172 insertions(+), 2 deletions(-)

### 16088ec3 — wip(api,subsonic): lyrics routes, getLyricsBySongId and getLyrics

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/lib.rs          |   2 +
 crates/chorus-api/src/lyrics.rs       |  44 +++++++++++
 crates/chorus-subsonic/src/lib.rs     |  18 ++++-
 crates/chorus-subsonic/src/lyrics.rs  | 134 ++++++++++++++++++++++++++++++++++
 crates/chorus-subsonic/src/payload.rs |   1 +
 crates/chorus-wire/src/lib.rs         |   1 +
 crates/chorus-wire/src/lyrics.rs      | 128 ++++++++++++++++++++++++++++++++
 7 files changed, 325 insertions(+), 3 deletions(-)

### dded6b61 — wip(services): scan embedded lyrics and .lrc sidecars; lyrics service and LRCLIB fetch

- Author: alneb
- Date: 2026-12-10

 crates/chorus-services/src/lib.rs                  |   2 +
 crates/chorus-services/src/lyrics.rs               | 107 ++++++++++
 crates/chorus-services/src/lyrics_fetch.rs         | 229 ++++++++++++++++++++
 crates/chorus-services/src/model.rs                |   2 +
 crates/chorus-services/src/rawtags.rs              | 147 ++++++++++++-
 crates/chorus-services/src/scanner.rs              | 237 ++++++++++++++++++---
 crates/chorus-services/src/scanner/lyrics_tests.rs | 114 ++++++++++
 7 files changed, 803 insertions(+), 35 deletions(-)

### c0f016d3 — wip(providers): LRCLIB client

- Author: alneb
- Date: 2026-12-10

 crates/chorus-providers/src/lib.rs             |   4 +-
 crates/chorus-providers/src/lrclib.rs          | 178 +++++++++++++++++++++++++
 crates/chorus-providers/tests/lrclib_client.rs |  50 +++++++
 3 files changed, 231 insertions(+), 1 deletion(-)

### 9a3a35f3 — wip(store): lyrics storage (embedded, sidecar, fetched versions; lyrics_lookup), audio-only file counts

- Author: alneb
- Date: 2026-12-10

 ...cf9ff9ed98bc0cdc938d7ee118d719062f3db7777.json} |   4 +-
 ...62808ac8b50f7a6d428bc8277c65f0bf2d62ce3a73.json |  12 +
 ...271cd005950e0638fd221efc828419d07a89e72778.json |  26 ++
 ...49df1b0659909760537588b4bf3d0d661de7e2846.json} |   4 +-
 ...2a04b3e53aa88cde535ff432998988fe237442ef47.json |  12 +
 ...d8354af270f7384c930d827145b71bae224eaa0335.json |  98 +++++
 ...a63763004b1b8b53b59eb36622c685fb4994433b2e.json |  26 ++
 ...f414c0d8db8aff1a4390567fc75dd296702290fa07.json |  12 +
 ...485f75ea646aebc7d88cf87f28afce60f37f9bb9b8.json |  12 +
 ...60032032592e2129c6b0e4e1f7910f35a3dcfec86.json} |   4 +-
 ...10937096269cec3ab20c50775a72cc13f251620ebb.json |  26 ++
 ...04c0eab01eb302bfd51de7c3ef4d95b72cac7fc560.json |  38 ++
 crates/chorus-domain/src/lyrics.rs                 |  16 +
 crates/chorus-domain/src/openapi.rs                |   2 +
 crates/chorus-store/migrations/0001_schema.sql     |  12 +
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/library.rs                 |   4 +-
 crates/chorus-store/src/library_dir.rs             |   4 +-
 crates/chorus-store/src/lyrics.rs                  | 459 +++++++++++++++++++++
 crates/chorus-store/src/merge.rs                   |   1 +
 20 files changed, 764 insertions(+), 10 deletions(-)

### 20d9e018 — wip: --read-only-library locks the mode (server_setting_lock, 409, settings.locked); gates pending

- Author: alneb
- Date: 2026-12-10

 ...9c234e23250880e429453cf76c0e4a5073bccb4ca6.json | 26 ++++++++
 ...4248bd3729b23fcaed4f3cd51362eb3c1f5164a5e3.json | 26 ++++++++
 ...2796a6407b3cdd8c86b81af6913c322780aa8d8205.json | 12 ++++
 ...349dd86d35cdcb7bb71d18abd42922a5cd4119990c.json | 12 ++++
 crates/chorus-api/src/service_call.rs              |  3 +-
 crates/chorus-api/src/settings.rs                  | 19 ++++--
 crates/chorus-api/tests/settings.rs                | 70 ++++++++++++++++++++-
 crates/chorus-domain/src/openapi.rs                |  1 +
 crates/chorus-domain/src/settings.rs               | 56 +++++++++++++++++
 crates/chorus-server/src/admin_cmd.rs              |  9 ++-
 crates/chorus-server/src/main.rs                   | 22 +++++--
 crates/chorus-services/src/error.rs                |  5 ++
 crates/chorus-services/src/settings.rs             |  4 +-
 crates/chorus-store/migrations/0001_schema.sql     |  9 +++
 crates/chorus-store/src/lib.rs                     |  4 ++
 crates/chorus-store/src/merge.rs                   |  6 +-
 crates/chorus-store/src/server_settings.rs         | 71 +++++++++++++++++++---
 crates/chorus-subsonic/src/playlists.rs            |  2 +-
 crates/chorus-wire/src/settings.rs                 | 25 +++++++-
 docs/api/openapi.json                              | 60 +++++++++++++++++-
 docs/design/SETTINGS.md                            | 42 +++++++++++--
 web/src/lib/api/schema.ts                          | 46 ++++++++++++--
 22 files changed, 487 insertions(+), 43 deletions(-)

### e9f36b28 — chore(api): openapi + TS client for the cover size parameter

- Author: alneb
- Date: 2026-12-10

 docs/api/openapi.json     | 33 +++++++++++++++++++++++++++++++++
 web/src/lib/api/schema.ts | 15 +++++++++++++++
 2 files changed, 48 insertions(+)

### a5362b82 — docs(art): COVER-ART.md (precedence, cache, thumbnails, prior art, real-library numbers); API, SUBSONIC, DEPLOY, SETTINGS, ARCHITECTURE, TUI, CREDITS, GAPS G-101/G-102

- Author: alneb
- Date: 2026-12-10

 docs/ARCHITECTURE.md     |   3 +-
 docs/CREDITS.md          |   2 +
 docs/DEPLOY.md           |   4 ++
 docs/GAPS.md             |  14 ++--
 docs/INDEX.md            |   2 +
 docs/design/API.md       |   5 +-
 docs/design/COVER-ART.md | 171 +++++++++++++++++++++++++++++++++++++++++++++++
 docs/design/SETTINGS.md  |   7 +-
 docs/design/SUBSONIC.md  |   3 +-
 docs/design/TUI.md       |   3 +-
 10 files changed, 201 insertions(+), 13 deletions(-)

### 68afb337 — feat(art): serve cover art embedded in audio files, from a server-side art cache

- Author: alneb
- Date: 2026-12-10

 ...fec008134ef74af077d190a5e6a7c6624563310e8f.json |  45 +++
 Cargo.lock                                         |   1 +
 crates/chorus-api/src/lib.rs                       |   2 +
 crates/chorus-api/src/library.rs                   |   5 +-
 crates/chorus-api/tests/common/mod.rs              |   1 +
 crates/chorus-api/tests/connect.rs                 |   1 +
 crates/chorus-api/tests/library.rs                 |   1 +
 crates/chorus-api/tests/sync.rs                    |   1 +
 crates/chorus-client-core/tests/support/mod.rs     |   1 +
 crates/chorus-server/src/lib.rs                    |   6 +-
 crates/chorus-server/src/main.rs                   |  17 +-
 crates/chorus-services/Cargo.toml                  |   2 +
 crates/chorus-services/src/art.rs                  | 342 +++++++++++++++++++++
 crates/chorus-services/src/art/tests.rs            | 317 +++++++++++++++++++
 crates/chorus-services/src/disk_cache.rs           |  88 ++++++
 crates/chorus-services/src/lib.rs                  |   2 +
 crates/chorus-services/src/library.rs              |   8 +-
 crates/chorus-services/src/playback.rs             |  23 +-
 crates/chorus-services/src/transcode.rs            |  40 +--
 crates/chorus-store/src/browse.rs                  |  44 +++
 crates/chorus-store/src/lib.rs                     |   2 +-
 crates/chorus-subsonic/src/lib.rs                  |  15 +-
 crates/chorus-subsonic/tests/http.rs               |   2 +
 crates/chorus-tui/tests/render.rs                  |   1 +
 24 files changed, 897 insertions(+), 70 deletions(-)

### 6c662956 — Merge branch 'main' into worktree-agent-ae19dc76045fd97d7 (cover-art and adapter follow-ups, before the TUI lyrics view)

- Author: alneb
- Date: 2026-12-10

### 011589fd — feat(domain): lyrics parser and model: LRC (stamps in every shape, headers incl. bracketed values, offset, enhanced word timing, BOM/CRLF), plain, instrumental verdict; Version, precedence, sidecar name matching

- Author: alneb
- Date: 2026-12-10

 crates/chorus-domain/src/lib.rs    |   2 +
 crates/chorus-domain/src/lyrics.rs | 875 +++++++++++++++++++++++++++++++++++++
 docs/design/LYRICS.md              |   4 +-
 3 files changed, 879 insertions(+), 2 deletions(-)

### 300c991c — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 140 ++++++++++++++++++++++++++++++++++++++++++++++++++------
 1 file changed, 126 insertions(+), 14 deletions(-)

### bf704dc5 — merge: adapter follow-ups (read-only settings, 409, setRating feelings, deleted_before, chorus-lb behind services) (session 012)

- Author: alneb
- Date: 2026-12-10

### 5d552cd1 — Merge branch 'main' into worktree-agent-ad3605bc848e49473

- Author: alneb
- Date: 2026-12-10

### 3f9c75c3 — docs: the follow-ups as built (settings API flags, 409, setRating feeling, deleted_before, chorus-lb behind services)

- Author: alneb
- Date: 2026-12-10

 docs/GAPS.md              | 16 +++++++++-------
 docs/REFACTOR-services.md | 19 ++++++++++++++++---
 docs/design/SCROBBLES.md  |  5 +++--
 docs/design/SETTINGS.md   | 21 ++++++++++++++-------
 4 files changed, 42 insertions(+), 19 deletions(-)

### 84898ce9 — test(client-core): the stream-quality exemptions state the real reason

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/tests/layers.rs | 8 ++++++--
 1 file changed, 6 insertions(+), 2 deletions(-)

### 090e427b — refactor(lb): chorus-lb reaches the store only through chorus-services

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/tests/layers.rs          |  6 +++---
 crates/chorus-lb/Cargo.toml                |  6 ++++--
 crates/chorus-lb/src/audioscrobbler.rs     |  2 +-
 crates/chorus-lb/src/lib.rs                | 17 +++++++++++++----
 crates/chorus-lb/src/listenbrainz.rs       |  8 ++++----
 crates/chorus-lb/tests/layers.rs           |  5 +++++
 crates/chorus-services/src/model.rs        |  2 +-
 crates/chorus-services/src/per_user.rs     |  6 +++++-
 crates/chorus-services/src/scrobble/mod.rs |  6 ++++++
 9 files changed, 42 insertions(+), 16 deletions(-)

### 7b7b1125 — feat(wire): the listen import report carries deleted_before (tombstoned listens)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-server/src/api_ports.rs |  1 +
 crates/chorus-server/tests/import.rs  | 31 ++++++++++++++++++++++++++++++-
 crates/chorus-wire/src/imports.rs     |  4 ++++
 docs/api/openapi.json                 |  6 ++++++
 web/src/lib/api/schema.ts             |  6 ++++++
 5 files changed, 47 insertions(+), 1 deletion(-)

### 13c17d4a — feat(subsonic): setRating of a song applies Stars::feeling (5 loves, 1 hates)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-services/src/scrobble/likes.rs | 43 ++++++++++++++++++++++++++++
 crates/chorus-subsonic/src/lib.rs            | 23 +++++++++++----
 crates/chorus-subsonic/tests/http.rs         | 34 ++++++++++++++++++++++
 3 files changed, 95 insertions(+), 5 deletions(-)

### 9354e485 — fix(api): a playlist-file sync refused by read-only mode is a 409 naming the setting

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/imports.rs      | 14 +-------------
 crates/chorus-api/src/service_call.rs | 23 ++++++++++++++++++++++-
 crates/chorus-api/tests/admin.rs      | 16 ++++++++++++++++
 3 files changed, 39 insertions(+), 14 deletions(-)

### d4b4e0e7 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 17 +++++++++++++----
 1 file changed, 13 insertions(+), 4 deletions(-)

### c2d64b04 — docs: history, session 012 continuation

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 241 ++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 226 insertions(+), 15 deletions(-)

### 3f18d08e — style(tui): last clippy semicolon and rustfmt after the art merge

- Author: alneb
- Date: 2026-12-10

 crates/chorus-tui/src/ui/views.rs | 3 ++-
 1 file changed, 2 insertions(+), 1 deletion(-)

### 7aeae6ad — feat(api): the admin settings carry library_read_only and playlist_import_at_scan

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/settings.rs          |  6 +++++-
 crates/chorus-api/tests/settings.rs        | 29 ++++++++++++++++++++++++++-
 crates/chorus-domain/src/settings.rs       | 32 ++++++++++++++++++++----------
 crates/chorus-store/src/server_settings.rs |  4 ++--
 crates/chorus-wire/src/settings.rs         | 15 +++++++++++++-
 docs/api/openapi.json                      | 27 +++++++++++++++++++++++--
 web/src/lib/api/schema.ts                  | 19 +++++++++++++++++-
 7 files changed, 113 insertions(+), 19 deletions(-)

### 96a78065 — style(tui): clippy semicolons after the art merge

- Author: alneb
- Date: 2026-12-10

 crates/chorus-tui/src/app.rs      | 2 +-
 crates/chorus-tui/src/ui/views.rs | 2 +-
 2 files changed, 2 insertions(+), 2 deletions(-)

### 2385a794 — merge: TUI cover art fixes (Konsole sixel, fast decode/encode, MPRIS art), lyrics + visualiser space (session 012)

- Author: alneb
- Date: 2026-12-10

### d5ddcb1f — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 144 +++++++++++++++++++++++++++++++++++++++++++-------------
 1 file changed, 112 insertions(+), 32 deletions(-)

### 4dcddf5a — docs(lyrics): design: the owner's library measured, prior art, data model, parse rules, scan, precedence, API, LRCLIB, clients; gaps G-093–G-097

- Author: alneb
- Date: 2026-12-10

 docs/GAPS.md          |  19 ++--
 docs/INDEX.md         |   2 +
 docs/design/LYRICS.md | 254 ++++++++++++++++++++++++++++++++++++++++++++++++++
 3 files changed, 269 insertions(+), 6 deletions(-)

### 06becf30 — docs(tui): cover art - what was wrong (Konsole blacklist, opt-level 0, unbounded work, MPRIS), timings before/after, detection rules; Now playing keeps lyrics and visualiser space; credits

- Author: alneb
- Date: 2026-12-10

 docs/CREDITS.md    |  2 ++
 docs/design/TUI.md | 50 ++++++++++++++++++++++++++++++++++++++++++++------
 2 files changed, 46 insertions(+), 6 deletions(-)

### 1f3b3ae6 — fix(tui): sixel on Konsole with the reason shown, bounded cover work, MPRIS gets the playing cover; lyrics and visualiser space kept on Now playing

- Author: alneb
- Date: 2026-12-10

 crates/chorus-tui/src/app.rs      |  55 +++-
 crates/chorus-tui/src/art.rs      | 563 +++++++++++++++++++++++++++++++++-----
 crates/chorus-tui/src/config.rs   |   4 +-
 crates/chorus-tui/src/main.rs     |  10 +-
 crates/chorus-tui/src/services.rs |   7 +-
 crates/chorus-tui/src/ui/mod.rs   |  87 ++++--
 crates/chorus-tui/src/ui/views.rs | 178 +++++++++---
 crates/chorus-tui/tests/render.rs |   8 +-
 8 files changed, 770 insertions(+), 142 deletions(-)

### d5f85feb — build: opt-level 3 for the image/sixel crates in dev builds (cover decode+encode 1.6 s -> ~0.1 s per 1000 px cover in the debug chorus)

- Author: alneb
- Date: 2026-12-10

 Cargo.toml | 25 +++++++++++++++++++++++++
 1 file changed, 25 insertions(+)

### 181530a6 — fix(client-core): covers decoded at most 1024 px, cached with their real extension, load timings logged; MPRIS art as an encoded file:// URL

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/src/cover.rs      | 170 ++++++++++++++++++++++++----
 crates/chorus-client-core/src/media_keys.rs |  50 ++++++--
 2 files changed, 189 insertions(+), 31 deletions(-)

### febd5134 — style: rustfmt chorus-tui and chorus-client-core (main wasn't fmt-clean after session 012; the gate checks it)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/src/accent.rs    |  3 ++-
 crates/chorus-client-core/src/explore.rs   | 12 ++++--------
 crates/chorus-client-core/src/lib.rs       | 12 ++++++------
 crates/chorus-client-core/src/search.rs    |  5 +----
 crates/chorus-client-core/tests/explore.rs |  5 ++---
 crates/chorus-tui/src/action.rs            |  5 ++++-
 crates/chorus-tui/src/event.rs             | 26 +++++++++++++++++++++-----
 crates/chorus-tui/src/page.rs              | 24 ++++++++++++++++++++----
 crates/chorus-tui/src/ui/overlay.rs        | 13 +++++++++----
 9 files changed, 69 insertions(+), 36 deletions(-)

### 9ce3031f — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 210 ++++++++++++++++++++++++++++++++++++++++++++++++--------
 1 file changed, 182 insertions(+), 28 deletions(-)

### 3c4f5941 — refactor(subsonic): getAlbumList2 in its own function (dispatch over clippy's 100-line limit after the merge)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-subsonic/src/lib.rs | 49 +++++++++++++++++++++------------------
 1 file changed, 26 insertions(+), 23 deletions(-)

### 34ac2bca — merge: services refactor (adapters reach the store only through chorus-services) + device keys set their own stream quality (session 012)

- Author: alneb
- Date: 2026-12-10

### d43ee627 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 201 ++++++++++++++++++++++++++++++++++++++++++++++++++------
 1 file changed, 180 insertions(+), 21 deletions(-)

### d3367a49 — feat(api): a device key may read and set its own device's stream quality (owner, session 012)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/accounts.rs   | 82 +++++++++++++++++++++++++++++--------
 crates/chorus-api/tests/settings.rs | 43 +++++++++++++++++--
 docs/api/openapi.json               | 22 +++++++---
 docs/design/SETTINGS.md             |  9 +++-
 docs/design/TUI.md                  |  3 +-
 web/src/lib/api/schema.ts           | 16 +++++---
 6 files changed, 139 insertions(+), 36 deletions(-)

### c7338790 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 168 ++++++++++++++++++++++++++++++++++++++++++++++++--------
 1 file changed, 145 insertions(+), 23 deletions(-)

### 431e3c3a — merge: gap registry, read-only library mode + scan-time import, new checks, scrobble answers (session 012)

- Author: alneb
- Date: 2026-12-10

### 2a0ea8d9 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 164 +++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 158 insertions(+), 6 deletions(-)

### 43ab4950 — feat(scrobbles): listen tombstones (Q15), MusicBrainz lookups on by default (Q17), text links upgraded by a later MBID/ISRC (Q28), the 5-love/1-hate rating rule (Q16, adapter wiring pending)

- Author: alneb
- Date: 2026-12-10

 ...71c4f4d9d6bb5c25feccad3508ff240204099928d8.json | 50 ++++++++++++
 ...33c4b64f7d854f9b0924859906364eee8475c1e157.json | 12 +++
 ...bb4c05b1a16662b8e81df9cfbef5f9715abf4ab64.json} | 20 ++++-
 crates/chorus-api/tests/likes.rs                   |  2 +-
 crates/chorus-domain/src/link.rs                   | 19 +++++
 crates/chorus-domain/src/listen.rs                 | 37 +++++++++
 crates/chorus-domain/src/rating.rs                 | 20 +++++
 crates/chorus-server/src/import.rs                 |  7 +-
 crates/chorus-server/src/listens_cmd.rs            |  2 +-
 crates/chorus-server/src/main.rs                   |  2 +-
 crates/chorus-server/src/musicbrainz.rs            | 51 ++++++++++--
 crates/chorus-server/tests/e2e.rs                  |  3 +
 crates/chorus-server/tests/sinks.rs                |  2 +-
 crates/chorus-services/src/scrobble/mod.rs         | 11 ++-
 crates/chorus-services/src/scrobble/musicbrainz.rs |  4 +-
 crates/chorus-services/src/scrobble/tests.rs       | 25 +++++-
 crates/chorus-store/migrations/0001_schema.sql     | 14 ++++
 crates/chorus-store/src/like.rs                    |  2 +-
 crates/chorus-store/src/scrobble.rs                | 94 ++++++++++++++++++----
 crates/chorus-store/src/sink.rs                    |  2 +-
 docs/DEPLOY.md                                     |  7 +-
 docs/GAPS.md                                       | 16 ++--
 docs/design/SCROBBLES.md                           | 12 +--
 23 files changed, 359 insertions(+), 55 deletions(-)

### 93324785 — Merge branch 'main' into services-refactor

- Author: alneb
- Date: 2026-12-10

### df851994 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 39 +++++++++++++++++++++++++++++++--------
 1 file changed, 31 insertions(+), 8 deletions(-)

### 6e65e689 — feat(tui): cover column hides itself below 90 columns; c shows or hides it (owner, session 012)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-tui/src/action.rs   |  2 ++
 crates/chorus-tui/src/app.rs      | 21 +++++++++++++++++++++
 crates/chorus-tui/src/ui/mod.rs   | 15 +++++++++++----
 crates/chorus-tui/tests/render.rs | 27 ++++++++++++++++++++++++++-
 docs/design/TUI.md                |  3 +++
 5 files changed, 63 insertions(+), 5 deletions(-)

### f85db05e — test(client-core): the TUI depends only on client-core/domain/wire; every 2xx body decodes (OpenAPI-driven sweep); the offline plan in CLIENT-CORE.md enforced against the parity table

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/tests/layers.rs      | 427 ++++++++++++++++++-------
 crates/chorus-client-core/tests/parity.rs      |  75 ++++-
 crates/chorus-client-core/tests/support/mod.rs |  19 +-
 crates/chorus-client-core/tests/tui_deps.rs    |  68 ++++
 docs/GAPS.md                                   |  12 +-
 docs/design/CLIENT-CORE.md                     | 179 +++++++++++
 6 files changed, 657 insertions(+), 123 deletions(-)

### ac3b79a6 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 35 ++++++++++++++++++++++++++---------
 1 file changed, 26 insertions(+), 9 deletions(-)

### 319253c6 — merge: TUI redesign (session 012): cover column, player bar, hints, popups, touch, explore, settings, MPRIS

- Author: alneb
- Date: 2026-12-10

### 35bfa9aa — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 110 ++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 104 insertions(+), 6 deletions(-)

### 5d8a84e5 — docs(tui): the session-012 redesign (cover column, player bar, hints per view, popups, touch, explore, settings, MPRIS), open questions 6 and 8 settled; client-core's new modules; credits

- Author: alneb
- Date: 2026-12-10

 docs/CREDITS.md            |   4 +-
 docs/design/CLIENT-CORE.md |  14 +++++
 docs/design/TUI.md         | 127 ++++++++++++++++++++++++++++++++++++++++++---
 3 files changed, 138 insertions(+), 7 deletions(-)

### 573bfd19 — test(layers): adapters reach the store only through chorus-services; docs: REFACTOR-services as built, ARCHITECTURE, INDEX

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/tests/layers.rs      | 136 +++++++++++++++++++++++++++++++++
 crates/chorus-subsonic/tests/layers.rs |   5 ++
 docs/ARCHITECTURE.md                   |  14 ++--
 docs/INDEX.md                          |   2 +
 docs/REFACTOR-services.md              |  76 ++++++++++++++++++
 5 files changed, 226 insertions(+), 7 deletions(-)

### fb049bf4 — refactor(subsonic): browse, ids, stars and ratings, playlists, stream and cover go through SubsonicState::svc()

- Author: alneb
- Date: 2026-12-10

 crates/chorus-subsonic/Cargo.toml       |   3 +-
 crates/chorus-subsonic/src/ids.rs       |  17 ++--
 crates/chorus-subsonic/src/lib.rs       | 110 +++++++++++++++-----------
 crates/chorus-subsonic/src/payload.rs   |   4 +-
 crates/chorus-subsonic/src/playlists.rs | 136 ++++++++++++--------------------
 5 files changed, 128 insertions(+), 142 deletions(-)

### db080424 — refactor(api): playlists, imports, per-user marks, likes, plays, links, copy pins and rules, sinks, queue and sync go through their services

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/Cargo.toml        |   3 +-
 crates/chorus-api/src/copy_pins.rs  |  39 +++++++-------
 crates/chorus-api/src/copy_rules.rs |  34 ++++--------
 crates/chorus-api/src/edits.rs      |   7 +--
 crates/chorus-api/src/found.rs      |  19 ++++---
 crates/chorus-api/src/imports.rs    |  13 +++--
 crates/chorus-api/src/lib.rs        |   1 -
 crates/chorus-api/src/likes.rs      |   9 ++--
 crates/chorus-api/src/links.rs      |   2 +-
 crates/chorus-api/src/per_user.rs   |  37 ++++++-------
 crates/chorus-api/src/playlists.rs  | 102 +++++++++++++++---------------------
 crates/chorus-api/src/plays.rs      |  15 ++++--
 crates/chorus-api/src/queue.rs      |  22 +++-----
 crates/chorus-api/src/sinks.rs      |  22 ++++----
 crates/chorus-api/src/store_call.rs |  32 -----------
 crates/chorus-api/src/sync.rs       |  27 ++++------
 16 files changed, 155 insertions(+), 229 deletions(-)

### e75b6a00 — refactor(services): playlists (file mirror and imports), per_user, copies, sinks, sync and queue areas; library's Subsonic reads; model re-exports for them

- Author: alneb
- Date: 2026-12-10

 crates/chorus-services/src/copies.rs    |  30 +++++
 crates/chorus-services/src/lib.rs       |   6 +
 crates/chorus-services/src/library.rs   |   6 +
 crates/chorus-services/src/model.rs     |   8 ++
 crates/chorus-services/src/per_user.rs  |  46 +++++++
 crates/chorus-services/src/playlists.rs | 204 ++++++++++++++++++++++++++++++++
 crates/chorus-services/src/queue.rs     |  42 +++++++
 crates/chorus-services/src/sinks.rs     |  34 ++++++
 crates/chorus-services/src/sync.rs      |  30 +++++
 9 files changed, 406 insertions(+)

### 9945bd13 — test(client-core): search test builds its Library in one initializer (clippy pedantic)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/src/search.rs | 12 +++++++-----
 1 file changed, 7 insertions(+), 5 deletions(-)

### ba9b0fe2 — feat(tui): cover column in every view, one player bar, contextual hints, rounded popups, touch and mouse, explore pages, settings, MPRIS

- Author: alneb
- Date: 2026-12-10

 Cargo.lock                          |   2 +
 crates/chorus-tui/Cargo.toml        |  11 +
 crates/chorus-tui/src/action.rs     | 434 ++++++++++++++++-----------
 crates/chorus-tui/src/app.rs        | 572 +++++++++++++++++++++++++++++++++---
 crates/chorus-tui/src/art.rs        | 221 ++++++++++++++
 crates/chorus-tui/src/config.rs     | 114 +++++++
 crates/chorus-tui/src/event.rs      |  32 +-
 crates/chorus-tui/src/hit.rs        |  74 +++++
 crates/chorus-tui/src/lib.rs        |  12 +-
 crates/chorus-tui/src/main.rs       |  39 ++-
 crates/chorus-tui/src/page.rs       | 172 +++++++++++
 crates/chorus-tui/src/run.rs        |  29 +-
 crates/chorus-tui/src/services.rs   | 159 ++++++++--
 crates/chorus-tui/src/ui/mod.rs     | 494 +++++++++++++++++++++++--------
 crates/chorus-tui/src/ui/overlay.rs |  95 +++---
 crates/chorus-tui/src/ui/views.rs   | 541 ++++++++++++++++++++++------------
 crates/chorus-tui/tests/render.rs   | 191 +++++++++---
 17 files changed, 2558 insertions(+), 634 deletions(-)

### 7daeadf6 — feat(library): read-only library mode (one setting + --read-only-library, enforced by a LibraryWrite token every library writer takes) and playlist import at scan time; byte-identical tree test

- Author: alneb
- Date: 2026-12-10

 crates/chorus-domain/src/settings.rs               | 186 +++++++++++++++++----
 crates/chorus-server/src/admin_cmd.rs              |  15 +-
 crates/chorus-server/src/lib.rs                    |  21 +++
 crates/chorus-server/src/main.rs                   |  30 +++-
 crates/chorus-server/src/playlists.rs              |  49 ++++--
 crates/chorus-server/tests/read_only.rs            | 150 +++++++++++++++++
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/library_writes.rs       |  40 +++++
 .../chorus-services/src/playlist_files/import.rs   |  21 ++-
 .../chorus-services/src/playlist_files/relocate.rs |  26 +--
 crates/chorus-services/src/playlist_files/sync.rs  |  45 +++--
 crates/chorus-services/src/scans.rs                |  64 ++++++-
 crates/chorus-store/src/server_settings.rs         |  29 +++-
 docs/DEPLOY.md                                     |  31 +++-
 docs/GAPS.md                                       |  15 +-
 docs/REFACTOR-base-schema.md                       |   4 +-
 docs/api/openapi.json                              |   9 +-
 docs/design/SETTINGS.md                            |  80 ++++++++-
 docs/scripts/gaps.py                               |   1 +
 web/src/lib/api/schema.ts                          |   6 +-
 20 files changed, 715 insertions(+), 108 deletions(-)

### 22a6be25 — feat(client-core): covers (disk cache, signed fetch), accent from a cover, search online/offline choice, explore pages, account settings, prefs files, MPRIS media keys

- Author: alneb
- Date: 2026-12-10

 Cargo.lock                                        | 977 +++++++++++++++++++++-
 crates/chorus-client-core/Cargo.toml              |  10 +-
 crates/chorus-client-core/src/accent.rs           | 226 +++++
 crates/chorus-client-core/src/account_settings.rs | 132 +++
 crates/chorus-client-core/src/api.rs              |  11 +
 crates/chorus-client-core/src/cover.rs            | 229 +++++
 crates/chorus-client-core/src/explore.rs          | 398 +++++++++
 crates/chorus-client-core/src/lib.rs              |  14 +
 crates/chorus-client-core/src/library.rs          |  23 +-
 crates/chorus-client-core/src/media_keys.rs       | 294 +++++++
 crates/chorus-client-core/src/prefs.rs            |  78 ++
 crates/chorus-client-core/src/search.rs           | 159 ++++
 crates/chorus-client-core/src/session.rs          |  11 +
 crates/chorus-client-core/tests/explore.rs        |  75 ++
 14 files changed, 2600 insertions(+), 37 deletions(-)

### cdfca1b9 — refactor(api): curation and manual edits go through their services; batch decisions and multi-field edits stay one transaction each

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/curation.rs | 98 ++++++++++++++++-----------------------
 crates/chorus-api/src/edits.rs    | 25 ++++------
 2 files changed, 49 insertions(+), 74 deletions(-)

### 2b0fd845 — refactor(api): settings and library directories go through the settings service

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/library_dirs.rs | 12 ++++++------
 crates/chorus-api/src/settings.rs     | 18 +++++++++---------
 2 files changed, 15 insertions(+), 15 deletions(-)

### d621d3ee — refactor(api): library, catalogue and snapshot reads go through the library and catalog services

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/catalog.rs  | 36 ++++++++++++++++++----------
 crates/chorus-api/src/library.rs  | 50 +++++++++++++++++++++++----------------
 crates/chorus-api/src/snapshot.rs |  5 ++--
 3 files changed, 55 insertions(+), 36 deletions(-)

### 52d094cf — refactor(api): accounts, login and pairing go through the accounts service (users, devices, sessions, chorus-auth's store checks)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/accounts.rs | 56 +++++++++++++++++++--------------------
 crates/chorus-api/src/login.rs    | 28 +++++++++-----------
 crates/chorus-api/src/pairing.rs  | 10 +++----
 3 files changed, 46 insertions(+), 48 deletions(-)

### 1309a8a0 — refactor(services): one Services handle with an area per module, ServiceError, the model re-exports; chorus-api reads the store only through ApiState::svc() and maps service errors in one place

- Author: alneb
- Date: 2026-12-10

 Cargo.lock                             |   1 +
 crates/chorus-api/src/lib.rs           |  23 +++--
 crates/chorus-api/src/service_call.rs  |  34 +++++++
 crates/chorus-services/Cargo.toml      |   2 +
 crates/chorus-services/src/accounts.rs | 143 ++++++++++++++++++++++++++++
 crates/chorus-services/src/catalog.rs  |  34 +++++++
 crates/chorus-services/src/curation.rs |  65 +++++++++++++
 crates/chorus-services/src/edits.rs    |  43 +++++++++
 crates/chorus-services/src/error.rs    |  43 +++++++++
 crates/chorus-services/src/ids.rs      |  38 ++++++++
 crates/chorus-services/src/lib.rs      |  16 ++++
 crates/chorus-services/src/library.rs  |  64 +++++++++++++
 crates/chorus-services/src/model.rs    |  23 +++++
 crates/chorus-services/src/services.rs |  76 +++++++++++++++
 crates/chorus-services/src/settings.rs |  37 ++++++++
 docs/REFACTOR-services.md              | 168 +++++++++++++++++++++++++++++++++
 16 files changed, 802 insertions(+), 8 deletions(-)

### d06a731f — docs: gap registry (GAPS.md, 91 ids) with a shape-based gate check and generated status table; stale not-built items corrected

- Author: alneb
- Date: 2026-12-10

 docs/GAPS.md                           | 178 ++++++++++++++
 docs/INDEX.md                          |   2 +
 docs/ROADMAP.md                        |  55 ++---
 docs/design/API-ADMIN.md               |  17 +-
 docs/design/API-CURATION.md            |  36 +--
 docs/design/API-FINISH.md              |  13 +-
 docs/design/API-LIBRARY-MODEL.md       |  25 +-
 docs/design/API-PER-USER.md            |   3 +-
 docs/design/API-SURFACE.md             |   3 +-
 docs/design/AUTH.md                    |   3 +-
 docs/design/CLIENT-CORE.md             |   7 +-
 docs/design/CONNECT.md                 |  12 +-
 docs/design/IDENTITY.md                |  19 +-
 docs/design/MANUAL-EDITS.md            |  11 +-
 docs/design/MIRROR.md                  |  13 +-
 docs/design/PERF.md                    |   7 +-
 docs/design/SCHEMA-AUDIT.md            |  43 ++--
 docs/design/SCROBBLES.md               |  39 ++--
 docs/design/SINKS-IMPORTS.md           |   3 +-
 docs/design/STORE.md                   |  31 +--
 docs/design/TUI.md                     |  17 +-
 docs/research/00-existing-systems.md   |   3 +-
 docs/research/07-m3-clients.md         |   9 +-
 docs/research/09-identity-prior-art.md |   3 +-
 docs/research/11-playlist-libraries.md |   3 +-
 docs/research/12-playlist-players.md   |   3 +-
 docs/scripts/gaps.py                   | 413 +++++++++++++++++++++++++++++++++
 docs/scripts/gate.sh                   |   7 +
 28 files changed, 806 insertions(+), 172 deletions(-)

### 2fbf0a8e — docs(roadmap): shuffle gets its own design pass

- Author: alneb
- Date: 2026-12-10

 docs/ROADMAP.md | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)

### 57134cc9 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 26 ++++++++++++++++++++++----
 1 file changed, 22 insertions(+), 4 deletions(-)

### d4cadc2c — docs(manual-edits): a playlist's history and undo

- Author: alneb
- Date: 2026-12-10

 docs/design/MANUAL-EDITS.md | 32 +++++++++++++++++++++++++++++++-
 1 file changed, 31 insertions(+), 1 deletion(-)

### aafd63f0 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 46 ++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 42 insertions(+), 4 deletions(-)

### 168f6b15 — feat(playlists): per-playlist history of entry edits with undo (and redo)

- Author: alneb
- Date: 2026-12-10

 ...fc2d2fc1bde8f2f324c24505b2be69e2f4414c0e2d.json |  38 +++
 ...7932630d7b1b3aca9f003fbdf0f34e06987ccf1dba.json |  12 +
 ...4aa44f7cfe95938ab3e4978750a1e11ccb0a20c738.json |  21 ++
 ...0507020973a9a6744dbeb68358edd7866fffdf1b31.json |  98 ++++++++
 ...380b425386eb59c7f68e795aecb4fc6ad8ae6893c0.json |  38 +++
 ...221b0391a23c398d0b066663c753d7a6346ced023d.json |  12 +
 crates/chorus-api/src/lib.rs                       |   2 +
 crates/chorus-api/src/playlists.rs                 |  85 ++++++-
 crates/chorus-api/tests/playlists.rs               |  79 ++++++
 crates/chorus-client-core/src/playlists.rs         |  29 ++-
 crates/chorus-client-core/tests/layers.rs          |   2 +
 crates/chorus-client-core/tests/parity.rs          |   1 +
 crates/chorus-store/src/journal.rs                 |   2 +-
 crates/chorus-store/src/lib.rs                     |   5 +-
 crates/chorus-store/src/merge.rs                   |   9 +-
 crates/chorus-store/src/playlist.rs                |  36 ++-
 crates/chorus-store/src/playlist_journal.rs        | 267 +++++++++++++++++++++
 crates/chorus-wire/src/playlists.rs                |  39 ++-
 docs/ROADMAP.md                                    |  30 +++
 docs/api/openapi.json                              | 245 +++++++++++++++++++
 web/src/lib/api/schema.ts                          | 158 ++++++++++++
 21 files changed, 1193 insertions(+), 15 deletions(-)

### 4b43b1ba — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 176 +++++++++++++++++++++++++++++++++++++++++++++++++-------
 1 file changed, 155 insertions(+), 21 deletions(-)

### fdc9783e — feat(curation): split what the scanner joined — a recording, an edition or an album (undoable, kept apart)

- Author: alneb
- Date: 2026-12-10

 ...ce40db7b2b0e73123290d3b5f21045747e5ea5f832.json |  26 ++
 ...cd5d8e91ae7afc292d8c5991b0912fe62a3cdd682d.json |  35 ++
 ...56bb3e79c3cfec4e31e1039699606aebd42502a9dc.json |  26 ++
 ...fc25456fb2f1929627541590556df6d03c5b77dd77.json |  26 ++
 ...08824753c0c8ca73ef0789b6b865ea72642f64c6b9.json |  26 ++
 ...053b11eeb2e064749ab66556d00e1a8ca31d798363.json |  21 +
 ...17892df69d0f893a0c1a618d8a63745056e7b77e3b.json |  35 ++
 ...dd0bb317dcfe5abe6f3d9d57b765c638d00346aa84.json |  12 +
 ...b7dbd81edb27d9e416badca51e1f81e033c7c49cfc.json |  38 ++
 ...7da20668cb4bb8011792a21b72c4723c39796457c6.json |  21 +
 ...1344d67ef65e46a25e97f1dbb7f51d0752c3805bc6.json |  35 ++
 ...30b10d651256d2da55346a1d9c1ef2085c54b359dc.json |  26 ++
 ...8d92c2240ac8107808f7fd5edd16fd0709a7416c66.json |  26 ++
 ...1384ee299214ff30c434bebc4415fa19ae40257cce.json |  26 ++
 ...ae39bdb35ff36578f54a64126b7ab016a5fd7ab4ae.json |  21 +
 ...669a9dfcde29a1c8c068a9e72b6c367542d2c9295f.json |  26 ++
 ...0644c18649b1b8685cd5e2870852cf8713e5f29519.json |  26 ++
 ...b1781a18085b72ce54f93d1da6cf05ba5ac0ffb166.json |  12 +
 ...aedafdfb8d3640d25aa7e743512967f4489301caa5.json |  38 ++
 ...fb48b8bca84284e57ec5cdb1e9b27bac14d1eeecb2.json |  26 ++
 crates/chorus-api/src/edits.rs                     |  83 +++-
 crates/chorus-api/src/lib.rs                       |   3 +
 crates/chorus-api/tests/edits.rs                   | 148 +++++++
 crates/chorus-api/tests/ownership.rs               |   3 +
 crates/chorus-client-core/src/catalog.rs           |  22 +-
 crates/chorus-client-core/tests/layers.rs          |   3 +
 crates/chorus-domain/src/curation.rs               |   2 +
 crates/chorus-store/migrations/0001_schema.sql     |   2 +-
 crates/chorus-store/src/edit.rs                    |  34 +-
 crates/chorus-store/src/lib.rs                     |   2 +-
 crates/chorus-store/src/library.rs                 |  24 +-
 crates/chorus-store/src/merge.rs                   |  24 +-
 crates/chorus-store/src/separate.rs                | 445 +++++++++++++++++++++
 crates/chorus-tui/tests/render.rs                  |   2 +-
 crates/chorus-wire/src/edits.rs                    |  19 +-
 docs/api/openapi.json                              | 267 ++++++++++++-
 docs/design/MANUAL-EDITS.md                        |  34 ++
 docs/scripts/tui-demo.sh                           |  44 +-
 web/src/lib/api/schema.ts                          | 230 ++++++++++-
 39 files changed, 1884 insertions(+), 35 deletions(-)

### 50f3f28d — Merge branch 'worktree-agent-a4a66ddbae0ad62a6'

- Author: alneb
- Date: 2026-12-10

### 1ed0df06 — docs: TUI first slice as built (layout, client-core split, prior art taken, open questions 6-8), client-core session/library/playing, tui-demo.sh in the index, credits

- Author: alneb
- Date: 2026-12-10

 docs/CREDITS.md            |  3 ++-
 docs/INDEX.md              |  4 +++-
 docs/design/CLIENT-CORE.md | 13 +++++++++++++
 docs/design/TUI.md         | 36 ++++++++++++++++++++++--------------
 4 files changed, 40 insertions(+), 16 deletions(-)

### 48c10c9a — refactor(client-core,tui): move everything not TUI-specific into client-core

- Author: alneb
- Date: 2026-12-10

 Cargo.lock                                         |   2 -
 crates/chorus-client-core/src/credentials.rs       |  41 +++
 .../text.rs => chorus-client-core/src/format.rs}   |  19 +-
 crates/chorus-client-core/src/lib.rs               |  10 +-
 .../src/library.rs}                                |  98 +++++-
 crates/chorus-client-core/src/login.rs             | 129 ++++++++
 crates/chorus-client-core/src/playing.rs           | 115 +++++++
 crates/chorus-client-core/src/session.rs           | 349 +++++++++++++++++++++
 crates/chorus-client-core/tests/session.rs         |  85 +++++
 crates/chorus-tui/Cargo.toml                       |   2 -
 crates/chorus-tui/src/app.rs                       | 148 ++++-----
 crates/chorus-tui/src/event.rs                     |  28 +-
 crates/chorus-tui/src/lib.rs                       |  14 +-
 crates/chorus-tui/src/login.rs                     |  81 +----
 crates/chorus-tui/src/main.rs                      |  52 ++-
 crates/chorus-tui/src/run.rs                       |  17 +-
 crates/chorus-tui/src/search.rs                    |  51 ---
 crates/chorus-tui/src/services.rs                  |  77 +++++
 crates/chorus-tui/src/session.rs                   | 325 -------------------
 crates/chorus-tui/src/tree.rs                      |  34 +-
 crates/chorus-tui/src/ui/mod.rs                    |  31 +-
 crates/chorus-tui/src/ui/overlay.rs                |  14 +-
 crates/chorus-tui/src/ui/views.rs                  |  82 +++--
 crates/chorus-tui/tests/render.rs                  |  24 +-
 24 files changed, 1155 insertions(+), 673 deletions(-)

### 362fb009 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 158 +++++++++++++++++++++++++++++++++++++++-----------------
 1 file changed, 110 insertions(+), 48 deletions(-)

### df8fccb3 — feat(playback): stream quality per person (Wi-Fi and mobile presets) and per-device overrides; Subsonic apps get the mobile preset

- Author: alneb
- Date: 2026-12-10

 ...274143c8c3f9874e52156524369d6f1b9a4acf09c5.json |  12 ++
 ...6774929999959e916c797547248e539ae9d392a7d2.json |  26 ++++
 ...01070cb7edf61965344a18d7e6cc7b1674961836aa.json |  12 ++
 ...dc9880f51a27fb052412895bd6565e0f822fcf3440.json |  26 ++++
 crates/chorus-api/src/accounts.rs                  |  36 ++++-
 crates/chorus-api/src/lib.rs                       |   1 +
 crates/chorus-api/src/library.rs                   |  31 ++--
 crates/chorus-api/src/likes.rs                     |   5 +-
 crates/chorus-api/src/settings.rs                  |   4 +-
 crates/chorus-api/tests/ownership.rs               |   2 +
 crates/chorus-api/tests/playlists.rs               |   5 +-
 crates/chorus-api/tests/settings.rs                |  36 ++++-
 crates/chorus-client-core/src/listens.rs           |   2 +-
 crates/chorus-client-core/tests/admin.rs           |   5 +-
 crates/chorus-client-core/tests/layers.rs          |   7 +-
 crates/chorus-client-core/tests/parity.rs          |   5 +-
 crates/chorus-domain/src/device.rs                 |   5 +-
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-domain/src/outbox.rs                 |  21 ++-
 crates/chorus-domain/src/quality.rs                | 138 +++++++++++++++++
 crates/chorus-domain/src/settings.rs               |   7 +-
 crates/chorus-perf/src/main.rs                     |   2 +-
 crates/chorus-server/src/sink_cmd.rs               |   2 +-
 crates/chorus-services/src/playback.rs             | 112 ++++++++++++--
 crates/chorus-services/src/transcode.rs            |  65 ++++----
 crates/chorus-store/migrations/0001_schema.sql     |  11 ++
 crates/chorus-store/src/lib.rs                     |   6 +-
 crates/chorus-store/src/playlist.rs                |   2 +-
 crates/chorus-store/src/scrobble.rs                |  15 +-
 crates/chorus-store/src/settings.rs                | 125 ++++++++++++++-
 crates/chorus-store/src/sink.rs                    |   5 +-
 crates/chorus-subsonic/Cargo.toml                  |   1 +
 crates/chorus-subsonic/src/lib.rs                  |  13 +-
 crates/chorus-subsonic/tests/http.rs               |   7 +-
 crates/chorus-wire/src/accounts.rs                 |   9 ++
 crates/chorus-wire/src/settings.rs                 |   8 +
 docs/REFACTOR-base-schema.md                       |   4 +-
 docs/REFACTOR-library-dirs.md                      |   4 +-
 docs/REFACTOR-public-ids.md                        |   4 +-
 docs/REFACTOR-scrobble-accounts.md                 |   4 +-
 docs/api/openapi.json                              | 167 +++++++++++++++++++++
 docs/design/SCHEMA-AUDIT.md                        |   9 +-
 docs/design/SETTINGS.md                            |  32 ++++
 docs/design/STORE.md                               |   7 +-
 docs/design/SUBSONIC.md                            |  13 +-
 web/src/lib/api/schema.ts                          | 126 ++++++++++++++++
 47 files changed, 1023 insertions(+), 118 deletions(-)

### 0b689306 — Merge branch 'worktree-agent-aa94c3f916347b84b'

- Author: alneb
- Date: 2026-12-10

### e5562dc4 — feat(tui): first usable slice: frame, library/queue/now/search views, transport via the player actor, help and devices overlays, tui-demo.sh

- Author: alneb
- Date: 2026-12-10

 Cargo.lock                          | 1048 +++++++++++++++++++++++++++++++++--
 crates/chorus-tui/Cargo.toml        |   23 +-
 crates/chorus-tui/src/action.rs     |  394 +++++++++++++
 crates/chorus-tui/src/app.rs        |  564 +++++++++++++++++++
 crates/chorus-tui/src/catalog.rs    |  244 ++++++++
 crates/chorus-tui/src/event.rs      |   39 ++
 crates/chorus-tui/src/lib.rs        |   18 +
 crates/chorus-tui/src/login.rs      |   76 +++
 crates/chorus-tui/src/main.rs       |  134 ++---
 crates/chorus-tui/src/run.rs        |   43 ++
 crates/chorus-tui/src/search.rs     |   51 ++
 crates/chorus-tui/src/session.rs    |  325 +++++++++++
 crates/chorus-tui/src/text.rs       |   32 ++
 crates/chorus-tui/src/tree.rs       |  117 ++++
 crates/chorus-tui/src/ui/mod.rs     |  179 ++++++
 crates/chorus-tui/src/ui/overlay.rs |   82 +++
 crates/chorus-tui/src/ui/views.rs   |  303 ++++++++++
 crates/chorus-tui/tests/render.rs   |  193 +++++++
 docs/design/TUI.md                  |   65 ++-
 docs/scripts/tui-demo.sh            |  164 ++++++
 20 files changed, 3989 insertions(+), 105 deletions(-)

### 4ae3839a — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 76 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 71 insertions(+), 5 deletions(-)

### 1de7196b — docs(roadmap): A1–A6 and the schema phase done; A7 started; TUI started early

- Author: alneb
- Date: 2026-12-10

 docs/ROADMAP.md | 26 ++++++++++++++------------
 1 file changed, 14 insertions(+), 12 deletions(-)

### 8ca1ae60 — docs(index): every doc listed (the four API design docs, the plan history files), three scripts added, entries updated to their state (A7)

- Author: alneb
- Date: 2026-12-10

 docs/INDEX.md | 20 ++++++++++++++------
 1 file changed, 14 insertions(+), 6 deletions(-)

### 36c50429 — docs(architecture): crate map, diagram and data flows as built (A7); the hexagonal rule as built; perf section corrected

- Author: alneb
- Date: 2026-12-10

 docs/ARCHITECTURE.md | 169 ++++++++++++++++++++++++++++++---------------------
 1 file changed, 100 insertions(+), 69 deletions(-)

### 54103a9b — docs(identity): IDENTITY.md marked built / tables only / design only per section (A7); REFACTOR-base-schema §13 corrections applied; private host name removed

- Author: alneb
- Date: 2026-12-10

 docs/design/IDENTITY.md | 186 +++++++++++++++++++++++++-----------------------
 1 file changed, 97 insertions(+), 89 deletions(-)

### 8b061fae — docs(store): STORE.md rewritten as built (A7): table groups, keys, journal and undo, hidden rows, library directories, settings, scrobble accounts, playlists, the one-file rule; private paths removed

- Author: alneb
- Date: 2026-12-10

 docs/design/STORE.md | 405 ++++++++++++++++++++++++++++++---------------------
 1 file changed, 236 insertions(+), 169 deletions(-)

### bac9ba48 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 33 +++++++++++++++++++++++++++++----
 1 file changed, 29 insertions(+), 4 deletions(-)

### 7623adaf — feat(api): POST /api/playlists/{id}/copy (save a copy); generated playlists answer 403 on entry changes; client-core copy_playlist

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/lib.rs               |  1 +
 crates/chorus-api/src/playlists.rs         | 23 +++++++-
 crates/chorus-api/tests/playlists.rs       | 29 ++++++++++
 crates/chorus-client-core/src/playlists.rs | 12 +++-
 crates/chorus-wire/src/playlists.rs        | 13 +++++
 docs/api/openapi.json                      | 92 ++++++++++++++++++++++++++++++
 docs/design/API-SURFACE.md                 |  4 ++
 web/src/lib/api/schema.ts                  | 71 +++++++++++++++++++++++
 8 files changed, 239 insertions(+), 6 deletions(-)

### da379ccd — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 37 +++++++++++++++++++++++++++++++++----
 1 file changed, 33 insertions(+), 4 deletions(-)

### f2049c0a — feat(playlists): deleting a user hands shared playlists to the first editor; generated playlists are read-only, with copy_playlist (store)

- Author: alneb
- Date: 2026-12-10

 ...f4700f4273a54a4aabba765272c7acc16fcdb7b0f.json} |   4 +-
 ...29e1c42d871f60f46b2d1a47c662c6380db4eb1313.json |  12 +
 ...a79d3c5a55d2ec717ef0347b495a594d94a9696d5a.json |  12 +
 ...7475caba0a03b64c6640f613763e3b4accff233ae7.json |  26 +++
 ...2d6854bdcda0aa3dce4a1d328208a3229c04323358.json |  12 -
 ...f23d044e9c33a32e6296548e3ef3da26a301bd8681.json |  12 +
 ...e4b22d86b4fb00d266eab0baf3f9f1b4383c19dfee.json |  12 +
 ...e01fe8b80334ecc48ad4ffa3df13839bbcc4c4223b.json |  74 +++++++
 ...eb35e2f89a5876b1f2ef51eef3bcf49a9fe0261946.json |  38 ++++
 ...b0e91ddd30c6633d38e177333a00f1691bf59ccca7.json |  26 +++
 crates/chorus-store/migrations/0001_schema.sql     |  21 ++
 crates/chorus-store/src/playlist.rs                | 241 ++++++++++++++++++---
 12 files changed, 449 insertions(+), 41 deletions(-)

### bcfa51db — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 131 ++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 127 insertions(+), 4 deletions(-)

### 5dcac28d — feat(scrobble,playlists): several scrobble accounts per person; playlist files keyed by place

- Author: alneb
- Date: 2026-12-10

 ...efe66d2b5a17bffae1b579aa2e6a5693a97399e25.json} |   4 +-
 ...dac74f840fc0ae1abd0d7030572c0f043704cfc39f.json |  12 -
 ...3ad7bbc28deeb5aaa9603463432e574644eec8a551.json |  12 +
 ...e6ac7407366a24f70c7a57817a67147fee1c96b0f.json} |   6 +-
 ...757d5f6d3c0ac9de6d4a25486ed60f08d1f8a41f24.json |  12 -
 ...3f756d2f3436708976eca9101d4160fc4dd87fcca6.json |  26 -
 ...7764bad202e5374c84bdf7f562ff219b03b3e1ffee.json |  12 +
 ...b47762f09a2a214535642f8db20bf1bdbbbf889090.json |  12 -
 ...b6e39ef38d398066e4176223e07877ad6bb96f3a13.json |  12 +
 ...873b5e1f6719f4a16eac3b30435ab8753b813585bb.json |  12 -
 ...afa012dea263603d925c9a6146eab1f5167ca0b629.json |  12 -
 ...c403cea341f633d0476582a866b9cab7fc437278c8.json |  38 ++
 ...88d772d7b96e27f35c99a543c38b40a1b062f74a6e.json |  12 -
 ...ea826cfc27f5966f65f66751cbd45b049a1cf66838.json |  12 +
 ...368b52c7d3e2969c97003e8a07bd2c7e1baceb6728.json |  12 -
 ...ba63ba0d6687a2c9644bedcca58cdbe076d22aa3d.json} |   4 +-
 ...70331e4bc9649fee08b1a867bbfac76d0808bde15.json} |  10 +-
 ...0e28e2f1e99c4e388ecb007141863719f926ee255c.json |  12 +
 ...a48d0e411ead5fca8d81380090bf23281ba3a48fc.json} |   4 +-
 ...b9fb520dc0748654b7b794a95ef6c8ee6a2f20afa9.json |  12 -
 ...615b91704f9dcefa21b0560ca081574433fb352a54.json |  12 +
 ...2e1545d2bbbd48969818233327b312fa0526d1d5cb.json | 206 ++++++++
 ...f3c7b2958ec510f86e0c6f52a8121d0591994cba2.json} |  38 +-
 ...a5af4162d26df11abd4464a6d2e54ae504a8990e8a.json |  12 +
 ...a2c6f739f5b21a0187d9db792f2453765f9c9d63d.json} |  54 +-
 ...637cd5912082dda211b25948d06e54a95035ad0a7f.json |  12 -
 ...3f3ef52dddd358ea3615c6da0ee3e99c56b8a3aa3.json} |   8 +-
 ...1db1927843d98c70010d000c54ed461a0f95f4fe7d.json |  74 +++
 ...568bece15b325fbbaea39524bb327c22e95d087083.json |  12 +
 ...132cc40c50c70f7344cb2a0eea2b0e62ca08036004.json |  12 +
 ...88741a5ea3994bc17704a4eeea1a0a698788a2c5ae.json |  12 +
 ...ce194400e171574e89290f263cec531acc90957231.json |  26 -
 ...49e3296d9d5f8d907e3c879ccdffabda435d29520.json} | 108 ++--
 ...d1c78f0aead105ca1c74408c364507b04d06f54a5.json} |   4 +-
 ...8fea2368929453e51b5c717eca55088c2b3b37ca7.json} |   4 +-
 ...c8c2ff24d9b5fbd90f4a9d873ae47bb9abdcbabbf3.json |  74 +++
 ...f846b3b6a680f76137a28448010b8c11ac812be471.json |  88 ++++
 ...1dd4bafc6397adc549479e237800dfd31f3cda039e.json |  12 +
 ...e4a0b5dffbc680b563bd605103cf05c8f49246fe99.json |  12 -
 ...92e92d3783752007d6d95f1caa8f869ce3d43daa10.json |  21 -
 ...318763288decc717cd34d3b87d4a8c890dce87cd3e.json |  12 +
 ...96296030226548fe34ae35db6a0eeaa773e032bfb7.json | 206 ++++++++
 ...33322a7de0b1ded849ab65fab017e51d195c6af25.json} |   6 +-
 ...2efe5f8944663105baf2ce441637eb926161c1298d.json |  64 ---
 ...b309c429cafb7ab1bf3328b23b45c7c41a1510fee1.json |  12 +
 ...9d6308843cdbf597e4b7204a33a01845e487ebb292.json |  12 +
 ...2af136aa1b97df8751cd26a472e2d923dcdfde6c47.json |  12 -
 ...86c37f8fcdd2366c74a8048a660fa0724e11e7961f.json |  12 -
 ...ebe3a19706613f8d744182adf88b7093e05c0393af.json |  12 -
 ...7cc81742971da2c258e30fca71c6264e50977aeb70.json |  12 +
 ...118ef9b9c7c652e2534ac8e063500694bc7093d569.json |  12 -
 ...7ffaff3faa658639760d735ea42020f7f3651ffac6.json |  12 -
 ...ed2cb67da11d9cb843df937cc023cc461be9b618a9.json |  12 +
 ...8726c6953675750fc44dfb73c9a14b6da7a7ba2789.json |  12 -
 ...869e565bb5ede2f6974f659068b171bbc1d8255466.json |  12 +
 ...d61f1200919ee55296ae4646f0017c51ef0156ad08.json |  12 +
 ...3fd8ba742d16a2452b3b7b619574fb153f9a6e8021.json |  12 -
 ...425ca0a4f1ac62aa12f189bc1fc767df960914fcf2.json | 134 -----
 ...9d893c0cc0a6af24beefd5f150ca754358c22e55e1.json |  12 +
 ...952c1f4b76ee3aafeba29221b370907b6d993dd22.json} |   6 +-
 ...ef17dc061c2d2489872a17e5e037a48b10deacf36.json} |  40 +-
 crates/chorus-api/src/curation.rs                  |  10 +-
 crates/chorus-api/src/likes.rs                     |   8 +-
 crates/chorus-api/src/ports.rs                     |  66 ++-
 crates/chorus-api/src/sinks.rs                     | 181 ++++---
 crates/chorus-api/tests/accounts.rs                |  62 ++-
 crates/chorus-api/tests/admin.rs                   |   9 +-
 crates/chorus-api/tests/copy_pins.rs               |   2 +-
 crates/chorus-api/tests/likes.rs                   |  12 +-
 crates/chorus-auth/src/seal.rs                     |  53 +-
 crates/chorus-client-core/src/api.rs               |  42 +-
 crates/chorus-client-core/tests/admin.rs           |  12 +-
 crates/chorus-client-core/tests/layers.rs          |  14 +-
 crates/chorus-domain/src/entity.rs                 |   6 +-
 crates/chorus-domain/src/id.rs                     |   2 +
 crates/chorus-domain/src/outbox.rs                 |  79 ++-
 crates/chorus-domain/src/playlist.rs               |  95 +++-
 crates/chorus-lb/tests/http.rs                     |  13 +-
 crates/chorus-server/src/api_ports.rs              |  36 +-
 crates/chorus-server/src/sink_cmd.rs               | 167 ++++--
 crates/chorus-server/src/sinks.rs                  | 138 +++--
 crates/chorus-server/tests/e2e.rs                  |   3 +-
 crates/chorus-server/tests/import.rs               |   4 +-
 crates/chorus-server/tests/sinks.rs                |  82 ++-
 .../chorus-services/src/playlist_files/import.rs   |  49 +-
 .../chorus-services/src/playlist_files/places.rs   | 189 +++++--
 .../chorus-services/src/playlist_files/relocate.rs |  12 +-
 crates/chorus-services/src/playlist_files/sync.rs  |  80 +--
 crates/chorus-services/src/scrobble/links_tests.rs |  12 +-
 crates/chorus-services/src/scrobble/outbox.rs      |  63 ++-
 crates/chorus-services/src/scrobble/tests.rs       |  23 +-
 crates/chorus-store/migrations/0001_schema.sql     | 138 ++---
 crates/chorus-store/src/jobs.rs                    | 141 +++---
 crates/chorus-store/src/journal.rs                 |  25 +-
 crates/chorus-store/src/lib.rs                     |   4 +-
 crates/chorus-store/src/like.rs                    |  26 +-
 crates/chorus-store/src/playlist.rs                |  14 +-
 crates/chorus-store/src/playlist_mirror.rs         | 124 +++--
 crates/chorus-store/src/scrobble.rs                | 172 ++++---
 crates/chorus-store/src/sink.rs                    | 561 +++++++++++++++------
 crates/chorus-wire/src/curation.rs                 |   3 +
 crates/chorus-wire/src/likes.rs                    |   9 +-
 crates/chorus-wire/src/sinks.rs                    |  46 +-
 docs/ARCHITECTURE.md                               |   5 +-
 docs/HISTORY.md                                    |  38 +-
 docs/INDEX.md                                      |   3 +-
 docs/REFACTOR-library-dirs.md                      |   5 +-
 docs/REFACTOR-scrobble-accounts.md                 | 129 +++++
 docs/api/openapi.json                              | 180 +++++--
 docs/design/API-ADMIN.md                           |  15 +-
 docs/design/SCHEMA-AUDIT.md                        |  30 ++
 docs/design/SCROBBLES.md                           |  28 +-
 docs/design/SINKS-IMPORTS.md                       |   3 +-
 docs/design/STORE.md                               |   3 +-
 web/src/lib/api/schema.ts                          | 116 +++--
 115 files changed, 3407 insertions(+), 1620 deletions(-)

### 1fba7be8 — feat(api): listens are named by uuid; Connect names devices by uuid

- Author: alneb
- Date: 2026-12-10

 ...f6772a2a70422b7457299dd31b758dc3a1fa26116.json} |   52 +-
 crates/chorus-api/src/likes.rs                     |   14 +-
 crates/chorus-api/src/plays.rs                     |    9 +-
 crates/chorus-api/src/sync.rs                      |    4 +-
 crates/chorus-api/tests/likes.rs                   |    5 +-
 crates/chorus-api/tests/openapi.rs                 |    9 +-
 crates/chorus-api/tests/ownership.rs               |    4 +-
 crates/chorus-client-core/src/listens.rs           |    6 +-
 crates/chorus-client-core/src/sync.rs              |    4 +-
 crates/chorus-domain/src/id.rs                     |    1 +
 crates/chorus-server/tests/e2e.rs                  |    7 +-
 crates/chorus-services/src/connect.rs              |   12 +-
 crates/chorus-store/migrations/0001_schema.sql     |    4 +
 crates/chorus-store/src/scrobble.rs                |    7 +-
 crates/chorus-store/src/uid.rs                     |   12 +-
 crates/chorus-wire/src/connect.rs                  |    4 +-
 crates/chorus-wire/src/likes.rs                    |    4 +-
 crates/chorus-wire/src/plays.rs                    |    6 +-
 crates/chorus-wire/src/sync.rs                     |    4 +-
 docs/HISTORY.md                                    | 1642 ++++++++++++--------
 docs/api/openapi.json                              |  111 +-
 web/src/lib/api/schema.ts                          |   62 +-
 22 files changed, 1202 insertions(+), 781 deletions(-)

### 6b37dfe8 — feat(schema): apply the schema audit's lists, keys and indexes

- Author: alneb
- Date: 2026-12-10

 ...a3f63f8491be4a1fd8208cc9f6e7e881e118a3895.json} |   4 +-
 ...d03aab93f912a3381523435408c00a449e67c726b.json} |  16 +-
 ...5eb57b4c060e1dd69c3acff910b6698a29bee89f5c.json |  26 ---
 ...2e6e9cb7f224a1cbe58d1fa4165706d35218630c7c.json |  26 ---
 ...a4db12d439437f1619cc046d6208f58c2d9129e93.json} |  16 +-
 ...22fe7c070e363cc6e1643a50bfaddbead4c36a9984.json |  12 --
 ...22a99fa9173243ddfa31459ea17e8fd9b9f2a9d5c8.json |  26 +++
 ...391ad79ad83948243e4257a660019ad85a561cb57.json} |   4 +-
 ...a30ad4e55f6fb7fc39530753cf9bf1c1d3996f418.json} |   6 +-
 ...b42764d2895732f0d411697f75355e183ca476782.json} |   4 +-
 ...7b6095fc316ce4c7def5ed07ea9a0d87748f4ceab4.json |  12 ++
 ...6bffb1a99cf340c3a19471ce79a369f2869203180.json} |  20 +-
 ...5f53fe01250ed3d753fc0afd31b3c98ef6abb0be21.json |  12 ++
 crates/chorus-api/src/accounts.rs                  |  10 +-
 crates/chorus-api/src/copy_rules.rs                |   2 -
 crates/chorus-api/src/imports.rs                   |   6 +-
 crates/chorus-api/src/ports.rs                     |   6 +-
 crates/chorus-api/tests/accounts.rs                |   8 +-
 crates/chorus-api/tests/admin.rs                   |   4 +-
 crates/chorus-api/tests/auth.rs                    |   8 +-
 crates/chorus-api/tests/connect.rs                 |   2 +-
 crates/chorus-api/tests/copy_pins.rs               |   8 +-
 crates/chorus-api/tests/curation.rs                |   4 +-
 crates/chorus-api/tests/edits.rs                   |   4 +-
 crates/chorus-api/tests/journal.rs                 |   4 +-
 crates/chorus-api/tests/library.rs                 |   2 +-
 crates/chorus-api/tests/library_dirs.rs            |   4 +-
 crates/chorus-api/tests/library_model.rs           |   2 +-
 crates/chorus-api/tests/likes.rs                   |   2 +-
 crates/chorus-api/tests/links.rs                   |   2 +-
 crates/chorus-api/tests/modes.rs                   |   2 +-
 crates/chorus-api/tests/ownership.rs               |   4 +-
 crates/chorus-api/tests/pairing.rs                 |   2 +-
 crates/chorus-api/tests/password.rs                |   4 +-
 crates/chorus-api/tests/per_user.rs                |   4 +-
 crates/chorus-api/tests/playlists.rs               |   6 +-
 crates/chorus-api/tests/plays.rs                   |   4 +-
 crates/chorus-api/tests/scopes.rs                  |   4 +-
 crates/chorus-api/tests/settings.rs                |   8 +-
 crates/chorus-api/tests/sync.rs                    |  10 +-
 crates/chorus-auth/src/lib.rs                      |   2 +-
 crates/chorus-auth/src/oidc.rs                     |  18 +-
 crates/chorus-client-core/src/api.rs               |   4 +-
 crates/chorus-client-core/tests/admin.rs           |   6 +-
 crates/chorus-client-core/tests/support/mod.rs     |   2 +-
 crates/chorus-domain/src/asset.rs                  |  25 +++
 crates/chorus-domain/src/audio.rs                  |  46 ++++-
 crates/chorus-domain/src/catalog.rs                |   7 +
 crates/chorus-domain/src/copy_rule.rs              |  22 +--
 crates/chorus-domain/src/curation.rs               |  38 +++-
 crates/chorus-domain/src/device.rs                 |   8 +
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/link.rs                   |  24 ++-
 crates/chorus-domain/src/listen.rs                 |  35 ++++
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-domain/src/playlist.rs               |  17 ++
 crates/chorus-domain/src/rating.rs                 |   4 +
 crates/chorus-domain/src/release.rs                |   3 +
 crates/chorus-domain/src/title.rs                  |   4 +
 crates/chorus-domain/src/user.rs                   |  73 +++++++
 crates/chorus-lb/tests/http.rs                     |   2 +-
 crates/chorus-perf/src/main.rs                     |   2 +-
 crates/chorus-server/src/api_ports.rs              |   6 +-
 crates/chorus-server/src/import.rs                 |  18 +-
 crates/chorus-server/src/main.rs                   |  13 +-
 crates/chorus-server/tests/import.rs               |  18 +-
 crates/chorus-server/tests/sinks.rs                |   2 +-
 .../chorus-services/src/playlist_files/import.rs   |   6 +-
 .../chorus-services/src/playlist_files/relocate.rs |   2 +-
 crates/chorus-services/src/playlist_files/sync.rs  |   6 +-
 crates/chorus-services/src/scanner.rs              |   2 +
 crates/chorus-services/src/scrobble/links_tests.rs |   2 +-
 crates/chorus-services/src/scrobble/tests.rs       |   2 +-
 crates/chorus-store/migrations/0001_schema.sql     | 212 +++++++++++++++------
 crates/chorus-store/src/auth.rs                    |  82 +++++---
 crates/chorus-store/src/browse.rs                  |  10 +-
 crates/chorus-store/src/copy_rule.rs               |  39 ++--
 crates/chorus-store/src/identify.rs                |   4 +-
 crates/chorus-store/src/library.rs                 |  17 +-
 crates/chorus-store/src/like.rs                    |   4 +-
 crates/chorus-store/src/playlist.rs                |   6 +-
 crates/chorus-store/src/playlist_mirror.rs         |   4 +-
 crates/chorus-store/src/queue.rs                   |   2 +-
 crates/chorus-store/src/rating.rs                  |   2 +-
 crates/chorus-store/src/review.rs                  |   2 +-
 crates/chorus-store/src/scrobble.rs                |   9 +-
 crates/chorus-store/src/sink.rs                    |   4 +-
 crates/chorus-store/src/sync.rs                    |   4 +-
 crates/chorus-store/src/uid.rs                     |   2 +-
 crates/chorus-subsonic/src/payload.rs              |  12 +-
 crates/chorus-subsonic/tests/http.rs               |   4 +-
 crates/chorus-wire/src/imports.rs                  |   4 +-
 crates/chorus-wire/src/per_user.rs                 |   5 +-
 93 files changed, 750 insertions(+), 409 deletions(-)

### d65233ac — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 35 +++++++++++++++++++++++++++++++----
 1 file changed, 31 insertions(+), 4 deletions(-)

### fda26333 — ci: Atlas's cache design (sccache per crate, cached apt packages, registry layer cache), gate.sh in CI with annotations, thin LTO on main, x86-64-v3 image, Dependabot

- Author: alneb
- Date: 2026-12-10

 .github/actions/rust-cache/action.yml  | 35 ++++++++++++++
 .github/actions/system-libs/action.yml | 25 ++++++++++
 .github/dependabot.yml                 | 26 ++++++++++
 .github/workflows/ci.yml               | 73 ++++++++++++----------------
 .github/workflows/image.yml            | 38 +++++++++++----
 Dockerfile                             | 13 ++++-
 docs/CONTRIBUTING.md                   |  3 +-
 docs/CREDITS.md                        |  3 ++
 docs/DEPLOY.md                         |  4 ++
 docs/scripts/ci-annotate.mjs           | 87 ++++++++++++++++++++++++++++++++++
 10 files changed, 253 insertions(+), 54 deletions(-)

### 55bc30a9 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 3935 +++++++++++++++++++++++--------------------------------
 1 file changed, 1662 insertions(+), 2273 deletions(-)

### 87ce4fc9 — chore: public repository: README, deploy guide, contributing and security notes, CI and container image, private notes split out

- Author: alneb
- Date: 2026-12-10

 .dockerignore                                      |  10 +
 .github/ISSUE_TEMPLATE/bug.yml                     |  25 +
 .github/ISSUE_TEMPLATE/config.yml                  |   5 +
 .github/ISSUE_TEMPLATE/feature.yml                 |  14 +
 .github/workflows/ci.yml                           |  79 ++
 .github/workflows/image.yml                        |  42 ++
 .gitignore                                         |  12 +
 Dockerfile                                         |  33 +
 README.md                                          | 103 ++-
 docs/ARCHITECTURE.md                               |  12 +-
 docs/CONTRIBUTING.md                               |  46 ++
 docs/CREDITS.md                                    |  32 +-
 docs/DEPLOY.md                                     |  97 +++
 docs/INDEX.md                                      |  37 +-
 docs/PLAN.md                                       |  20 +-
 docs/REFACTOR-base-schema.md                       |  14 +-
 docs/REFACTOR-library-dirs.md                      |   4 +-
 docs/REFACTOR-public-ids.md                        |   2 +-
 docs/ROADMAP.md                                    |  16 +-
 docs/SECURITY.md                                   |  14 +
 docs/adr/0006-auth-oidc-gate.md                    |   2 +-
 .../0008-single-writer-pool-and-offline-sqlx.md    |   2 +-
 docs/design/API-ADMIN.md                           |   4 +-
 docs/design/API-CURATION.md                        |   6 +-
 docs/design/API-FINISH.md                          |   4 +-
 docs/design/API-LIBRARY-MODEL.md                   |   2 +-
 docs/design/API-PER-USER.md                        |   2 +-
 docs/design/API-SURFACE.md                         |  14 +-
 docs/design/API.md                                 |  10 +-
 docs/design/AUTH.md                                |  12 +-
 docs/design/CLIENT-CORE.md                         |  18 +-
 docs/design/CONNECT.md                             |   4 +-
 docs/design/COPY-RULES.md                          |   4 +-
 docs/design/DESIGN-UI.md                           |   2 +-
 docs/design/IDENTITY.md                            |   2 +-
 docs/design/MANUAL-EDITS.md                        |   8 +-
 docs/design/MIRROR.md                              |   8 +-
 docs/design/OPENAPI.md                             |   4 +-
 docs/design/PERF.md                                |   8 +-
 docs/design/SCHEMA-AUDIT.md                        | 800 +++++++++++++++++++++
 docs/design/SCROBBLES.md                           |  22 +-
 docs/design/SEARCH.md                              |   2 +-
 docs/design/SETTINGS.md                            |   4 +-
 docs/design/SINKS-IMPORTS.md                       |  16 +-
 docs/design/STORE.md                               |  22 +-
 docs/design/SUBSONIC.md                            |   6 +-
 docs/design/SYNC.md                                |   4 +-
 docs/design/TUI.md                                 |   4 +-
 docs/research/00-existing-systems.md               |   4 +-
 docs/research/01-clients-and-frameworks.md         |   2 +-
 .../research/02-servers-scrobblers-recommenders.md |   2 +-
 docs/research/03-metadata-acquisition-cd.md        |   2 +-
 ...le-projects-alistral-maloja-listendeck-koito.md |   2 +-
 docs/research/05-oidc-authelia-gate.md             |   2 +-
 docs/research/06-design.md                         |   2 +-
 docs/research/07-m3-clients.md                     |   6 +-
 docs/research/09-identity-prior-art.md             |   2 +-
 docs/research/10-organiser-models.md               |   2 +-
 docs/research/11-playlist-libraries.md             |   4 +-
 docs/research/12-playlist-players.md               |   4 +-
 60 files changed, 1446 insertions(+), 201 deletions(-)

### 52ca9cbe — feat(playlists): moving the playlist folder moves the playlist files; song paths in playlist files are always relative

- Author: alneb
- Date: 2026-12-10

 crates/chorus-server/src/admin_cmd.rs              |  24 +++
 crates/chorus-server/src/playlists.rs              |  22 +++
 crates/chorus-services/src/playlist_files/mod.rs   |   1 +
 .../chorus-services/src/playlist_files/places.rs   |  17 +--
 .../chorus-services/src/playlist_files/relocate.rs | 161 +++++++++++++++++++++
 crates/chorus-services/src/playlist_files/sync.rs  | 105 +++++++++-----
 docs/HISTORY.md                                    |  60 +++++++-
 docs/REFACTOR-library-dirs.md                      |  10 +-
 docs/design/SETTINGS.md                            |   2 +-
 9 files changed, 343 insertions(+), 59 deletions(-)

### 9d36ec92 — feat(personal): per-edition copy pins (copy_preference.release_id; PUT/DELETE /api/copy-pins/{recording} take an edition; copy lists say pinned_on)

- Author: alneb
- Date: 2026-12-10

 ...73a8d5dd0b8e8b708397af46cfc42aa6df4703537.json} |   6 +-
 ...65b15fbd2887522f554c9b7e657727c25143eccd0.json} |   4 +-
 ...a4fe207d10c3d93918593ba52d0a8ce81ea1fdb7f.json} |   6 +-
 ...c383e24165ffbbefbdef68bc787d4770cb6391c0d.json} |  18 +++-
 ...a7c71ca6d3305109cc9127b00d9eeaac3d7be88fa.json} |   6 +-
 ...45fcc4153cdcddc50b0749fdcb89655bd8d7b77894.json |  38 +++++++
 ...a17b27931ea9f71291be0eeeaff24e0c19592a77b2.json |  21 ++++
 crates/chorus-api/src/catalog.rs                   |   1 +
 crates/chorus-api/src/copy_pins.rs                 |  70 ++++++++++---
 crates/chorus-api/tests/copy_pins.rs               |  84 ++++++++++++++-
 crates/chorus-client-core/src/api.rs               |  12 ++-
 crates/chorus-client-core/tests/layers.rs          |   4 +-
 crates/chorus-client-core/tests/parity.rs          |   2 +-
 crates/chorus-store/migrations/0001_schema.sql     |   7 +-
 crates/chorus-store/src/browse.rs                  |   5 +-
 crates/chorus-store/src/catalog.rs                 |  18 ++--
 crates/chorus-store/src/copy_pin.rs                | 116 +++++++++++++++------
 crates/chorus-store/src/lib.rs                     |   1 +
 crates/chorus-store/src/merge.rs                   |   1 +
 crates/chorus-wire/src/catalog.rs                  |   6 +-
 crates/chorus-wire/src/per_user.rs                 |   8 +-
 docs/api/openapi.json                              |  41 +++++++-
 docs/design/COPY-RULES.md                          |  19 +++-
 web/src/lib/api/schema.ts                          |  19 +++-
 24 files changed, 422 insertions(+), 91 deletions(-)

### d1728b8d — docs: history, session 009 log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 168 +++++++++++++++++++++++++++++++++++++++++++++++++-------
 1 file changed, 147 insertions(+), 21 deletions(-)

### b739c98a — feat: copy rules; several library directories; the playlist folder setting

- Author: alneb
- Date: 2026-12-10

 ...ebf7badfc7976b8c75649024506a790395fb3a996.json} |   6 +-
 ...048de049f06e032b39f1076965e944f928ccb4048.json} |   6 +-
 ...aa00264d22fe5ed04a554252f7da11b93054d64504.json |  26 -
 ...53b9c0d17ea2f501144c7939c9fc2bf940f210f535.json |  12 +
 ...80c4d3049e548b0dd196e3cf46b59779ddf15d2ab.json} |   4 +-
 ...eb57b4c060e1dd69c3acff910b6698a29bee89f5c.json} |   8 +-
 ...7505644f95f64648d1dfbdea59a58929d4dcde1a78.json |  98 +++
 ...f3e3668d4b6eb1a94bcc544230e0cb2f004846d700.json |  12 +
 ...6918762ba59e360528b9a1cfff9ef441188b3afe29.json |  12 +
 ...e4569c356824bd5c150308e0a269e3906e36171d93.json |  26 +
 ...750640f65d2ce52db6fb0d6359c79b4429996a995.json} |   6 +-
 ...624ab99b548eb3ef9eb0d69113285818adcce5388e.json |  26 +
 ...62ba857a9beec348d55a44f348e388a1e54937c18.json} |   6 +-
 ...a426a6cb29198c4f52f56642fe212b0952ca2a44dd.json |  26 -
 ...8e481472e00e8f04fa3f2d3bfa63929520c1a1b82.json} |  13 +-
 ...db8bcf5555671abfd86a5e869f98b564f467c84250.json |  21 -
 ...1712d81d2bea23f9bbdfa0ba31fd32f601135ad472.json |  12 -
 ...526d1175f0ff675bdad4e678ff09a2e777442ccfeb.json |  26 +
 ...30df59377441dc53e8ce9a9036ca257befee281776.json |  26 +
 ...61b39a8b3867f4c0c63264ed9d6af931f99394b1f.json} |  26 +-
 ...ce9da161fffff0bbde890992420fc346bdc4424a1.json} |   6 +-
 ...0dadd9371d832dd77c51f594e6bb5173e9af3335dc.json |  12 -
 ...359ce36dacc2ce01af6ba74d22b9d2161b47cedfd6.json | 146 ++++
 ...d7350aa13bedb4e6a26af40e41265a9be3f4420ba5.json |  12 +
 ...6c4dc7d92fe90c14aaa89789855a038c1ef10385cc.json |  38 +
 ...d8127a4bb0fcbe8260ec9d4f2c642a3154e3d4aa82.json |  12 +
 ...4a7f9e618a1740fe9807feed2b30ce787f7fa6ff4f.json |  26 +
 ...10d92347fb5a9fcfb288cb260089015db6c1ace5b.json} |   6 +-
 ...27eec11e79f39fed2dc6d54961e80cdab392fb4681.json |  26 +
 ...1984842ccbc3ab2586bddbfae9f215cd1d9f60427a.json |  81 ++
 ...d9bcd4aa310ef4628edfcbb7c43f4ffdefebe87cba.json |  12 +
 ...725ad824ae3bcc45c483f8ad8d62b0e67d2d28ce0.json} |   6 +-
 ...41a38cb694888573ecbab8b6786f9a8eeb3d9816c7.json |  12 +
 ...f585ccb0c2901ed0057d995afc1169cd0b941cbca.json} |   6 +-
 ...4b272eb560e14cd17c40b01866655e2059322da48.json} |  11 +-
 ...d43b33fdc085e22df865450dfa82058160294e5ab.json} |   8 +-
 ...918766bc0309c5a9d1d740278234096f151bfe2db4.json |  12 +
 ...8acc82c5e91c89b2bbca980b40c21a587605331b32.json |  21 +
 ...af8f6c9fd80b527b43e7cbb5c9b3ff2b64ac47075e.json |  26 +
 ...b05cb75cf9fdc12438533b8f09873600ecf3d1f5c9.json |  26 +
 ...c7bc6ed7e6c2f4652fb7e27b84596218112793067.json} |   6 +-
 ...ada308dc2db72e70793cf8b1f90dda1682ad4c8772.json |  86 ++
 crates/chorus-api/src/copy_rules.rs                | 123 +++
 crates/chorus-api/src/imports.rs                   |  22 +-
 crates/chorus-api/src/lib.rs                       |   6 +
 crates/chorus-api/src/library.rs                   |  10 +-
 crates/chorus-api/src/library_dirs.rs              |  99 +++
 crates/chorus-api/src/settings.rs                  |  29 +-
 crates/chorus-api/src/sync.rs                      |   1 +
 crates/chorus-api/tests/admin.rs                   |   2 +-
 crates/chorus-api/tests/common/mod.rs              |   8 +-
 crates/chorus-api/tests/connect.rs                 |   5 +-
 crates/chorus-api/tests/copy_pins.rs               |  99 ++-
 crates/chorus-api/tests/edits.rs                   |   2 +-
 crates/chorus-api/tests/library.rs                 |   7 +-
 crates/chorus-api/tests/library_dirs.rs            |  72 ++
 crates/chorus-api/tests/library_model.rs           |   4 +-
 crates/chorus-api/tests/settings.rs                |  27 +-
 crates/chorus-api/tests/sync.rs                    |   2 +-
 crates/chorus-client-core/src/api.rs               |  50 ++
 crates/chorus-client-core/src/mirror.rs            |  15 +-
 crates/chorus-client-core/src/reads.rs             |   8 +
 crates/chorus-client-core/src/sync.rs              |  23 +-
 crates/chorus-client-core/tests/layers.rs          |   7 +
 crates/chorus-client-core/tests/parity.rs          |  10 +
 crates/chorus-client-core/tests/support/mod.rs     |   4 +-
 crates/chorus-client-core/tests/sync.rs            |   4 +-
 crates/chorus-domain/src/change.rs                 |  12 +-
 crates/chorus-domain/src/copy_rule.rs              | 218 +++++
 crates/chorus-domain/src/entity.rs                 |  10 +-
 crates/chorus-domain/src/id.rs                     |   4 +
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/openapi.rs                |   2 +
 crates/chorus-domain/src/settings.rs               | 129 ++-
 crates/chorus-perf/src/main.rs                     |   2 +-
 crates/chorus-perf/src/synth.rs                    |   2 +-
 crates/chorus-server/src/admin_cmd.rs              | 103 ++-
 crates/chorus-server/src/cli_parity.rs             |   4 +
 crates/chorus-server/src/lib.rs                    |  17 +
 crates/chorus-server/src/main.rs                   |  23 +-
 crates/chorus-server/src/playlists.rs              |  15 +-
 crates/chorus-services/src/playback.rs             |  29 +-
 .../chorus-services/src/playlist_files/import.rs   |  56 +-
 crates/chorus-services/src/playlist_files/mod.rs   |   1 +
 .../chorus-services/src/playlist_files/places.rs   | 149 ++++
 crates/chorus-services/src/playlist_files/sync.rs  | 255 ++++--
 crates/chorus-services/src/scanner.rs              |   6 +-
 crates/chorus-services/src/scans.rs                | 129 ++-
 crates/chorus-services/src/search.rs               |   3 +-
 crates/chorus-store/migrations/0001_schema.sql     |  65 +-
 crates/chorus-store/src/browse.rs                  | 174 +++-
 crates/chorus-store/src/catalog.rs                 |  15 +-
 crates/chorus-store/src/copy_pin.rs                |   6 +-
 crates/chorus-store/src/copy_rule.rs               | 166 ++++
 crates/chorus-store/src/identify.rs                |   9 +-
 crates/chorus-store/src/lib.rs                     |  27 +-
 crates/chorus-store/src/library.rs                 |  95 ++-
 crates/chorus-store/src/library_dir.rs             | 152 ++++
 crates/chorus-store/src/merge.rs                   |   4 +-
 crates/chorus-store/src/playlist_mirror.rs         |  44 +-
 crates/chorus-store/src/queue.rs                   |   2 +-
 crates/chorus-store/src/scan.rs                    |  84 +-
 crates/chorus-store/src/scrobble.rs                |   8 +-
 crates/chorus-store/src/server_settings.rs         |  24 +-
 crates/chorus-store/src/uid.rs                     |   8 +-
 crates/chorus-subsonic/src/lib.rs                  |   6 +-
 crates/chorus-subsonic/tests/http.rs               |   5 +-
 crates/chorus-wire/src/curation.rs                 |   2 +-
 crates/chorus-wire/src/edits.rs                    |   7 +-
 crates/chorus-wire/src/lib.rs                      |   8 +
 crates/chorus-wire/src/per_user.rs                 |  57 ++
 crates/chorus-wire/src/settings.rs                 |  55 +-
 crates/chorus-wire/src/sync.rs                     |   2 +
 docs/INDEX.md                                      |   1 +
 docs/REFACTOR-library-dirs.md                      |  31 +-
 docs/api/openapi.json                              | 873 ++++++++++++++++++++-
 docs/design/COPY-RULES.md                          |  57 ++
 docs/design/SETTINGS.md                            |   6 +-
 docs/scripts/gate-snapshot.sh                      |  28 +
 web/src/lib/api/schema.ts                          | 528 ++++++++++++-
 120 files changed, 4776 insertions(+), 577 deletions(-)

### 86703b4e — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 47 ++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 44 insertions(+), 3 deletions(-)

### ccec1fcd — test: CLI <-> API and API <-> wire parity, mechanized; chorusd settings, jobs, user admin|curate (A6 closed)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/tests/wire_parity.rs |  43 +++++++++++++
 crates/chorus-server/src/admin_cmd.rs  | 114 +++++++++++++++++++++++++++++++++
 crates/chorus-server/src/cli_parity.rs | 103 +++++++++++++++++++++++++++++
 crates/chorus-server/src/lib.rs        |   1 +
 crates/chorus-server/src/main.rs       |  39 +++++++++++
 docs/ROADMAP.md                        |   4 +-
 docs/design/API-FINISH.md              |  17 ++++-
 7 files changed, 317 insertions(+), 4 deletions(-)

### 6ae58a21 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 73 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 70 insertions(+), 3 deletions(-)

### 820802dd — test(client-core): API <-> client layer parity, mechanized; the client methods it found missing

- Author: alneb
- Date: 2026-12-10

 crates/chorus-client-core/src/api.rs           |  16 ++
 crates/chorus-client-core/src/lib.rs           |   1 +
 crates/chorus-client-core/src/listens.rs       |  66 +++++++
 crates/chorus-client-core/src/login.rs         |  24 ++-
 crates/chorus-client-core/tests/layers.rs      | 259 +++++++++++++++++++++++++
 crates/chorus-client-core/tests/support/mod.rs |  13 +-
 6 files changed, 377 insertions(+), 2 deletions(-)

### b5fd0703 — feat(accounts): disable a user (PUT /api/admin/users/{user}/disabled, chorusd user disable|enable|list)

- Author: alneb
- Date: 2026-12-10

 ...6ba65b44177a1061f603eeaf40372120b391b85c3.json} |  13 +-
 ...7b3b5d96f8934bc99acdf77e45a0d85c020a989ef.json} |  29 ++--
 ...1c8acd991f81b97ec1a33aa495271bb95ec74d9342.json |  12 ++
 ...1c5a6b528dd07c79dd52cec3d10759b0486dad876.json} |  13 +-
 ...ce59cd4ec70fd2f350ba39710e1b296fa7f79bd09.json} |   4 +-
 ...14aef3cf7c434bbbf1f1c6cbea4f7a7bb7cef3df4.json} |  15 +-
 ...1bad2bd496b856f76dc6eba766bebdf7cd8bf7497.json} |  29 ++--
 ...7e43d50364f0cab6b5931710f3a4f1c69d3e2ef01.json} |  13 +-
 ...1754c63d66672a23aa7e2ce2bf0830367093dcfa10.json |  26 ++++
 ...747af78d7d3dbd1e97c6307356dbd88f6547add71.json} |  29 ++--
 ...667682ef221caf84c564efb4b966aeb48d1504da0.json} |  19 ++-
 ...fa9d4f8314ead477cb72fc66753e910295203f40c.json} |  13 +-
 ...6e038cb5eae4190ea12c8519d180cf09d513d2681.json} |  29 ++--
 ...47dbba45a38d55dea40617e4e2124b8d9d7768cf8.json} |  29 ++--
 ...93fdb38051febf216694bf53d79979a65402b1393.json} |  17 ++-
 ...c4ef8119e5438e7e12c88ce6a40d7c8d39755b4302.json |  26 ++++
 crates/chorus-api/src/accounts.rs                  |  34 ++++-
 crates/chorus-api/src/lib.rs                       |   9 ++
 crates/chorus-api/src/library.rs                   |   5 +-
 crates/chorus-api/src/login.rs                     |   4 +
 crates/chorus-api/src/sync.rs                      |   1 +
 crates/chorus-api/tests/admin.rs                   |  59 ++++++++
 crates/chorus-api/tests/modes.rs                   |  11 +-
 crates/chorus-auth/src/oidc.rs                     |   5 +
 crates/chorus-auth/src/pairing.rs                  |   1 +
 crates/chorus-auth/src/password.rs                 |   4 +
 crates/chorus-server/src/main.rs                   |  67 +++++++--
 crates/chorus-store/migrations/0001_schema.sql     |   6 +-
 crates/chorus-store/src/auth.rs                    | 160 +++++++++++++++++----
 crates/chorus-store/src/lib.rs                     |   2 +-
 crates/chorus-wire/src/accounts.rs                 |  20 +++
 docs/api/openapi.json                              | 129 +++++++++++++++++
 web/src/lib/api/schema.ts                          |  97 +++++++++++++
 33 files changed, 797 insertions(+), 133 deletions(-)

### 92949eb8 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 74 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 71 insertions(+), 3 deletions(-)

### 3b175150 — feat(accounts): users and devices are named by public uuids in the API (UserUid, DeviceUid)

- Author: alneb
- Date: 2026-12-10

 ...2db46c99fc43665133fd73dbe8bc58e503c1052c8.json} |   6 +-
 ...228ab604693533f92100c1cfdf84e8ac86ca361a7.json} |  54 ++++++--
 ...5e95da8386da034f0888602d03cef8ba1249ba742.json} |  30 ++--
 ...a108ce1bb8ac6fb889078a839c0fa7f84c26cf073.json} |  54 ++++++--
 ...93267866e0b3cceeb56b899070443644ce31a060b.json} |  24 +++-
 ...a192c5297739d4009f47ee6222d5f64b6f4de21eb.json} |  30 ++--
 ...b06e9805fc9e16ffb2f2b1e30db6b1a1894f95a86.json} |  24 +++-
 ...34d9085fe58830cb479ca80edea5e087d1f9f157e.json} |  54 ++++++--
 ...70eec7fe4ef8af626c240e80847a547541abe9aec.json} |  24 +++-
 ...c2e7d188ea9c6e0c757109b76877a172a2dee8230.json} |   6 +-
 ...cdc31efd5f4b5b646be161fea7b3a9426fd731f6ca.json |  26 ++++
 ...ba31142e93fddf7d4e22225c9d7217fb068fda921d.json |  98 +++++++++++++
 ...8b51a5e8c372b01a6617afaec95aa9d75d4fe3bc8.json} |  28 ++--
 ...b947641a8daf375c0e31095fda06d80964ce1f1b3.json} |  54 ++++++--
 ...e158479c88585d28989ec591c71e19b57431dcd32.json} |  54 ++++++--
 crates/chorus-api/src/accounts.rs                  |  71 +++++-----
 crates/chorus-api/src/curation.rs                  |  10 +-
 crates/chorus-api/src/imports.rs                   |   2 +-
 crates/chorus-api/src/login.rs                     |   2 +-
 crates/chorus-api/src/sync.rs                      |  22 +--
 crates/chorus-api/tests/accounts.rs                |  10 +-
 crates/chorus-api/tests/admin.rs                   |  66 ++++++---
 crates/chorus-api/tests/curation.rs                |  11 +-
 crates/chorus-api/tests/library.rs                 |   2 +-
 crates/chorus-api/tests/library_model.rs           |   2 +-
 crates/chorus-api/tests/ownership.rs               |  10 +-
 crates/chorus-auth/src/pairing.rs                  |   1 +
 crates/chorus-client-core/src/credentials.rs       |  12 +-
 crates/chorus-client-core/src/sync.rs              |   2 +-
 crates/chorus-client-core/tests/catalog.rs         |   2 +-
 crates/chorus-client-core/tests/plays.rs           |   2 +-
 crates/chorus-domain/src/id.rs                     |   2 +
 crates/chorus-store/migrations/0001_schema.sql     |   4 +
 crates/chorus-store/src/auth.rs                    | 152 ++++++++++++++-------
 crates/chorus-store/src/journal.rs                 |   2 +-
 crates/chorus-store/src/queue.rs                   |   2 +-
 crates/chorus-store/src/uid.rs                     |  15 +-
 crates/chorus-subsonic/src/ids.rs                  |   4 +-
 crates/chorus-subsonic/src/payload.rs              |   2 +-
 crates/chorus-wire/src/accounts.rs                 |   9 +-
 crates/chorus-wire/src/curation.rs                 |   3 +-
 crates/chorus-wire/src/imports.rs                  |   4 +-
 crates/chorus-wire/src/login.rs                    |   4 +-
 crates/chorus-wire/src/sync.rs                     |   4 +-
 docs/REFACTOR-library-dirs.md                      |   6 +
 docs/api/openapi.json                              |  92 ++++++++-----
 docs/design/API-FINISH.md                          |  12 ++
 web/src/lib/api/schema.ts                          |  63 +++++----
 48 files changed, 824 insertions(+), 349 deletions(-)

### 95e16dfb — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 3504f26d — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 21 ++++++++++++++++-----
 1 file changed, 16 insertions(+), 5 deletions(-)

### d03cf6fb — docs: API-FINISH (copy pins); session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md           | 54 ++++++++++++++++++++++++++++++++++++++++++++---
 docs/design/API-FINISH.md |  3 ++-
 2 files changed, 53 insertions(+), 4 deletions(-)

### 773a0c7e — feat(personal): copy pins, a user's choice of which copy plays (GET /api/copy-pins, PUT/DELETE /api/copy-pins/{recording})

- Author: alneb
- Date: 2026-12-10

 ...531e134a3a39dba31c785d7ed37080d1a60d0be7c8.json |  38 ++++
 ...db8bcf5555671abfd86a5e869f98b564f467c84250.json |  21 ++
 ...b0e94f1539137aedf501957b1a35cfe3aa764aafb0.json |  26 +++
 ...a26b80745e6310c561e12f162af909740ef0a28248.json |  12 ++
 ...43e0b355d85d6532b1e76c07ea5987dc5328e57499.json |  26 ---
 ...74486cb2e6b4c0caf85d77d241df230c529f04b6fb.json |  12 ++
 crates/chorus-api/src/catalog.rs                   |  12 +-
 crates/chorus-api/src/copy_pins.rs                 |  79 +++++++
 crates/chorus-api/src/lib.rs                       |   3 +
 crates/chorus-api/src/library.rs                   |  29 ++-
 crates/chorus-api/src/sync.rs                      |   1 +
 crates/chorus-api/tests/copy_pins.rs               | 127 +++++++++++
 crates/chorus-client-core/src/api.rs               |  18 ++
 crates/chorus-client-core/src/sync.rs              |   3 +
 crates/chorus-client-core/tests/parity.rs          |   7 +
 crates/chorus-domain/src/change.rs                 |  15 +-
 crates/chorus-services/src/playback.rs             |   5 +-
 crates/chorus-store/src/browse.rs                  |  39 ++--
 crates/chorus-store/src/catalog.rs                 |  45 ++--
 crates/chorus-store/src/copy_pin.rs                |  96 +++++++++
 crates/chorus-store/src/lib.rs                     |   5 +-
 crates/chorus-store/src/scrobble.rs                |   4 +-
 crates/chorus-store/src/uid.rs                     |   7 +-
 crates/chorus-subsonic/src/lib.rs                  |  15 +-
 crates/chorus-wire/src/catalog.rs                  |   6 +-
 crates/chorus-wire/src/per_user.rs                 |  15 ++
 crates/chorus-wire/src/sync.rs                     |   4 +
 docs/api/openapi.json                              | 238 ++++++++++++++++++++-
 web/src/lib/api/schema.ts                          | 179 +++++++++++++++-
 29 files changed, 1000 insertions(+), 87 deletions(-)

### 35f09a66 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 17 ++++++++++++++---
 1 file changed, 14 insertions(+), 3 deletions(-)

### 3b7ae439 — docs: API-FINISH progress (copy pick); session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md           | 32 +++++++++++++++++++++++++++++---
 docs/design/API-FINISH.md |  3 ++-
 2 files changed, 31 insertions(+), 4 deletions(-)

### 41014c11 — feat(store): lossless-first default copy pick (copy.pick_rank)

- Author: alneb
- Date: 2026-12-10

 ...3a72154ab4aa9a622f7032557c2b617100e8c3ec742fd795.json} |  4 ++--
 ...f286666df46e5db68a94f900c7d9b9af04eb16936d874151.json} |  4 ++--
 ...2c3ba243e0b355d85d6532b1e76c07ea5987dc5328e57499.json} |  4 ++--
 ...3238ae3edc02af72675b6549ef4f8fed4015465cc5f23d4c.json} |  4 ++--
 ...d829af777ac40620db4c0205bc2874d75b73cae267af1525.json} |  4 ++--
 crates/chorus-store/migrations/0001_schema.sql            |  9 +++++++++
 crates/chorus-store/src/browse.rs                         | 15 ++++++++-------
 crates/chorus-store/src/catalog.rs                        | 10 +++++++---
 crates/chorus-store/src/playlist_mirror.rs                |  3 +++
 9 files changed, 37 insertions(+), 20 deletions(-)

### 47435612 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 17 ++++++++++++++---
 1 file changed, 14 insertions(+), 3 deletions(-)

### 261c2bf5 — docs: API-FINISH progress; session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md           | 31 ++++++++++++++++++++++++++++---
 docs/design/API-FINISH.md |  3 ++-
 2 files changed, 30 insertions(+), 4 deletions(-)

### 39ebbf1c — feat(personal): ratings carry rated_at and are listed by it

- Author: alneb
- Date: 2026-12-10

 ...d54fe87fc0b2d554b57cbdc03e55f67b55e744755299a.json} | 18 +++++++++++++++---
 crates/chorus-api/src/per_user.rs                      | 10 +++++++---
 crates/chorus-api/tests/per_user.rs                    |  9 ++++++---
 crates/chorus-client-core/src/writes.rs                |  3 ++-
 crates/chorus-store/src/rating.rs                      | 17 ++++++++++++-----
 crates/chorus-wire/src/per_user.rs                     |  2 ++
 docs/api/openapi.json                                  |  9 +++++++--
 web/src/lib/api/schema.ts                              |  4 +++-
 8 files changed, 54 insertions(+), 18 deletions(-)

### 22ef863a — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 21 ++++++++++++++++-----
 1 file changed, 16 insertions(+), 5 deletions(-)

### 8e194a97 — docs: API-FINISH progress; session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md           | 29 ++++++++++++++++++++++++++---
 docs/design/API-FINISH.md |  6 ++++++
 2 files changed, 32 insertions(+), 3 deletions(-)

### 6ab1dc4a — feat(server): hourly housekeeping (expired sessions purged, unmatched playlist entries re-matched)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-server/src/housekeeping.rs          | 67 +++++++++++++++++++++++
 crates/chorus-server/src/lib.rs                   |  1 +
 crates/chorus-server/src/main.rs                  | 44 ++++++++++-----
 crates/chorus-services/src/playlist_files/sync.rs | 61 ++++++++++++++++++++-
 4 files changed, 157 insertions(+), 16 deletions(-)

### ffdfa1ac — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 27 ++++++++++++++++++++++++---
 1 file changed, 24 insertions(+), 3 deletions(-)

### 29b84648 — docs: REFACTOR-library-dirs, the two traps (global missing sweep, relative playlist paths); session log

- Author: alneb
- Date: 2026-12-10

 docs/REFACTOR-library-dirs.md | 7 ++++++-
 1 file changed, 6 insertions(+), 1 deletion(-)

### 208abf6c — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 29 ++++++++++++++++++++++++++---
 1 file changed, 26 insertions(+), 3 deletions(-)

### 620447e6 — docs: REFACTOR-library-dirs (settings slice 3 plan, defaults); INDEX; session log

- Author: alneb
- Date: 2026-12-10

 docs/INDEX.md                 |  3 ++-
 docs/REFACTOR-library-dirs.md | 46 +++++++++++++++++++++++++++++++++++++++++++
 docs/design/SETTINGS.md       |  2 +-
 3 files changed, 49 insertions(+), 2 deletions(-)

### e6bcc301 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 21 ++++++++++++++++-----
 1 file changed, 16 insertions(+), 5 deletions(-)

### 7ebdbcf7 — docs: MIRROR offline search; session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md       | 28 +++++++++++++++++++++++++---
 docs/design/MIRROR.md |  3 ++-
 2 files changed, 27 insertions(+), 4 deletions(-)

### 9a041ea6 — feat(mirror): offline search (Mirror::search), SQLite FTS5 over mirrored albums, recordings and artists

- Author: alneb
- Date: 2026-12-10

 .../chorus-client-core/migrations/0006_search.sql  | 41 ++++++++++++++++++++++
 crates/chorus-client-core/src/mirror.rs            | 24 +++++++++++++
 crates/chorus-client-core/tests/parity.rs          | 15 +++++++-
 3 files changed, 79 insertions(+), 1 deletion(-)

### c47dd6ee — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 21 ++++++++++++++++-----
 1 file changed, 16 insertions(+), 5 deletions(-)

### 0d2e4fe8 — docs: SETTINGS slice 2 built; session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md         | 54 ++++++++++++++++++++++++++++++++++++++++++++++---
 docs/design/SETTINGS.md | 15 ++++++++------
 2 files changed, 60 insertions(+), 9 deletions(-)

### 58d938b5 — feat(settings): server settings in the DB (GET/PATCH /api/admin/settings, undo), journaled, applied live

- Author: alneb
- Date: 2026-12-10

 ...22fc83458b4a9c2a9b7364fb2cdcc4639187a48bb2.json |  98 +++++++
 ...47ff3bc12b39acdd2bb65d4c853420422bbb14142a.json |  62 ++++
 ...077f743165220a152657338b0c27163697a7cf09c3.json |  12 +
 ...ed218fa575f9c930b979028d5c03c579943de55867.json |  12 +
 ...2c406a939ac5091f61c304c4733f0741c6c6a34507.json |  38 +++
 crates/chorus-api/src/lib.rs                       |   4 +
 crates/chorus-api/src/settings.rs                  |  94 +++++-
 crates/chorus-api/tests/common/mod.rs              |   1 +
 crates/chorus-api/tests/connect.rs                 |   1 +
 crates/chorus-api/tests/library.rs                 |   1 +
 crates/chorus-api/tests/settings.rs                |  49 ++++
 crates/chorus-api/tests/sync.rs                    |   1 +
 crates/chorus-client-core/src/api.rs               |  17 +-
 crates/chorus-client-core/tests/parity.rs          |   1 +
 crates/chorus-client-core/tests/support/mod.rs     |   1 +
 crates/chorus-domain/src/curation.rs               |   2 +
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-domain/src/settings.rs               |  71 ++++-
 crates/chorus-server/src/main.rs                   |  40 ++-
 crates/chorus-server/src/playlists.rs              |  20 +-
 crates/chorus-server/src/sinks.rs                  |  22 +-
 crates/chorus-store/migrations/0001_schema.sql     |  12 +-
 crates/chorus-store/src/journal.rs                 |   2 +-
 crates/chorus-store/src/lib.rs                     |   2 +-
 crates/chorus-store/src/merge.rs                   |  20 +-
 crates/chorus-store/src/server_settings.rs         | 202 +++++++++++++
 crates/chorus-wire/src/settings.rs                 |  55 ++++
 docs/api/openapi.json                              | 321 ++++++++++++++++++++-
 web/src/lib/api/schema.ts                          | 223 +++++++++++++-
 29 files changed, 1353 insertions(+), 32 deletions(-)

### eb65e2d0 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### dc0f1292 — docs: INDEX trailer

- Author: alneb
- Date: 2026-12-10

 docs/INDEX.md | 1 +
 1 file changed, 1 insertion(+)

### 598f2448 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 25 ++++++++++++++++++++++---
 1 file changed, 22 insertions(+), 3 deletions(-)

### 48dc8bb6 — docs: SETTINGS (slice 1 built, the bugs it found); INDEX

- Author: alneb
- Date: 2026-12-10

 docs/INDEX.md           | 1 +
 docs/design/SETTINGS.md | 8 ++++++--
 2 files changed, 7 insertions(+), 2 deletions(-)

### d7a3e6ec — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 16 +++++++++++++---
 1 file changed, 13 insertions(+), 3 deletions(-)

### e900ca6b — docs: session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 30 +++++++++++++++++++++++++++---
 1 file changed, 27 insertions(+), 3 deletions(-)

### 0ef16902 — fix(store,mirror): settle never deletes a recording a user touched; a moved default edition is synced; artist profiles follow their albums

- Author: alneb
- Date: 2026-12-10

 ...979019a81dbe3477325b1d14eaef40558ebb856045.json | 26 +++++++++
 ...6ee004b6350fab18bd2d58181f78bc7ff2aa78d306.json | 26 ---------
 ...c1a9d4324f2fdb9e4cc4997a17812e9fa97c96a6ec.json | 38 +++++++++++++
 ...4b5acc93d6127e103b1fcc2813a6416607a1218cee.json | 50 +++++++++++++++++
 crates/chorus-client-core/src/sync.rs              |  6 +-
 crates/chorus-client-core/tests/parity.rs          | 16 ++++--
 crates/chorus-store/src/library.rs                 | 64 +++++++++++++++++++++-
 7 files changed, 194 insertions(+), 32 deletions(-)

### 5b702bc5 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 65 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 62 insertions(+), 3 deletions(-)

### 1a79fdb1 — feat(settings): per-user settings (GET/PATCH /api/me/settings), mirrored; "show hidden" honoured by the catalogue reads

- Author: alneb
- Date: 2026-12-10

 ...9f393b8b98dd745fd7c393f79ecf0f829a320c199.json} |   6 +-
 ...1814efb44c256de41c5f4c0bc1f0155a3ae7aa0f4.json} |   6 +-
 ...82f2f56dd6c877d89eafe436561357cb220f87f307.json |  26 +++
 ...cb9f8a12f479627de5997506c544c4d671f1356aa.json} |   6 +-
 ...0e0a76c377a46c11b955697db33380238299330ba9.json |  38 +++++
 ...2f8aed8375ba859d765bafee202cea43592342b9b4.json |  12 ++
 crates/chorus-api/src/catalog.rs                   |  92 ++++++-----
 crates/chorus-api/src/edits.rs                     |  22 +--
 crates/chorus-api/src/lib.rs                       |   4 +-
 crates/chorus-api/src/settings.rs                  |  45 ++++++
 crates/chorus-api/src/snapshot.rs                  |  48 +++---
 crates/chorus-api/src/sync.rs                      |  10 +-
 crates/chorus-api/tests/settings.rs                | 117 ++++++++++++++
 crates/chorus-client-core/src/api.rs               |  11 ++
 crates/chorus-client-core/src/mirror.rs            |  23 ++-
 crates/chorus-client-core/src/reads.rs             |   9 ++
 crates/chorus-client-core/src/sync.rs              |  29 +++-
 crates/chorus-client-core/tests/parity.rs          |  17 +-
 crates/chorus-domain/src/change.rs                 |  12 +-
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/settings.rs               |  31 ++++
 crates/chorus-store/migrations/0001_schema.sql     |  10 ++
 crates/chorus-store/src/catalog.rs                 |  30 ++--
 crates/chorus-store/src/lib.rs                     |   1 +
 crates/chorus-store/src/settings.rs                |  70 ++++++++
 crates/chorus-store/src/uid.rs                     |   8 +-
 crates/chorus-wire/src/catalog.rs                  |  12 ++
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/settings.rs                 |  19 +++
 crates/chorus-wire/src/sync.rs                     |   2 +
 docs/api/openapi.json                              | 180 +++++++++++++++++++++
 docs/design/SETTINGS.md                            |  36 +++++
 web/src/lib/api/schema.ts                          | 127 +++++++++++++++
 33 files changed, 960 insertions(+), 101 deletions(-)

### 327bbe21 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 21 ++++++++++++++++-----
 1 file changed, 16 insertions(+), 5 deletions(-)

### 674c31e3 — docs: per-user journal (MANUAL-EDITS); session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md             | 47 ++++++++++++++++++++++++++++++++++++++++++---
 docs/design/MANUAL-EDITS.md | 10 ++++++++++
 2 files changed, 54 insertions(+), 3 deletions(-)

### eb066e8e — feat(personal): a private journal of a user's own mark changes, each undoable (GET /api/me/journal, POST /api/me/journal/{id}/undo)

- Author: alneb
- Date: 2026-12-10

 ...0e5ce906c5f8dac63026f788aa42299cbf4b52c683.json |  21 ++
 ...8adf8dde41e610aca9f09ac2ef4118cc23e230f3c1.json |  21 ++
 ...2acfae6f694ffc6f0c61063a6f33e5504007169155.json |  26 ++
 ...d3da3e43ae4340e10e67283f6b7a30099fa2026f86.json |  86 ++++++
 ...857e1a1c283f9589af6d3c33e729c1e8f5642bbbcd.json |  38 +++
 crates/chorus-api/src/lib.rs                       |   2 +
 crates/chorus-api/src/per_user.rs                  | 115 ++++++-
 crates/chorus-api/tests/journal.rs                 | 143 +++++++++
 crates/chorus-client-core/src/api.rs               |  22 +-
 crates/chorus-client-core/tests/parity.rs          |   1 +
 crates/chorus-domain/src/curation.rs               |   2 +
 crates/chorus-services/src/scrobble/likes.rs       |  19 +-
 crates/chorus-store/migrations/0001_schema.sql     |   2 +-
 crates/chorus-store/src/journal.rs                 |   2 +
 crates/chorus-store/src/lib.rs                     |   2 +-
 crates/chorus-store/src/like.rs                    |  41 +++
 crates/chorus-store/src/mark.rs                    | 252 ++++++++++++++++
 crates/chorus-store/src/merge.rs                   |   8 +
 crates/chorus-store/src/rating.rs                  |  32 ++
 crates/chorus-wire/src/per_user.rs                 |  52 +++-
 docs/api/openapi.json                              | 336 ++++++++++++++++++++-
 web/src/lib/api/schema.ts                          | 162 +++++++++-
 22 files changed, 1376 insertions(+), 9 deletions(-)

### e281fda5 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 17 ++++++++++++++---
 1 file changed, 14 insertions(+), 3 deletions(-)

### 6a0d14fd — docs: move a track, credit rules, settle fix (MANUAL-EDITS); session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md             | 82 +++++++++++++++++++++++++++++++++++++++++++--
 docs/design/MANUAL-EDITS.md | 34 +++++++++++++++++--
 2 files changed, 111 insertions(+), 5 deletions(-)

### e3452c9e — fix(store): settle keeps an uncredited artist a user starred, rated or excluded (hidden), instead of deleting it with the marks

- Author: alneb
- Date: 2026-12-10

 ...a4ebd75d12f740f1d9023bc31b1a0d53a94f13e17.json} |  4 +--
 crates/chorus-store/src/library.rs                 | 31 ++++++++++++++++++++++
 2 files changed, 33 insertions(+), 2 deletions(-)

### 2585f734 — feat(curation): credit rules, splitting or joining printed credits (PUT/GET /api/library/credit-rules), undoable

- Author: alneb
- Date: 2026-12-10

 ...63584f35beb4b5a524fa51619417ab9c0ed5e27eb6.json |  21 ++
 ...7866f02e334c41b307463a12df4dd9a160a0662606.json |  12 +
 ...6ebf5aa7d959a9c2423a2983214e8d623f22fa08ec.json |  38 +++
 ...6a9a390cdb6419bc52d4456b4bf247dc29dbdb0ac0.json |  74 ++++
 ...b8e071b8707064ae5277208450867627e4cd824d3e.json |  38 +++
 ...e5ac800545b6f1c32036cddec568ae1d20a1025481.json |  26 ++
 ...8856e7e6293263bd0deeb6923270aa48b978ced98e.json |  33 ++
 ...6e1a54be9b3838ccda73f50d06a0cafb90bedef143.json |  21 ++
 ...b52b9a5d9e54d73ec18391cd6f5a8afa228c7977d7.json |  26 ++
 ...e5b3973fdf68241f94a3d2f920883f8bd7677c2bdc.json |  12 +
 crates/chorus-api/src/curation.rs                  |   2 +-
 crates/chorus-api/src/edits.rs                     |  43 ++-
 crates/chorus-api/src/lib.rs                       |   1 +
 crates/chorus-api/tests/edits.rs                   |  79 +++++
 crates/chorus-client-core/src/catalog.rs           |  12 +-
 crates/chorus-client-core/tests/parity.rs          |   1 +
 crates/chorus-domain/src/curation.rs               |   2 +
 crates/chorus-domain/src/split.rs                  |  80 +++++
 crates/chorus-store/migrations/0001_schema.sql     |  12 +-
 crates/chorus-store/src/credit_rule.rs             | 378 +++++++++++++++++++++
 crates/chorus-store/src/edit.rs                    |  90 ++++-
 crates/chorus-store/src/lib.rs                     |   2 +-
 crates/chorus-store/src/library.rs                 |   3 +
 crates/chorus-store/src/merge.rs                   |   3 +
 crates/chorus-wire/src/edits.rs                    |  32 +-
 docs/api/openapi.json                              | 160 ++++++++-
 web/src/lib/api/schema.ts                          | 119 ++++++-
 27 files changed, 1296 insertions(+), 24 deletions(-)

### 569be7ea — feat(curation): move a track to another edition or disc (POST /api/library/tracks/{id}/move), locked and undoable

- Author: alneb
- Date: 2026-12-10

 ...c26a6529a665cb86dfc6b2ad9581060f2b6e375d8f.json |  26 ++++
 ...9292199af933387d1d8caa4595e61c61151df84106.json |  28 ++++
 ...c8f43569ee0f3b2fcb158019c82a02f384c7bd0a67.json |  21 +++
 ...7434fdabd284d3191d1e1604ce2b71e34ee266a932.json |  26 ++++
 ...b2464f832c8a6146331bc359ceb613f341bf903a6f.json |  50 +++++++
 crates/chorus-api/src/edits.rs                     |  26 +++-
 crates/chorus-api/src/lib.rs                       |  45 +++---
 crates/chorus-api/tests/edits.rs                   |  75 ++++++++++
 crates/chorus-client-core/src/catalog.rs           |   8 +-
 crates/chorus-store/src/edit.rs                    | 160 +++++++++++++++++++--
 crates/chorus-store/src/library.rs                 |  81 +++++++----
 crates/chorus-wire/src/edits.rs                    |  18 +++
 docs/api/openapi.json                              | 105 ++++++++++++++
 web/src/lib/api/schema.ts                          |  85 +++++++++++
 14 files changed, 698 insertions(+), 56 deletions(-)

### 59c99cc5 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 18 +++++++++++++++---
 1 file changed, 15 insertions(+), 3 deletions(-)

### 0e737a58 — docs: artist merge as built (MANUAL-EDITS, API-CURATION); session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md             | 40 +++++++++++++++++++++++++++++++++++++---
 docs/design/API-CURATION.md |  5 +++--
 docs/design/MANUAL-EDITS.md | 12 ++++++++++--
 3 files changed, 50 insertions(+), 7 deletions(-)

### a235fff8 — feat(curation): merge artists by hand (POST /api/merges kind artist), undoable

- Author: alneb
- Date: 2026-12-10

 ...4818daebc667b93276644121d3fb905b8ba47e25ff.json |  33 +++
 ...381a7cd63c4c5abd536406b0ae5a29638757eef434.json |  50 ++++
 ...fa19f6e1b444b9752ba5ffa9029812792f348b709b.json |  26 ++
 ...0c6a48c477a2090d095a65c8d91b358769eff024de.json |  12 +
 ...8efc280d9e7e5f4550f60d57a199d3c58b3e6e24ab.json |  26 ++
 ...59b8125d776db59d787c5be3a90d4a82567f693d35.json |  38 +++
 ...6caca2f5b45f66abb921a826e7c0b53d04eebd4eee.json |  26 ++
 ...d9d08cac4ab69378ec98d7cd26232286993473d0a2.json |  26 ++
 crates/chorus-api/src/curation.rs                  |   9 +-
 crates/chorus-api/tests/curation.rs                |   2 +-
 crates/chorus-api/tests/edits.rs                   |  44 +++-
 crates/chorus-store/src/journal.rs                 |   1 +
 crates/chorus-store/src/library.rs                 |  20 +-
 crates/chorus-store/src/merge.rs                   | 291 ++++++++++++++++++++-
 crates/chorus-store/src/review.rs                  |   5 +
 docs/api/openapi.json                              |   4 +-
 web/src/lib/api/schema.ts                          |   4 +-
 17 files changed, 596 insertions(+), 21 deletions(-)

### 6da475b4 — docs: history

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md | 23 ++++++++++++++++++++---
 1 file changed, 20 insertions(+), 3 deletions(-)

### 3a156a59 — feat(curation): pin an album's default edition (PATCH release-groups default_edition), undoable

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/edits.rs   | 21 +++++++--
 crates/chorus-api/tests/edits.rs | 93 +++++++++++++++++++++++++++++++++++++---
 crates/chorus-store/src/edit.rs  | 35 +++++++++++++--
 crates/chorus-wire/src/edits.rs  |  4 ++
 docs/HISTORY.md                  | 27 +++++++++---
 docs/api/openapi.json            | 13 +++++-
 docs/design/MANUAL-EDITS.md      |  3 ++
 web/src/lib/api/schema.ts        |  3 +-
 8 files changed, 178 insertions(+), 21 deletions(-)

### dff15198 — docs: manual edits slice 1 as built; index; session log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md             | 66 ++++++++++++++++++++++++++++++++++++++-------
 docs/INDEX.md               |  1 +
 docs/design/API-CURATION.md |  6 +++--
 docs/design/MANUAL-EDITS.md | 10 +++++++
 4 files changed, 72 insertions(+), 11 deletions(-)

### 99ddeb8e — feat(curation): manual edits, slice 1 (renames, field overrides, hide lock, copy provenance), each an undoable journal event

- Author: alneb
- Date: 2026-12-10

 ...f5f1411b1ac98c395defedd2d7461405a8b46e564b.json |  26 ++
 ...0371af08c91250a7c38f0246c9652abac40c2a798e.json |  12 +
 ...3104b2eecf9707ecabc9e13f822dabab1471fefdcc.json |  12 +
 ...96fcad72bcfb80335b6bd9a261b5c96f0213607ad.json} |   4 +-
 ...eda27515d3bda17218c6ec4ac4c9e4e4694736690a.json |  26 ++
 ...afed95b1a2eeb783452f6504d839f582fb643cdb9e.json |  12 +
 ...00af60e3d4baf912be04700a6cc3a90c0845d907f4.json |  38 ++
 crates/chorus-api/src/catalog.rs                   |  11 +-
 crates/chorus-api/src/edits.rs                     | 168 +++++++
 crates/chorus-api/src/lib.rs                       |  11 +-
 crates/chorus-api/tests/edits.rs                   | 190 ++++++++
 crates/chorus-client-core/src/catalog.rs           |  31 +-
 crates/chorus-store/migrations/0001_schema.sql     |   2 +-
 crates/chorus-store/src/edit.rs                    | 463 +++++++++++++++++++
 crates/chorus-store/src/journal.rs                 |   4 +-
 crates/chorus-store/src/lib.rs                     |   2 +-
 crates/chorus-store/src/library.rs                 |   2 +
 crates/chorus-store/src/merge.rs                   |  29 ++
 crates/chorus-wire/src/edits.rs                    |  90 ++++
 crates/chorus-wire/src/lib.rs                      |   1 +
 docs/api/openapi.json                              | 514 +++++++++++++++++++++
 docs/design/MANUAL-EDITS.md                        |  46 ++
 web/src/lib/api/schema.ts                          | 313 ++++++++++++-
 23 files changed, 1992 insertions(+), 15 deletions(-)

### e6e2e8c4 — docs: mirror outbox and client as built; CLIENT-CORE and ROADMAP point at MIRROR.md

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md            | 55 ++++++++++++++++++++++++++++++++++++++++++----
 docs/ROADMAP.md            |  3 ++-
 docs/design/CLIENT-CORE.md |  6 ++++-
 docs/design/MIRROR.md      | 15 ++++++++++++-
 4 files changed, 72 insertions(+), 7 deletions(-)

### 4cc8fa0e — feat(client-core): Client facade (mirror-first reads, outbox-then-pull sync, freshness); the mirror records when it last synced

- Author: alneb
- Date: 2026-12-10

 .../migrations/0005_synced_at.sql                  |  2 +
 crates/chorus-client-core/src/client.rs            | 93 ++++++++++++++++++++++
 crates/chorus-client-core/src/lib.rs               |  1 +
 crates/chorus-client-core/src/mirror.rs            | 19 +++--
 crates/chorus-client-core/src/sync.rs              |  3 +
 crates/chorus-client-core/src/writes.rs            |  2 +-
 crates/chorus-client-core/tests/client.rs          | 41 ++++++++++
 7 files changed, 155 insertions(+), 6 deletions(-)

### edfb0386 — feat(mirror): the write outbox (safe offline writes, optimistic, rebased after each sync); client-chosen playlist entry ids

- Author: alneb
- Date: 2026-12-10

 ...ec83bad173b50a8505a475f836e3894f187de351a4.json |  38 ++
 crates/chorus-api/src/playlists.rs                 |   2 +-
 .../migrations/0004_write_outbox.sql               |  19 +
 crates/chorus-client-core/src/api.rs               |  14 +-
 crates/chorus-client-core/src/lib.rs               |   1 +
 crates/chorus-client-core/src/mirror.rs            |   5 +
 crates/chorus-client-core/src/playlists.rs         |  14 +-
 crates/chorus-client-core/src/sync.rs              |   3 +
 crates/chorus-client-core/src/writes.rs            | 385 +++++++++++++++++++++
 crates/chorus-client-core/tests/writes.rs          | 111 ++++++
 crates/chorus-store/src/playlist.rs                |  57 ++-
 crates/chorus-wire/src/playlists.rs                |   5 +
 docs/api/openapi.json                              |   7 +
 web/src/lib/api/schema.ts                          |   6 +
 14 files changed, 656 insertions(+), 11 deletions(-)

### 0a5b9a79 — docs: mirror as built; session 008 log

- Author: alneb
- Date: 2026-12-10

 docs/HISTORY.md       | 317 ++++++++++++++++++++++++++++++++++++++++++++++----
 docs/design/MIRROR.md |  18 +++
 2 files changed, 311 insertions(+), 24 deletions(-)

### 366691c4 — feat(mirror): documents + reference index, bulk snapshot routes, Reads trait, API/mirror parity test

- Author: alneb
- Date: 2026-12-10

 ...fc9a25e2659dcb42caa21554957510ad5fb3f41850.json |  26 +
 ...4c29a7a50d5e55f0aba4c6d549411413cc75eeed4.json} |   4 +-
 ...d4b7607a31022ddad702e76c6383fb8e782f3a105e.json |  26 +
 ...5566bcf5b77b833450d316e9b0575832c2911cd034.json |  26 +
 crates/chorus-api/src/catalog.rs                   |  83 +-
 crates/chorus-api/src/lib.rs                       |   9 +-
 crates/chorus-api/src/snapshot.rs                  | 148 ++++
 .../migrations/0003_documents.sql                  |  44 ++
 crates/chorus-client-core/src/catalog.rs           |  23 +
 crates/chorus-client-core/src/lib.rs               |   1 +
 crates/chorus-client-core/src/mirror.rs            | 733 ++++++++++--------
 crates/chorus-client-core/src/reads.rs             | 183 +++++
 crates/chorus-client-core/src/sync.rs              | 446 ++++++-----
 crates/chorus-client-core/tests/parity.rs          | 358 +++++++++
 crates/chorus-client-core/tests/sync.rs            |  77 +-
 crates/chorus-store/src/catalog.rs                 | 115 ++-
 crates/chorus-store/src/lib.rs                     |   6 +-
 docs/api/openapi.json                              | 849 +++++++++++++++++++--
 web/src/lib/api/schema.ts                          | 436 +++++++++++
 19 files changed, 2940 insertions(+), 653 deletions(-)

### 2e3baa37 — style: cargo fmt (drift from the A6 merges)

- Author: alneb
- Date: 2026-12-10

 crates/chorus-api/src/accounts.rs             |  2 +-
 crates/chorus-api/src/curation.rs             | 28 ++++++---
 crates/chorus-api/src/imports.rs              | 14 ++++-
 crates/chorus-api/src/library.rs              |  2 +-
 crates/chorus-api/src/likes.rs                |  2 +-
 crates/chorus-api/src/links.rs                | 17 +++++-
 crates/chorus-api/src/login.rs                |  2 +-
 crates/chorus-api/src/pairing.rs              |  2 +-
 crates/chorus-api/src/per_user.rs             | 22 +++----
 crates/chorus-api/src/playlists.rs            | 22 +++++--
 crates/chorus-api/src/plays.rs                |  2 +-
 crates/chorus-api/src/ports.rs                |  8 +--
 crates/chorus-api/src/sinks.rs                |  8 +--
 crates/chorus-api/src/sync.rs                 | 24 +++++---
 crates/chorus-api/tests/accounts.rs           | 49 ++++++++++++----
 crates/chorus-api/tests/admin.rs              | 83 +++++++++++++++++++++------
 crates/chorus-api/tests/auth.rs               |  8 ++-
 crates/chorus-api/tests/common/mod.rs         | 14 +++--
 crates/chorus-api/tests/connect.rs            | 14 +++--
 crates/chorus-api/tests/curation.rs           | 41 +++++++++----
 crates/chorus-api/tests/library.rs            | 12 +++-
 crates/chorus-api/tests/library_model.rs      | 19 ++++--
 crates/chorus-api/tests/likes.rs              |  8 ++-
 crates/chorus-api/tests/links.rs              | 11 ++--
 crates/chorus-api/tests/openapi.rs            | 10 +++-
 crates/chorus-api/tests/ownership.rs          |  6 +-
 crates/chorus-api/tests/per_user.rs           | 14 +++--
 crates/chorus-api/tests/playlists.rs          | 60 +++++++++++++------
 crates/chorus-api/tests/scopes.rs             | 20 +++++--
 crates/chorus-auth/src/pairing.rs             |  8 ++-
 crates/chorus-client-core/src/api.rs          | 38 +++++++++---
 crates/chorus-client-core/src/player/tests.rs |  7 +--
 crates/chorus-client-core/src/playlists.rs    |  6 +-
 crates/chorus-client-core/tests/admin.rs      |  4 +-
 crates/chorus-client-core/tests/playlists.rs  |  8 ++-
 crates/chorus-domain/src/catalog.rs           | 10 +++-
 crates/chorus-server/src/api_ports.rs         | 10 +++-
 crates/chorus-server/src/main.rs              |  3 +-
 crates/chorus-services/src/scanner.rs         |  8 ++-
 crates/chorus-services/src/scans.rs           |  3 +-
 crates/chorus-store/src/auth.rs               | 25 +++++---
 crates/chorus-store/src/identify.rs           |  6 +-
 crates/chorus-store/src/journal.rs            | 35 ++++++++---
 crates/chorus-store/src/like.rs               |  6 +-
 crates/chorus-store/src/playlist.rs           | 27 +++++----
 crates/chorus-store/src/uid.rs                |  7 +--
 crates/chorus-subsonic/src/lib.rs             | 15 +++--
 crates/chorus-subsonic/src/payload.rs         |  7 ++-
 crates/chorus-subsonic/src/playlists.rs       | 18 +++---
 crates/chorus-subsonic/tests/http.rs          |  9 +--
 crates/chorus-wire/src/lib.rs                 |  2 +-
 crates/chorus-wire/src/sync.rs                | 68 +++++++++++++++++-----
 52 files changed, 604 insertions(+), 250 deletions(-)

### 95a33e81 — docs: mirror redesign (MIRROR.md), with open questions

- Author: alneb
- Date: 2026-12-09

 docs/INDEX.md         |   1 +
 docs/design/MIRROR.md | 106 ++++++++++++++++++++++++++++++++++++++++++++++++++
 2 files changed, 107 insertions(+)

### a0c923fd — docs(roadmap): status per milestone after session 007

- Author: alneb
- Date: 2026-12-09

 docs/ROADMAP.md | 23 ++++++++++++++++-------
 1 file changed, 16 insertions(+), 7 deletions(-)

### 35a8a0db — docs: A6 close-out audit (API-FINISH.md)

- Author: alneb
- Date: 2026-12-09

 docs/INDEX.md             |  2 ++
 docs/design/API-FINISH.md | 34 ++++++++++++++++++++++++++++++++++
 2 files changed, 36 insertions(+)

### 6b402fe4 — feat(api): router-wide scope and ownership sweeps; admin browser-only; JSON extractor rejections; survivor uuid in 308; playlist folder import is admin

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/accounts.rs              |   7 +-
 crates/chorus-api/src/catalog.rs               |   5 +-
 crates/chorus-api/src/curation.rs              |   7 +-
 crates/chorus-api/src/extract.rs               |  65 ++++
 crates/chorus-api/src/imports.rs               |  33 +-
 crates/chorus-api/src/lib.rs                   |  16 +-
 crates/chorus-api/src/library.rs               |   5 +-
 crates/chorus-api/src/likes.rs                 |   6 +-
 crates/chorus-api/src/links.rs                 |   8 +-
 crates/chorus-api/src/login.rs                 |  13 +-
 crates/chorus-api/src/pairing.rs               |  51 +--
 crates/chorus-api/src/per_user.rs              |   6 +-
 crates/chorus-api/src/playlists.rs             |   5 +-
 crates/chorus-api/src/plays.rs                 |   6 +-
 crates/chorus-api/src/queue.rs                 |   2 +-
 crates/chorus-api/src/sinks.rs                 |   5 +-
 crates/chorus-api/src/sync.rs                  |   5 +-
 crates/chorus-api/tests/accounts.rs            |  25 --
 crates/chorus-api/tests/admin.rs               |  28 ++
 crates/chorus-api/tests/common/mod.rs          |  23 +-
 crates/chorus-api/tests/curation.rs            |  18 +-
 crates/chorus-api/tests/library.rs             |  35 +-
 crates/chorus-api/tests/openapi.rs             |  24 ++
 crates/chorus-api/tests/ownership.rs           | 224 ++++++++++++
 crates/chorus-api/tests/scopes.rs              | 187 ++++++++++
 crates/chorus-client-core/src/api.rs           |  83 +----
 crates/chorus-client-core/tests/admin.rs       |  32 +-
 crates/chorus-client-core/tests/support/mod.rs |   5 +-
 crates/chorus-wire/src/error.rs                |  11 +
 crates/chorus-wire/src/imports.rs              |   7 +-
 docs/api/openapi.json                          | 449 +++++++++----------------
 docs/design/API-ADMIN.md                       |  17 +-
 docs/design/API-SURFACE.md                     |  14 +-
 web/src/lib/api/schema.ts                      | 297 ++++++++--------
 34 files changed, 1040 insertions(+), 684 deletions(-)

### edc2b2ed — merge: A6 accounts, devices, sinks, imports and admin routes

- Author: alneb
- Date: 2026-12-09

### 2e35e5f5 — fix(api): admin routes clippy-clean after rebase; per_user uses store_call; chorusd serve split (ports helper, beside_db)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/tests/accounts.rs      | 16 ++++++++++------
 crates/chorus-client-core/tests/admin.rs |  7 +++----
 crates/chorus-server/src/api_ports.rs    | 10 ++++++++--
 crates/chorus-server/src/main.rs         | 16 +++++++---------
 crates/chorus-store/src/auth.rs          |  2 +-
 docs/design/API-ADMIN.md                 |  2 +-
 6 files changed, 30 insertions(+), 23 deletions(-)

### 623e724e — docs: session log (three A6 merges, owner answers)

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 274 +++++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 251 insertions(+), 23 deletions(-)

### dbc19b41 — merge: A6 curation routes (reviews, history/undo, merges, scans, stats, jobs, curate grant)

- Author: alneb
- Date: 2026-12-09

### 048b229b — merge: A6 library reads on the new model (release groups, editions, copies, credits, artist profile, /stream/copies)

- Author: alneb
- Date: 2026-12-09

### a935d2a3 — feat(api): accounts, devices, sinks, imports and admin routes (A6): /api/me password+logout, /api/devices, /api/admin/{users,devices,sinks,playlist-files/sync}, /api/sinks (LB token, Last.fm web-auth, enable/disable/remove/retry), /api/imports (multipart, background), /api/playlists/imports; ports seam; client-core calls; web client regenerated

- Author: alneb
- Date: 2026-12-09

 ...6cfc98fcbe229c33c98d90a27869e05b3dd32af15b.json |   88 +
 ...0b48c5260f4aefc6488c2483f05c71022f77a2544f.json |   21 +
 ...25ca0a4f1ac62aa12f189bc1fc767df960914fcf2.json} |    6 +-
 ...78946902673f0d8e42f0bef67487fe354206fbc7e1.json |  170 +
 Cargo.lock                                         |   46 +
 crates/chorus-api/Cargo.toml                       |    5 +-
 crates/chorus-api/src/accounts.rs                  |  390 ++
 crates/chorus-api/src/imports.rs                   |  289 ++
 crates/chorus-api/src/lib.rs                       |   38 +
 crates/chorus-api/src/per_user.rs                  |    2 +-
 crates/chorus-api/src/playlists.rs                 |   28 +-
 crates/chorus-api/src/ports.rs                     |  202 +
 crates/chorus-api/src/sinks.rs                     |  234 +
 crates/chorus-api/src/store_call.rs                |   32 +
 crates/chorus-api/tests/accounts.rs                |  375 ++
 crates/chorus-api/tests/admin.rs                   |  181 +
 crates/chorus-api/tests/common/mod.rs              |    1 +
 crates/chorus-api/tests/connect.rs                 |    1 +
 crates/chorus-api/tests/library.rs                 |    1 +
 crates/chorus-api/tests/sync.rs                    |    1 +
 crates/chorus-client-core/Cargo.toml               |    2 +-
 crates/chorus-client-core/src/api.rs               |  155 +-
 crates/chorus-client-core/tests/admin.rs           |   81 +
 crates/chorus-client-core/tests/support/mod.rs     |   14 +
 crates/chorus-domain/src/openapi.rs                |    3 +
 crates/chorus-server/Cargo.toml                    |    2 +
 crates/chorus-server/src/api_ports.rs              |  157 +
 crates/chorus-server/src/lib.rs                    |    1 +
 crates/chorus-server/src/main.rs                   |   13 +-
 crates/chorus-server/src/sinks.rs                  |    4 +-
 crates/chorus-services/src/playlist_files/sync.rs  |    8 +-
 crates/chorus-store/src/auth.rs                    |   98 +
 crates/chorus-store/src/lib.rs                     |    4 +-
 crates/chorus-store/src/sink.rs                    |   30 +-
 crates/chorus-wire/src/accounts.rs                 |  104 +
 crates/chorus-wire/src/imports.rs                  |  127 +
 crates/chorus-wire/src/lib.rs                      |    3 +
 crates/chorus-wire/src/sinks.rs                    |   86 +
 docs/CREDITS.md                                    |    2 +
 docs/api/openapi.json                              | 4879 +++++++++++++++-----
 docs/design/API-ADMIN.md                           |  108 +
 web/src/lib/api/schema.ts                          | 3252 ++++++++++---
 42 files changed, 9390 insertions(+), 1854 deletions(-)

### 2b6a20f2 — feat(api): curation routes green: admin test credential, clippy fixes, prior-art credits

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/tests/curation.rs | 28 ++++++++++++++++++++--------
 crates/chorus-store/src/journal.rs  | 10 +++++-----
 docs/CREDITS.md                     |  2 ++
 3 files changed, 27 insertions(+), 13 deletions(-)

### b436e240 — feat(web): regenerated client for the library-model routes; docs: API-LIBRARY-MODEL.md, credits; clippy fixes

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/catalog.rs           |  15 +-
 crates/chorus-client-core/tests/catalog.rs |   4 +-
 crates/chorus-store/src/catalog.rs         |   4 +-
 docs/CREDITS.md                            |   2 +
 docs/design/API-LIBRARY-MODEL.md           | 144 ++++++
 web/src/lib/api/schema.ts                  | 760 +++++++++++++++++++++++++++++
 6 files changed, 917 insertions(+), 12 deletions(-)

### e12344ca — docs: owner answers on Subsonic createPlaylist, user settings table, stars ids-only

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md             | 118 +++++++++++++++++++++++++++++++++++++++-----
 docs/design/API-PER-USER.md |   2 +
 2 files changed, 108 insertions(+), 12 deletions(-)

### 8e385847 — merge: A6 per-user marks (stars, ratings, exclusions) and Subsonic playlists

- Author: alneb
- Date: 2026-12-09

### 16b0b53f — feat(api): library-model routes (release groups, editions, recordings, copies, artist profiles), /stream/copies/{id}, client-core calls, tests

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/tests/library_model.rs   |  282 +++++
 crates/chorus-client-core/src/catalog.rs   |   46 +
 crates/chorus-client-core/src/lib.rs       |    1 +
 crates/chorus-client-core/tests/catalog.rs |   32 +
 docs/api/openapi.json                      | 1685 +++++++++++++++++++++++++++-
 5 files changed, 2025 insertions(+), 21 deletions(-)

### 38979473 — feat(api): curation openapi (LibraryEntity component, snapshot), web client regenerated, API-CURATION.md

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/openapi.rs |    4 +-
 docs/api/openapi.json            | 4451 ++++++++++++++++++++++++++++----------
 docs/design/API-CURATION.md      |  151 ++
 web/src/lib/api/schema.ts        | 1091 +++++++++-
 4 files changed, 4506 insertions(+), 1191 deletions(-)

### 7e0b9390 — feat(api): unique operation ids (playlist handlers use main's explicit ids); web client regenerated with uuid branding (generator and client.ts as on main); subsonic: need_device helper, clippy clean; per-user doc: clients and OpenAPI section

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/playlists.rs          |   10 +-
 crates/chorus-client-core/tests/per_user.rs |    4 +-
 crates/chorus-subsonic/src/lib.rs           |   28 +-
 crates/chorus-subsonic/src/playlists.rs     |   40 +-
 docs/api/openapi.json                       |   10 +-
 docs/design/API-PER-USER.md                 |   11 +
 web/scripts/gen-api.mjs                     |   21 +-
 web/src/lib/api/client.ts                   |    6 +-
 web/src/lib/api/schema.ts                   | 2108 +++++++++++++++++++++++----
 9 files changed, 1933 insertions(+), 305 deletions(-)

### 978bc79c — feat(store): library-model catalog reads; sqlx data

- Author: alneb
- Date: 2026-12-09

 ...f4ed4cfd2760a9b74a499e2a3bae7f7ff6b9403ec6.json | 160 +++++++++++++
 ...388d498e75f40be06c5dff5e3faeadb15e2a83de6a.json |  26 +++
 ...942938d1ce1db46a016a987caa207dc38115b9e969.json | 110 +++++++++
 ...5a19ffa0cd3c0305b845e0e6cfecc551ac4883d511.json |  98 ++++++++
 ...44b5eca91fe309d312dbd14c5dec6f191af371782e.json | 110 +++++++++
 ...48fa2f85e57718d8c942181f18694f8846fc3ff1ee.json | 254 +++++++++++++++++++++
 ...e2029f1087d21b1dffb05665c7673caaadebfa41cf.json | 155 +++++++++++++
 ...7b8ba9578d3222e385b76d9dc9a081ded7485f6ab1.json |  86 +++++++
 ...d9d4f7614620647f1650b7fde34e1943615f66c1e1.json |  62 +++++
 ...42882d52636e2e40b3bdd8c6d45ad0be0e0a2da61c.json | 227 ++++++++++++++++++
 ...2cf101c96f3ab2b71e5360c2a31140279b17994b45.json |  26 +++
 ...934949f28c8bb6ed3a9e66903f66c49bc76a9e6a46.json |  74 ++++++
 ...51a8e10dceb522540982cefe397b1487033625f467.json |  93 ++++++++
 ...d4027794e4b599d343b6ab4c84dddd3fe5a57353aa.json |  26 +++
 ...2f973786cfddcf3188dbc214f3038c6beed0d9f0cc.json |  38 +++
 ...0e82507ee3160f3da1d013d6e3c3108903035a8b41.json |  26 +++
 ...6fc4483ff123f1ba7164f4f6f23998a2db711a622.json} |   4 +-
 17 files changed, 1573 insertions(+), 2 deletions(-)

### b7f242f5 — build: capped.sh caps the build cache on disk (CAP_TARGET_GB, default 40); owner decisions: mirror covers all reads, safe offline writes, post-merge order

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 26 ++++++++++++++++++++------
 1 file changed, 20 insertions(+), 6 deletions(-)

### 26d5de06 — merge main into curation branch

- Author: alneb
- Date: 2026-12-09

### b8e3ec48 — test(store): journal reads, undo refusals, inbox and job counts; sqlx data

- Author: alneb
- Date: 2026-12-09

 ...1c89f100b41aea914ad8d5ae5a8378e625f80ad61.json} |  18 ++-
 ...3d187cb9253e562fdb725f946d7c8edb73d5fccdaa.json |  78 ++++++++++++
 ...f78b5f8881227ef94c3a401d129b75bb349588df18.json |  64 ++++++++++
 ...7669eea2324e9847b3032cb7e67665c1461ecd7659.json |  12 --
 ...30943071d480c5902d7baea949afecd821f6c2d5e1.json |  35 ++++++
 ...52588f9f7ff015f0fa60f85b0b14174b68afbdc168.json |  21 ++++
 ...41919ffdb5b0307ca8a96574f209c00a140c472088.json |  12 ++
 ...90985d52a45516a6fd38d825d5331c75af29f47e3a.json |  12 ++
 ...29ba83b8e577e711a887402d8dcefe2ac7b1baedd.json} |  34 +++--
 ...bdb43b476be2c385e62b3ef51037c944ede0b50d8.json} |  34 +++--
 ...85a1aaff6320ad19a4a5db79e8f5e1917511d7115.json} |  34 +++--
 ...2b9fdf330bef21a5d93a22a05ff1a7e3ea43376b4a.json |  71 +++++++++++
 ...2efe5f8944663105baf2ce441637eb926161c1298d.json |  64 ++++++++++
 ...4ea0b1b39eb77ac0d3c50375a3fdafd57de7affdc.json} |  16 +--
 ...0d9944844b7f749a15684b631b9526ae3a74e7135f.json |  12 --
 ...bab828c99e7261d2a2275a12e2633f21d7cb847f1.json} |  18 ++-
 ...f8cf9a618161ad457db8c73295bd31daa9d0d325e.json} |  34 +++--
 ...5f9018760ccf6e656771480cf1f886d6203e759c6.json} |  22 +++-
 ...be55cba0f12b9e34b5840da9cca92be3070e61854b.json |  12 ++
 ...2348ad351b749c564d13c73ba40d0d0a0a2090722.json} |  32 ++++-
 ...8105dada4dc77eb8acb8083b3a9b50adb7bb93fb67.json |  26 ++++
 ...58fe2c87c543713c9b8fae313a9524b6dbbd1f439b.json | 122 ++++++++++++++++++
 crates/chorus-client-core/src/connect.rs           |   2 +
 crates/chorus-store/src/journal.rs                 | 138 +++++++++++++++++++++
 24 files changed, 832 insertions(+), 91 deletions(-)

### f55f44e0 — Merge branch 'main' into worktree-agent-a8fc14d692e9a0eb1

- Author: alneb
- Date: 2026-12-09

### 555caa59 — wip(api): library model catalog reads (domain, store, wire, api draft)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/catalog.rs       | 314 +++++++++++
 crates/chorus-api/src/lib.rs           |   9 +
 crates/chorus-api/src/library.rs       |  63 ++-
 crates/chorus-domain/src/asset.rs      |   8 +
 crates/chorus-domain/src/catalog.rs    | 233 ++++++++
 crates/chorus-domain/src/lib.rs        |   2 +
 crates/chorus-domain/src/openapi.rs    |  16 +
 crates/chorus-services/src/playback.rs |  28 +-
 crates/chorus-store/src/browse.rs      |  24 +-
 crates/chorus-store/src/catalog.rs     | 983 +++++++++++++++++++++++++++++++++
 crates/chorus-store/src/lib.rs         |   5 +
 crates/chorus-wire/src/catalog.rs      | 267 +++++++++
 crates/chorus-wire/src/lib.rs          |   1 +
 13 files changed, 1918 insertions(+), 35 deletions(-)

### cc2901f4 — docs: session log (client parity, mirror decision, agents resumed)

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 65 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 61 insertions(+), 4 deletions(-)

### ab870b96 — wip(api): curation routes, curate grant, journal reads, scan handle (unverified checkpoint)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/curation.rs              | 481 +++++++++++++++++++++++
 crates/chorus-api/src/lib.rs                   |  34 +-
 crates/chorus-api/src/openapi.rs               |   4 +-
 crates/chorus-api/src/sync.rs                  |  42 ++-
 crates/chorus-api/tests/common/mod.rs          |   1 +
 crates/chorus-api/tests/connect.rs             |   1 +
 crates/chorus-api/tests/curation.rs            | 286 ++++++++++++++
 crates/chorus-api/tests/library.rs             |   1 +
 crates/chorus-api/tests/sync.rs                |   1 +
 crates/chorus-auth/src/pairing.rs              |   2 +-
 crates/chorus-client-core/src/api.rs           | 116 +++++-
 crates/chorus-client-core/tests/support/mod.rs |   1 +
 crates/chorus-domain/src/curation.rs           | 140 +++++++
 crates/chorus-domain/src/entity.rs             |   6 +-
 crates/chorus-domain/src/id.rs                 |   1 +
 crates/chorus-domain/src/identity.rs           |   1 +
 crates/chorus-domain/src/lib.rs                |   1 +
 crates/chorus-domain/src/openapi.rs            |   9 +
 crates/chorus-server/src/lib.rs                |  11 +-
 crates/chorus-server/src/main.rs               |   1 +
 crates/chorus-services/src/lib.rs              |   1 +
 crates/chorus-services/src/scanner.rs          |  81 +++-
 crates/chorus-services/src/scans.rs            | 133 +++++++
 crates/chorus-store/migrations/0001_schema.sql |   5 +
 crates/chorus-store/src/auth.rs                |  62 +--
 crates/chorus-store/src/identify.rs            |  17 +-
 crates/chorus-store/src/journal.rs             | 502 +++++++++++++++++++++++++
 crates/chorus-store/src/lib.rs                 |   4 +-
 crates/chorus-store/src/merge.rs               |  66 +++-
 crates/chorus-store/src/review.rs              |  86 +++--
 crates/chorus-store/src/uid.rs                 |   3 +-
 crates/chorus-wire/src/curation.rs             | 289 ++++++++++++++
 crates/chorus-wire/src/lib.rs                  |   1 +
 crates/chorus-wire/src/login.rs                |   3 +
 crates/chorus-wire/src/sync.rs                 |   4 +
 35 files changed, 2296 insertions(+), 101 deletions(-)

### 27d16c26 — feat(client): client-core playlist calls; web client regenerated with branded uuid ids; unique operationIds (test); owner decisions: clients updated per feature, mirror parity by test

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/playlists.rs           |   10 +-
 crates/chorus-api/tests/openapi.rs           |   17 +
 crates/chorus-client-core/src/api.rs         |   16 +-
 crates/chorus-client-core/src/lib.rs         |    1 +
 crates/chorus-client-core/src/playlists.rs   |  113 +++
 crates/chorus-client-core/tests/playlists.rs |   48 +
 docs/api/openapi.json                        |   10 +-
 web/scripts/gen-api.mjs                      |   21 +-
 web/src/lib/api/client.ts                    |    6 +-
 web/src/lib/api/schema.ts                    | 1302 ++++++++++++++++++++++----
 10 files changed, 1354 insertions(+), 190 deletions(-)

### 478fb191 — feat(client-core): stars, ratings, exclusions calls (StarOn, MarkOn); openapi: path enums as components, personal tag; per-user design doc

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/openapi.rs            |    7 +-
 crates/chorus-api/tests/per_user.rs         |    5 +-
 crates/chorus-client-core/src/api.rs        |   83 ++-
 crates/chorus-client-core/tests/per_user.rs |   39 +
 docs/CREDITS.md                             |    2 +
 docs/api/openapi.json                       | 1075 +++++++++++++++++++++++++--
 docs/design/API-PER-USER.md                 |  116 +++
 7 files changed, 1261 insertions(+), 66 deletions(-)

### 1d5d29a3 — feat(domain): Copy entity marker with CopyId/CopyUid and HasUid (copies never merge)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-domain/src/entity.rs |  6 ++++++
 crates/chorus-domain/src/id.rs     |  2 ++
 crates/chorus-store/src/uid.rs     | 13 +++++++++++++
 3 files changed, 21 insertions(+)

### ac305f6f — feat(api): per-user marks (A6): /api/stars, /api/ratings, /api/exclusions by {kind}/{uuid}; Subsonic playlists (getPlaylists, getPlaylist, createPlaylist, updatePlaylist, deletePlaylist; pl-<uuid> ids); store: stars list, star_release_group, playlist created_at, EntryFacts::hints

- Author: alneb
- Date: 2026-12-09

 ...0f588f124d91f607d812e8bfff8cdb4c1cd65bff4.json} |  24 +-
 ...24f8f4e96153101207cfb47c0c75488155ef249583.json |  50 ++++
 crates/chorus-api/src/found.rs                     |  23 +-
 crates/chorus-api/src/lib.rs                       |   8 +
 crates/chorus-api/src/per_user.rs                  | 297 +++++++++++++++++++++
 crates/chorus-api/src/playlists.rs                 |  25 +-
 crates/chorus-api/tests/per_user.rs                | 193 +++++++++++++
 crates/chorus-domain/src/openapi.rs                |  16 ++
 crates/chorus-domain/src/rating.rs                 |  22 ++
 crates/chorus-store/src/like.rs                    |  36 ++-
 crates/chorus-store/src/playlist.rs                |   4 +-
 crates/chorus-store/src/playlist_mirror.rs         |  18 +-
 crates/chorus-subsonic/src/ids.rs                  |  13 +-
 crates/chorus-subsonic/src/lib.rs                  |  45 +++-
 crates/chorus-subsonic/src/payload.rs              |  41 ++-
 crates/chorus-subsonic/src/playlists.rs            | 196 ++++++++++++++
 crates/chorus-subsonic/tests/http.rs               |  86 ++++++
 crates/chorus-wire/src/lib.rs                      |   1 +
 crates/chorus-wire/src/per_user.rs                 |  98 +++++++
 19 files changed, 1154 insertions(+), 42 deletions(-)

### feeec250 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 34 +++++++++++++++++++++++++++++++---
 1 file changed, 31 insertions(+), 3 deletions(-)

### b809f4cd — feat(api): deleting a playlist folder keeps or deletes its contents (?contents=keep|delete, keep by default); standing rule: every feature ships with its API

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/playlists.rs   | 26 ++++++++++++++-----
 crates/chorus-api/tests/playlists.rs | 15 ++++++++---
 crates/chorus-domain/src/openapi.rs  |  1 +
 crates/chorus-domain/src/playlist.rs | 10 ++++++++
 crates/chorus-store/src/playlist.rs  | 50 ++++++++++++++++++++++++++++--------
 docs/api/openapi.json                | 15 ++++++++++-
 docs/design/API-SURFACE.md           |  6 ++++-
 7 files changed, 101 insertions(+), 22 deletions(-)

### a142d7e9 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 46 +++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 43 insertions(+), 3 deletions(-)

### d3d588e5 — feat(api): playlist routes (A6 step 2): list/create/get/patch/delete, entries add/move/remove/match, members, folders, deleted imports; NotAllowed (403) for role refusals; folder names unique at the top level too; shared playable-track lookup

- Author: alneb
- Date: 2026-12-09

 ...5484e357baddcb0b1756cd5861b7ddcdaf883ed5ec.json |   26 +
 ...5b8471378c8a65ea2ff7810080fc755009000fc32.json} |   18 +-
 crates/chorus-api/src/lib.rs                       |   16 +
 crates/chorus-api/src/library.rs                   |    6 +-
 crates/chorus-api/src/playlists.rs                 |  458 ++++++
 crates/chorus-api/tests/common/mod.rs              |   20 +
 crates/chorus-api/tests/likes.rs                   |   15 +-
 crates/chorus-api/tests/links.rs                   |   15 +-
 crates/chorus-api/tests/playlists.rs               |  252 ++++
 crates/chorus-domain/src/openapi.rs                |    4 +
 crates/chorus-domain/src/playlist.rs               |   16 +-
 crates/chorus-store/migrations/0001_schema.sql     |    6 +-
 crates/chorus-store/src/browse.rs                  |   24 +
 crates/chorus-store/src/lib.rs                     |    2 +-
 crates/chorus-store/src/playlist.rs                |   23 +-
 crates/chorus-store/src/playlist_mirror.rs         |   15 +-
 crates/chorus-wire/src/lib.rs                      |    1 +
 crates/chorus-wire/src/playlists.rs                |  255 ++++
 docs/api/openapi.json                              | 1458 +++++++++++++++++++-
 docs/design/API-SURFACE.md                         |   10 +
 20 files changed, 2569 insertions(+), 71 deletions(-)

### 378ab57b — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 37 ++++++++++++++++++++++++++++++++++---
 1 file changed, 34 insertions(+), 3 deletions(-)

### 5393ce4e — feat(store): playlist reads and folder edits the routes need: one playlist with its owner's name, members, move a playlist, rename/move/delete folders (contents move up, cycles refused, files below re-revisioned); typed uids on playlist and entry rows

- Author: alneb
- Date: 2026-12-09

 ...8d0b4ed0a88578550f32e7f32b0d466865eea20c0a.json |  12 +
 ...206db018b436e8a147984346179678208390a4d77d.json |  26 +++
 ...169df392d262a3ae8381c47bd1f6436da329c23fa.json} |  34 ++-
 ...c36a24791b7ac4b0f998cd9be540ca4b1bb6b83f2a.json |  21 ++
 ...8fbe7eb556240bf410ba08d110b3844552c6fa9318.json |  26 +++
 ...4b728d6654ccc9e58115c3dd71316c7160c7c077cf.json |  12 +
 ...c1af3d318226811e0c6f9f9eaef9cf22df907078a8.json |  12 +
 ...bc83097638b7a742e13cc20ab6479009222b556191.json |  12 +
 ...a7d5cf45d3987dc342c14fba7d585173ec898973d4.json |  12 +
 ...0256750e51eeffe3bd712d21476df47856b07b8cd5.json |  50 +++++
 ...206fe317b23efb5aa0748d5c7dc02c1e27cb723669.json |  12 +
 .../chorus-services/src/playlist_files/import.rs   |   2 +-
 crates/chorus-services/src/playlist_files/sync.rs  |   4 +-
 crates/chorus-store/src/playlist.rs                | 247 ++++++++++++++++++++-
 14 files changed, 456 insertions(+), 26 deletions(-)

### 998efa7e — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 95 +++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 92 insertions(+), 3 deletions(-)

### 439e87d5 — feat(api): public uuids for every library entity and playlist (A6 step 1): Uid<T> beside Id<T>, merged-away ids answer 308 or follow silently, retired uuids for deletes, Subsonic ar-/al-/tr-<uuid>, client mirror keyed by uuid; coverage audit and playlist route plan in API-SURFACE

- Author: alneb
- Date: 2026-12-09

 ...6c49e550a93a95bcf3db6d7a06dfba592fa9a9f3e.json} |    6 +-
 ...6c5111a2c4754319e0a77d102382940562772aba88.json |   45 -
 ...961949c77fbde07671f64d0555908de0debe502305.json |   45 +
 ...83368433e16175ed55785502c4aa320c9e6583b6b.json} |   10 +-
 ...7ebc58f03dd9646df08bad1f3660e1ae91d8161be6.json |   57 +
 ...d10f486bc87f73b00d90ec6e158cd87a5d0f58f39.json} |   42 +-
 ...33c8ed0df3cab1209a9ca6f17bce74db97787e130.json} |   18 +-
 ...b421cc429e99d257178c9c0e541c8ebd42da427c64.json |   33 -
 ...a3dc3d5be1c9473c3f8757cd325d818fcb366baca.json} |   80 +-
 Cargo.lock                                         |    1 +
 crates/chorus-api/Cargo.toml                       |    1 +
 crates/chorus-api/src/found.rs                     |   79 +
 crates/chorus-api/src/lib.rs                       |   11 +
 crates/chorus-api/src/library.rs                   |   75 +-
 crates/chorus-api/src/likes.rs                     |   27 +-
 crates/chorus-api/src/links.rs                     |   26 +-
 crates/chorus-api/src/plays.rs                     |   15 +-
 crates/chorus-api/src/queue.rs                     |    2 +-
 crates/chorus-api/src/sync.rs                      |   49 +-
 crates/chorus-api/tests/auth.rs                    |    7 +-
 crates/chorus-api/tests/connect.rs                 |   15 +-
 crates/chorus-api/tests/library.rs                 |   70 +-
 crates/chorus-api/tests/likes.rs                   |    9 +-
 crates/chorus-api/tests/links.rs                   |   15 +-
 crates/chorus-api/tests/openapi.rs                 |   15 +-
 crates/chorus-api/tests/plays.rs                   |   16 +-
 .../migrations/0002_public_ids.sql                 |   84 +
 crates/chorus-client-core/src/api.rs               |   22 +-
 crates/chorus-client-core/src/mirror.rs            |  122 +-
 crates/chorus-client-core/src/outbox.rs            |   11 +-
 crates/chorus-client-core/src/player.rs            |   14 +-
 crates/chorus-client-core/src/player/tests.rs      |   29 +-
 crates/chorus-client-core/src/queue_sync.rs        |    8 +-
 crates/chorus-client-core/src/sync.rs              |   59 +-
 crates/chorus-client-core/tests/audio.rs           |    4 +-
 crates/chorus-client-core/tests/connect.rs         |    8 +-
 crates/chorus-client-core/tests/plays.rs           |   12 +-
 crates/chorus-client-core/tests/support/mod.rs     |    6 +-
 crates/chorus-client-core/tests/sync.rs            |    4 +-
 crates/chorus-domain/src/entity.rs                 |    6 +-
 crates/chorus-domain/src/id.rs                     |  119 +
 crates/chorus-domain/src/openapi.rs                |   22 +-
 crates/chorus-domain/src/queue.rs                  |   24 +-
 crates/chorus-server/tests/e2e.rs                  |    4 +-
 crates/chorus-store/migrations/0001_schema.sql     |   30 +-
 crates/chorus-store/src/browse.rs                  |   51 +-
 crates/chorus-store/src/lib.rs                     |    2 +
 crates/chorus-store/src/queue.rs                   |   32 +-
 crates/chorus-store/src/sync.rs                    |   16 +-
 crates/chorus-store/src/uid.rs                     |  263 ++
 crates/chorus-store/src/write.rs                   |    4 +-
 crates/chorus-subsonic/src/ids.rs                  |   75 +-
 crates/chorus-subsonic/src/lib.rs                  |   22 +-
 crates/chorus-subsonic/src/payload.rs              |   20 +-
 crates/chorus-subsonic/tests/http.rs               |  131 +-
 crates/chorus-wire/src/lib.rs                      |    7 +-
 crates/chorus-wire/src/library.rs                  |   24 +-
 crates/chorus-wire/src/likes.rs                    |    6 +-
 crates/chorus-wire/src/links.rs                    |   10 +-
 crates/chorus-wire/src/plays.rs                    |    6 +-
 crates/chorus-wire/src/queue.rs                    |    4 +-
 crates/chorus-wire/src/sync.rs                     |   47 +-
 docs/INDEX.md                                      |    2 +
 docs/REFACTOR-public-ids.md                        |   47 +
 docs/api/openapi.json                              | 3601 ++++++++++----------
 docs/design/API-SURFACE.md                         |   70 +
 66 files changed, 3499 insertions(+), 2298 deletions(-)

### 2da2f30b — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 33 ++++++++++++++++++++++++++++++---
 1 file changed, 30 insertions(+), 3 deletions(-)

### 4205997e — fix(playlists): files other players read right (no #EXTINF for file-less entries, locations re-based per file), Jellyfin-style rewrites keep ids and file-less entries; research/12 players

- Author: alneb
- Date: 2026-12-09

 .../chorus-services/src/playlist_files/import.rs   |   2 +-
 crates/chorus-services/src/playlist_files/m3u8.rs  |  82 ++++++--
 crates/chorus-services/src/playlist_files/sync.rs  | 161 +++++++++++++--
 docs/INDEX.md                                      |   1 +
 docs/ROADMAP.md                                    |   1 +
 docs/research/12-playlist-players.md               | 217 +++++++++++++++++++++
 6 files changed, 432 insertions(+), 32 deletions(-)

### 17b47a7c — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 37 ++++++++++++++++++++++++++++++++++---
 1 file changed, 34 insertions(+), 3 deletions(-)

### 53336945 — feat(playlists): a deleted import stays deleted (tombstones per source path and URI), chorusd playlist deleted|restore

- Author: alneb
- Date: 2026-12-09

 ...4e63cb80c08aa2201eeb457028935ee68c0af08015.json | 12 ++++
 ...ebe3a19706613f8d744182adf88b7093e05c0393af.json | 12 ++++
 ...f7cdea157d2e03367796df0bb6612e29c623a69884.json | 21 +++++++
 ...a2fca7f4714e9cba4bf2f693179cd59251a9f1f010.json | 50 ++++++++++++++++
 crates/chorus-server/src/playlists.rs              | 24 +++++++-
 .../chorus-services/src/playlist_files/import.rs   | 29 ++++++++++
 crates/chorus-store/migrations/0001_schema.sql     | 11 ++++
 crates/chorus-store/src/lib.rs                     |  2 +-
 crates/chorus-store/src/playlist.rs                | 66 +++++++++++++++++++++-
 docs/REFACTOR-base-schema.md                       |  2 +-
 10 files changed, 225 insertions(+), 4 deletions(-)

### 83176927 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 52 +++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 49 insertions(+), 3 deletions(-)

### b80550b0 — feat(playlists): import playlists where they are (JSPF/XSPF/M3U8, ListenBrainz lists as external), chorusd playlist import|sync, the mirror in serve; entries paired by identity; FAT-folded path and name fixes from the owner's files (A5 done)

- Author: alneb
- Date: 2026-12-09

 ...49559150feb66f68c0c008c5cd2ce4ec8d2d176714.json |  26 ++
 ...f0fe69cebe7755bb9d3d67d735ac1278111505ac3a.json |  26 ++
 ...36f338c64fee60bffa089b84ad268da7ca016ee36.json} |  40 +-
 ...8484293e59cdbe9a5d791b4e4a69848ba8ba618644.json |  38 ++
 ...b1917d6bc75b2fff4a15bbee60b68e20494ffd7172.json |  26 --
 ...a6842bfd25bbda24ab88fabf0a083ec8b67449822c.json |  26 ++
 ...d8cf91eaa06deaa8837119be8853ddd7bd837012f.json} |   6 +-
 ...ebe35dc328cf6f608753bdcc46e18ade8cd00ee828.json |  38 ++
 crates/chorus-domain/src/playlist.rs               |  18 +
 crates/chorus-server/src/lib.rs                    |   5 +-
 crates/chorus-server/src/main.rs                   |  74 +++-
 crates/chorus-server/src/playlists.rs              |  94 +++++
 .../chorus-services/src/playlist_files/import.rs   | 404 +++++++++++++++++++++
 crates/chorus-services/src/playlist_files/jspf.rs  |  12 +-
 crates/chorus-services/src/playlist_files/m3u8.rs  |  24 +-
 crates/chorus-services/src/playlist_files/mod.rs   |   3 +
 crates/chorus-services/src/playlist_files/sync.rs  |  69 +++-
 crates/chorus-services/src/playlist_files/xspf.rs  |   4 +-
 crates/chorus-store/src/playlist.rs                |  54 ++-
 crates/chorus-store/src/playlist_mirror.rs         |  59 ++-
 crates/chorus-subsonic/src/lib.rs                  |   3 +-
 docs/CREDITS.md                                    |   2 +
 docs/REFACTOR-base-schema.md                       |  15 +
 docs/ROADMAP.md                                    |   3 +-
 docs/design/STORE.md                               |   6 +
 docs/research/11-playlist-libraries.md             |  18 +
 26 files changed, 1009 insertions(+), 84 deletions(-)

### 1ace249f — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 28 +++++++++++++++++++++++++---
 1 file changed, 25 insertions(+), 3 deletions(-)

### 856081f8 — feat(services): two-way playlist file sync: atomic M3U8/XSPF writes, outside edits read back, conflicts keep every entry, renames move files (A5 exit test)

- Author: alneb
- Date: 2026-12-09

 ...431a5fe70a7176791b395fb8e64f3c1f3d9db233c.json} |  18 +-
 crates/chorus-services/src/playlist_files/mod.rs   |   1 +
 crates/chorus-services/src/playlist_files/sync.rs  | 533 +++++++++++++++++++++
 crates/chorus-store/src/playlist_mirror.rs         |  30 +-
 4 files changed, 575 insertions(+), 7 deletions(-)

### 3b776235 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 53 ++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 50 insertions(+), 3 deletions(-)

### 96f0283f — feat(store): playlist mirror bookkeeping: entry facts, file rows with hash+revision, apply an outside file edit (A5 slice 3); Tree::Playlists

- Author: alneb
- Date: 2026-12-09

 ...8de9a4037d3ceeff59f9a2b152c635876f8290b8c9.json |  12 +
 ...aca2ed44dfdc3be28be99c331b945e97b9ad66082d.json |  26 ++
 ...c77f86e14b721d5a617c238cfa9c0f9b8403484b6a.json |  74 ++++
 ...b1917d6bc75b2fff4a15bbee60b68e20494ffd7172.json |  26 ++
 ...438b4197a8116c69ab7a7079336bce31647b10ec01.json |  38 ++
 ...cd6da0b8e40144282ba3b10424d2174af9b0b1c8df.json |  74 ++++
 ...309d3457f6711a7767d85f0d62462c3be4d1be561f.json |  38 ++
 ...2af136aa1b97df8751cd26a472e2d923dcdfde6c47.json |  12 +
 ...f9018aa4a0f7cf2fa058fe56b3b7a0507411feb843.json |  26 ++
 ...118ef9b9c7c652e2534ac8e063500694bc7093d569.json |  12 +
 ...601cd851660784001710c260715ec024cc74e6de88.json |  12 +
 ...159d547bef0fc90c1d9f22430045ea7fd33dcbfbb4.json |  74 ++++
 ...45b8471378c8a65ea2ff7810080fc755009000fc32.json |  62 ++++
 crates/chorus-domain/src/asset.rs                  |   4 +-
 crates/chorus-domain/src/path.rs                   |   2 +
 crates/chorus-domain/src/playlist.rs               |  25 ++
 crates/chorus-services/src/playlist_files/jspf.rs  |   7 +-
 crates/chorus-services/src/playlist_files/m3u8.rs  |  34 +-
 crates/chorus-services/src/playlist_files/mod.rs   |  54 +--
 crates/chorus-services/src/scanner.rs              |   4 +-
 crates/chorus-store/src/identify.rs                |  18 +-
 crates/chorus-store/src/lib.rs                     |   8 +-
 crates/chorus-store/src/library.rs                 |  17 +-
 crates/chorus-store/src/like.rs                    |  11 +-
 crates/chorus-store/src/merge.rs                   |   6 +-
 crates/chorus-store/src/playlist.rs                |  32 +-
 crates/chorus-store/src/playlist_mirror.rs         | 413 +++++++++++++++++++++
 crates/chorus-store/src/rating.rs                  |  12 +-
 crates/chorus-store/src/review.rs                  |  14 +-
 29 files changed, 1049 insertions(+), 98 deletions(-)

### b555f66f — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 25 ++++++++++++++++++++++---
 1 file changed, 22 insertions(+), 3 deletions(-)

### d269a225 — test(services): read the owner's real ListenBrainz playlists (54 files, opt-in); research/11 measured

- Author: alneb
- Date: 2026-12-09

 crates/chorus-services/src/playlist_files/mod.rs | 31 ++++++++++++++++++++++++
 docs/research/11-playlist-libraries.md           | 20 ++++++++++++++-
 2 files changed, 50 insertions(+), 1 deletion(-)

### 714be0da — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 32 +++++++++++++++++++++++++++++---
 1 file changed, 29 insertions(+), 3 deletions(-)

### 2ba115a3 — feat(services): playlist file formats: M3U8 with #EXTCHORUS ids, XSPF via the xspf crate, JSPF (ListenBrainz shapes) (A5 slice 2)

- Author: alneb
- Date: 2026-12-09

 Cargo.lock                                        |  25 ++++
 Cargo.toml                                        |   2 +
 crates/chorus-services/Cargo.toml                 |   1 +
 crates/chorus-services/src/lib.rs                 |   1 +
 crates/chorus-services/src/playlist_files/jspf.rs | 147 ++++++++++++++++++
 crates/chorus-services/src/playlist_files/m3u8.rs | 172 ++++++++++++++++++++++
 crates/chorus-services/src/playlist_files/mod.rs  |  96 ++++++++++++
 crates/chorus-services/src/playlist_files/xspf.rs |  96 ++++++++++++
 8 files changed, 540 insertions(+)

### b9508fd8 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 60 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 57 insertions(+), 3 deletions(-)

### 61d3daa6 — feat(store): playlists in the DB: folders, ordered entries (fractional keys), members with viewer/editor roles, unmatched entries kept (A5 slice 1); MBID/ISRC lookups read external_id

- Author: alneb
- Date: 2026-12-09

 ...236fc9e452bfe16e315bacb0005f37fabc66f0a529.json |  12 +
 ...2d26b8f0332898fd48c8ad57b6c7c820b973a90527.json |  21 +
 ...d99d471bfd7c9ee69fca93d5ac3f15dabd539d8b57.json |  26 +
 ...2d6854bdcda0aa3dce4a1d328208a3229c04323358.json |  12 +
 ...b747e2bcef5af232d2dfab670e11ec3b64519564bd.json |  50 ++
 ...e32bb997ff3ac85b7cb570aec762ee8be0742d9a6f.json |  26 +
 ...0c583955dc86efd21ee4abdf0dcab2dc82e7908028.json |  26 +
 ...0958ec15aa84aaf9c177ce71e6009758ca7c4ad6bd.json |  26 +
 ...238e5ff090a7bc7a1ae83ce05785bb1abe0dbe808c.json |  12 +
 ...a0a374fad25b46baf024c121c8f9e92385826b789c.json |  12 +
 ...48230301a4d8c61dca5289d5cc7fe12c3de790868e.json |  26 +
 ...efe4c0a959ba0eac00479e58f394c5fae6eb9d8fa3.json | 136 ++++
 ...e1608c0cb5e1eb60fac0bb4e07f4fe57d66437ac4.json} |  10 +-
 ...43a3a8e0208d354442915da7ca1b91833939f98789.json |  38 ++
 ...81fb126b6f2399b56cbf7373f03479c385d89c3cfe.json |  26 +
 ...641c7c71c988aeb3d09f60939ff104ec4988d386a2.json |  26 -
 ...8c6be68b35c4b87906dd9a36dde4928f9f25647557.json |  12 +
 ...b26b83e44a36be44d3d27e8e969848c25af3a53354.json |  26 +
 ...019c80b7f27616b0e810b87389b8df88ad19da5953.json |  12 +
 ...bf8ab480cd1a08241525f58cb14c11c7f5ef4bed30.json |  38 ++
 ...5808070f6095ca0065b9feec9afbaa6dcfdf89b9c2.json | 110 ++++
 ...2cce0a4d7881e4199056d96ef161059be4f5baa626.json |  12 +
 ...7cc59b732d963128c71f2acc50169ffadf97966009.json |  26 +
 Cargo.lock                                         |  10 +
 Cargo.toml                                         |   2 +
 crates/chorus-domain/Cargo.toml                    |   1 +
 crates/chorus-domain/src/entity.rs                 |  23 +-
 crates/chorus-domain/src/id.rs                     |   2 +
 crates/chorus-domain/src/lib.rs                    |   2 +
 crates/chorus-domain/src/playlist.rs               | 246 ++++++++
 crates/chorus-store/migrations/0001_schema.sql     |  22 +-
 crates/chorus-store/src/lib.rs                     |   9 +
 crates/chorus-store/src/playlist.rs                | 687 +++++++++++++++++++++
 crates/chorus-store/src/scrobble.rs                |  26 +-
 34 files changed, 1706 insertions(+), 45 deletions(-)

### f0c94cde — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 31 ++++++++++++++++++++++++++++---
 1 file changed, 28 insertions(+), 3 deletions(-)

### d6987fe5 — docs: inherit + review measured on homeserver (folder splits 3 -> 1); A5 crate survey (research/11); shared playlists answered

- Author: alneb
- Date: 2026-12-09

 docs/INDEX.md                          |  2 ++
 docs/design/API-SURFACE.md             |  3 ++-
 docs/research/11-playlist-libraries.md | 17 +++++++++++++++++
 3 files changed, 21 insertions(+), 1 deletion(-)

### 11d73597 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 47 ++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 44 insertions(+), 3 deletions(-)

### 84fb1b49 — feat(store): tagless files join their folder's album (release merge) with a review item to confirm; reject undoes it (owner: inherit + review)

- Author: alneb
- Date: 2026-12-09

 ...b6fff36b12d35788d90feb8e0a2eb6914185f19e45.json |  38 +++++
 ...7669eea2324e9847b3032cb7e67665c1461ecd7659.json |  12 ++
 ...e95f901dd712d6fac4787e522e5d5a6aeca8fdbc84.json |  45 ++++++
 ...083e6a1bf28b30c5104ae8f72f76bbbb21436cac4.json} |  30 +++-
 ...b00ec5bdbb613e008b090d91ab015b9590f92bdc88.json |  52 +++++++
 ...ade06b209acdb7e51c8bd2563b6d844fe2c71728a1.json |  26 ++++
 ...c925099d55fd74c30c639f6b3daee2e01997bd2bb0.json |  38 +++++
 ...39295ace9691567083fc4dc528d0c69fb22d2aa652.json |  38 +++++
 crates/chorus-domain/src/credit.rs                 |   2 +
 crates/chorus-domain/src/identity.rs               |   4 +
 crates/chorus-services/src/scanner.rs              |  12 +-
 crates/chorus-store/migrations/0001_schema.sql     |   8 +-
 crates/chorus-store/src/identify.rs                | 172 +++++++++++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +-
 crates/chorus-store/src/library.rs                 |  46 ++++--
 crates/chorus-store/src/merge.rs                   | 131 +++++++++++++++-
 crates/chorus-store/src/review.rs                  |  43 ++++--
 docs/api/openapi.json                              | 128 ++++++++++++++-
 docs/design/STORE.md                               |   8 +
 web/src/lib/api/schema.ts                          |  35 ++++-
 20 files changed, 825 insertions(+), 45 deletions(-)

### d55340e6 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 66 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 63 insertions(+), 3 deletions(-)

### 9dd15765 — feat: A4: stars on release groups, plays on the copy heard + recording, ratings and exclusions (Subsonic setRating/userRating); merges move them; the folder rule re-measured

- Author: alneb
- Date: 2026-12-09

 ...e36caace7645ea8e61b83d181893c9cd3c1bd6326d.json |  12 +
 ...ef8688b4aea7d75d6720b8f45ccf63f1745209f5de.json |  12 -
 ...6dc8425bbb537c0843f583f292a898ead06bea61e.json} |  10 +-
 ...4f39bb26d78d88354ba3db9b795cd26cb1f7daf019.json |  12 +
 ...c7495901d4e479e8b7c4d2f6f68dec4798b8548ce4.json |  12 -
 ...651a7adb3c0f3339d215b9f18a339a41b008fd6007.json |  12 +
 ...dc981d32d8bd7b840d3384a420d96083a719f578d3.json |  12 -
 ...9c5895c124d83c829e943935960d0d95b3a8d1e02.json} |   4 +-
 ...68fc45772203a5f3c558e039380f96610cd17daba5.json |  12 +
 ...9d63d1efc6100ea16996723026608f2ecbfdb30d90.json |  50 ++++
 ...9701bb48b74461e1ff2c6df6df2d184244a238eb3b.json |  26 +++
 ...b99f3a2f09a3bbf392e25fea8e4979bd3bbcdc7924.json |  12 +
 ...2bd5d578135657e9283ab8a3f11e0a18f6150f7b08.json |  12 -
 ...406545574e28d8f58c6ce187d7cbbf89c5a53c0659.json |  26 +++
 ...04acd543d26f6858188b65ad78fa3f529e8abe4055.json |  26 +++
 ...9c386a77b176772045455d904a15d61ef842dc8150.json |  12 -
 ...3be842203db92c666684205c3dbf11d42c6a6b50fb.json |  12 +
 ...1f2901a9dcf73876ddfa1d2fc6cb0adda23308537.json} |   8 +-
 ...afc3dde04830f7684ed87fceccd5187cdbb947cb91.json |  62 +++++
 ...427080db2bf3642c87088846cf80e343b81f016107.json |  12 +
 ...8f5c5e8fdc824ae608c0a6b77496f6c06154062230.json |  45 ++++
 ...0c9554078036410bd87069b6ae045419bac736f56.json} |  10 +-
 ...9d143b4d9d386009fa5082fbdb3133d9041313ecdf.json |  12 +
 crates/chorus-client-core/src/sync.rs              |   6 +-
 crates/chorus-domain/src/change.rs                 |  36 ++-
 crates/chorus-domain/src/lib.rs                    |   2 +
 crates/chorus-domain/src/rating.rs                 |  90 ++++++++
 crates/chorus-store/migrations/0001_schema.sql     |  39 ++--
 crates/chorus-store/src/browse.rs                  |  27 ++-
 crates/chorus-store/src/lib.rs                     |   3 +-
 crates/chorus-store/src/like.rs                    | 176 ++++++++++----
 crates/chorus-store/src/merge.rs                   |   4 +-
 crates/chorus-store/src/rating.rs                  | 254 +++++++++++++++++++++
 crates/chorus-store/src/scrobble.rs                |  41 ++--
 crates/chorus-subsonic/src/lib.rs                  |  53 ++++-
 crates/chorus-subsonic/src/payload.rs              |  37 +--
 crates/chorus-subsonic/tests/http.rs               |  26 +++
 docs/REFACTOR-base-schema.md                       |   8 +
 docs/design/STORE.md                               |   9 +-
 39 files changed, 1038 insertions(+), 196 deletions(-)

### 144f448b — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 35 ++++++++++++++++++++++++++++++-----
 1 file changed, 30 insertions(+), 5 deletions(-)

### 728f3d42 — docs: A3 measured on the real library; the A6 API surface and its scopes (curate: admins, grantable)

- Author: alneb
- Date: 2026-12-09

 docs/INDEX.md                |  2 +
 docs/REFACTOR-base-schema.md | 14 +++++++
 docs/ROADMAP.md              |  2 +-
 docs/design/API-SURFACE.md   | 93 ++++++++++++++++++++++++++++++++++++++++++++
 docs/design/STORE.md         |  1 +
 5 files changed, 111 insertions(+), 1 deletion(-)

### ced2cfda — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 32 +++++++++++++++++++++++++++++---
 1 file changed, 29 insertions(+), 3 deletions(-)

### 81367a29 — feat(store): decide a review item: accept merges as the owner (undoable), reject keeps the pair apart; both become match labels (A3)

- Author: alneb
- Date: 2026-12-09

 ...bf8dc7d582f1cdc67d0f01f725478cb29e48ba0c3b.json |  26 +++
 ...02d8ef044e5a9a6b086edf1753ff6f4c30a9b9e48b.json |  12 ++
 ...b23d8a6a16547092d5426b0c6b328aeb41b8b18144.json |  86 ++++++++
 ...98b0d75280895195bc90822e1bb6066225a6224032.json |  26 +++
 ...41f249ac3adaad6fd46edab9d838be42f6f3667524.json |  26 +++
 ...f4f6d057e6964d100f0766d88749c2df16fe6bfa6f.json |  12 ++
 crates/chorus-store/src/identify.rs                |   8 +-
 crates/chorus-store/src/lib.rs                     |   6 +
 crates/chorus-store/src/review.rs                  | 224 +++++++++++++++++++++
 9 files changed, 422 insertions(+), 4 deletions(-)

### 3c147b47 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 28 +++++++++++++++++++++++++---
 1 file changed, 25 insertions(+), 3 deletions(-)

### e891a91f — feat(store): the folder rule never replaces a title someone chose; plan the curation API in A6

- Author: alneb
- Date: 2026-12-09

 ...db6616c58d21a2e9b59d3e4c978bb9ed5a4f62a0a1860f8.json} | 16 ++++++++++++++--
 crates/chorus-store/src/library.rs                       | 14 ++++++++------
 docs/ROADMAP.md                                          |  3 ++-
 3 files changed, 24 insertions(+), 9 deletions(-)

### 23b7531e — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 32 +++++++++++++++++++++++++++++---
 1 file changed, 29 insertions(+), 3 deletions(-)

### f34effce — feat(store): one folder, one album: titles that differ by a leading [year] or 'Album Artist - ' are one release (A3)

- Author: alneb
- Date: 2026-12-09

 ...71197fe9ef8bcb35e8ce96b4072df16ad30fe8e74d.json |  12 +++
 ...958a3e4b59b5fe340d0e85245aae600de7fc3c3192.json |  12 +++
 ...4499ca7702cca0c84ec01962ac502d9c5ac1378dd6.json |  50 ++++++++++
 crates/chorus-domain/src/title.rs                  |  37 +++++++
 crates/chorus-store/src/library.rs                 | 109 ++++++++++++++++++++-
 docs/design/STORE.md                               |   2 +
 6 files changed, 219 insertions(+), 3 deletions(-)

### 3fc0effe — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 37 ++++++++++++++++++++++++++++++-------
 1 file changed, 30 insertions(+), 7 deletions(-)

### 4203f816 — feat(identity): differing ISRCs merge by name and length only with a remaster word in the song or album title (A3)

- Author: alneb
- Date: 2026-12-09

 ...0f6f04fa7de8075ad6fe7a638f8fb453053fb0ed5.json} | 11 +++-
 crates/chorus-domain/src/identity.rs               | 30 +++++++++-
 crates/chorus-domain/src/title.rs                  | 13 +++++
 crates/chorus-store/src/identify.rs                | 10 +++-
 docs/design/STORE.md                               |  9 +++
 docs/scripts/identity-goals.py                     | 64 ++++++++++++++++++++++
 6 files changed, 131 insertions(+), 6 deletions(-)

### b39f33e9 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 58 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 55 insertions(+), 3 deletions(-)

### b8773540 — feat(store): merges with journal, redirects and undo; ISRC evidence; the identify stage (A3 slice 2)

- Author: alneb
- Date: 2026-12-09

 ...c4612f61537e1bfde7aa02d7d6a3ec0f8708087866.json |  76 ++
 ...6ff10ec22b4e0435bcdda43d8d8f5d164dc2794138.json |  12 +
 ...e34764b98b02b7f0b9d5b8845698d3d1fb966e7575.json |  12 +
 ...3d9833603cca19224213555fd743501eb0985e9277.json |  12 +
 ...319655cb0d73076b305d93060fd3c012052b0cb7d9.json |  26 +
 ...981f7ed1df6a31ef6a27c03c32f6ea3799a0bb4e86.json |  26 +
 ...5de9053577632a69db767756af68f75ab486f88bd1.json |  12 +
 ...840051a8e2d045970e20b2ce220077fdeaf35806e.json} |  10 +-
 ...c1c1f78d8125b12f5b16b6d70a2a63149274aeeab5.json |  86 +++
 ...f1f6596c787b3bbfd930bb683ddc9d27795ddf1e6d.json |  21 +
 ...f733f96f3d06e9205dc684aecf7abab46e43f11292.json |  12 +
 ...8a2764b45d8263b6e2659df7a80c48f7c142507cf0.json |  12 +
 ...51a7ba74ceb1fa6e8aae9758ce028759a3e50a8c5a.json |  12 +
 ...45380b6d181ce89e6072663164031bece562cf4a43.json |  38 +
 ...0d9944844b7f749a15684b631b9526ae3a74e7135f.json |  12 +
 ...63f8a003e544e79ef485238c3beb99bfc9dec1df2f.json |  12 +
 ...a05764a21f53084862f1410c0450a280eddaa9469.json} |   6 +-
 ...7ae58e332f15da37da78e12dd46679a9b5e3b7edd9.json |  26 +
 ...c62780c645dba64db31d5cd82d88426863657ce8e4.json |  90 +++
 crates/chorus-api/tests/connect.rs                 |   2 +-
 crates/chorus-api/tests/library.rs                 |   2 +-
 crates/chorus-perf/src/main.rs                     |   2 +-
 crates/chorus-perf/src/synth.rs                    |   2 +-
 crates/chorus-services/src/scanner.rs              |  30 +-
 crates/chorus-services/src/scrobble/links_tests.rs |   2 +-
 crates/chorus-services/src/search.rs               |   2 +-
 crates/chorus-store/migrations/0001_schema.sql     |   9 +
 crates/chorus-store/src/browse.rs                  |   2 +-
 crates/chorus-store/src/identify.rs                | 439 ++++++++++++
 crates/chorus-store/src/lib.rs                     |   6 +-
 crates/chorus-store/src/library.rs                 | 109 ++-
 crates/chorus-store/src/merge.rs                   | 782 +++++++++++++++++++++
 crates/chorus-store/src/scan.rs                    |   2 +-
 crates/chorus-subsonic/tests/http.rs               |   2 +-
 34 files changed, 1859 insertions(+), 47 deletions(-)

### 610edaee — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 31 ++++++++++++++++++++++++++++---
 1 file changed, 28 insertions(+), 3 deletions(-)

### 34c8de62 — feat(domain): title decorations, merge rules, provenance from the path (A3 slice 1)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-domain/src/asset.rs    |  77 ++++++++++
 crates/chorus-domain/src/identity.rs | 250 ++++++++++++++++++++++++++++++
 crates/chorus-domain/src/lib.rs      |   4 +
 crates/chorus-domain/src/title.rs    | 285 +++++++++++++++++++++++++++++++++++
 4 files changed, 616 insertions(+)

### 4689fac7 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 26 +++++++++++++++++++++++---
 1 file changed, 23 insertions(+), 3 deletions(-)

### 8daaae38 — feat(store): the remaining base tables, no behaviour yet (A2 slice 6)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-store/migrations/0001_schema.sql | 416 +++++++++++++++++++++++++
 docs/design/STORE.md                           |   2 +
 2 files changed, 418 insertions(+)

### b7fb155c — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 77 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 72 insertions(+), 5 deletions(-)

### bb49b9b4 — feat(store): release groups, media and printed tracks (A2 slice 5)

- Author: alneb
- Date: 2026-12-09

 ...eaefd418931ce0688020d9fae4f4d9c72ea5d95a9c.json |  12 +
 ...6e57241d3721fa69269996bbf73d3d35cf615e3ea.json} |  20 +-
 ...0998b362c52d6aaebf5a7b58eeaa33e42c5d79b879.json | 122 +++++++++
 ...4dc4298b6c4cdf264ff5a6cec9acca5efc52d503e5.json |  12 -
 ...29756f3b08f7925f19bc1ade85b77f0f88e3a72ae.json} |   4 +-
 ...92b6a72234965105b5df50a869413bfca817555501.json |  50 ++++
 ...c92119e25783847b9d5c6f4f905bd05ffa4b1ab635.json |  12 +
 ...247a6becc7a3c99f739aeb98f1ea2cab79a2cf534.json} |   6 +-
 ...a2d97e6d65397cdac09cc927d5ec0bcab870a0ecab.json |  12 -
 ...fbd0a9efa3cd0f3a31c06c3d77671f111b1c4ba5c4.json |  26 ++
 ...9c3b7672d71fa7db578db40158e25b369beff3675f.json |  12 +
 ...1e45d5ebebb406a6b3ef38d0b3e176457d4030fee5.json |  26 ++
 ...356ebc06008edea248b50326a97e255ba4bb4481ee.json |  12 +
 ...be259cdf62ccea4948614f36c7158bfc0b2f9f7d4d.json |  26 ++
 ...9babb761affaee9828dd742eac4bf3aefa780630b1.json |  12 +
 ...704b0bfb7ad48773f31d288f3e6e26ba100411a1a8.json |  12 +
 ...ffbbaca4f469b048e2bb62f90c5aa03720a716204f.json |  12 +
 ...96b5a888c284d66c097aaf3752fbbd057fbafd6368.json |  12 +
 ...4d85038389e3d16bef431cc580872fff303fd47a54.json |  33 +++
 ...fcf771cbca6973feaa414778dff6a12efa93806d7.json} |  10 +-
 ...cf2577f703503112a2c1405f9b428766dfbcc90005.json |  12 +
 ...913d51bb2f29b15944dbe65c531b6384db6002e2ac.json |  12 +
 ...61f8891775af1dbf31f491427222bcfe33b7719d8a.json |  26 ++
 ...a061b113301995ca58695722e1e840bd8a188f26b.json} |   6 +-
 ...8439009620dde15d315fce0ba2ac6376741019149.json} |   4 +-
 crates/chorus-api/tests/connect.rs                 |   4 +-
 crates/chorus-api/tests/library.rs                 |   4 +-
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/release.rs                | 234 +++++++++++++++++
 crates/chorus-perf/src/main.rs                     |   4 +-
 crates/chorus-perf/src/synth.rs                    |   4 +-
 crates/chorus-services/src/scanner.rs              |  85 +++++-
 crates/chorus-services/src/search.rs               |   4 +-
 crates/chorus-store/migrations/0001_schema.sql     |  82 ++++--
 crates/chorus-store/src/browse.rs                  |  25 +-
 crates/chorus-store/src/lib.rs                     |   6 +-
 crates/chorus-store/src/library.rs                 | 292 ++++++++++++++++++++-
 crates/chorus-store/src/scan.rs                    |   4 +-
 crates/chorus-store/src/scrobble.rs                |   7 +-
 crates/chorus-subsonic/tests/http.rs               |   4 +-
 docs/REFACTOR-base-schema.md                       |   2 +
 docs/design/STORE.md                               |  10 +-
 42 files changed, 1152 insertions(+), 123 deletions(-)

### 0c1994f2 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 27 ++++++++++++++++++++++++---
 1 file changed, 24 insertions(+), 3 deletions(-)

### bf82f8e8 — fix(scanner): raw tags keep unknown keys in WavPack/APE/MPC/WAV/AIFF and iTunes © keys

- Author: alneb
- Date: 2026-12-09

 crates/chorus-services/src/rawtags.rs | 114 +++++++++++++++++++++++++++++++---
 docs/design/STORE.md                  |   8 ++-
 2 files changed, 112 insertions(+), 10 deletions(-)

### 162014ad — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 58 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 55 insertions(+), 3 deletions(-)

### 15e4798a — refactor(store): shared artist credits (A2 slice 4)

- Author: alneb
- Date: 2026-12-09

 ...ee2ecca47572519baa840bc363ec3dc88efacbcb40.json | 21 -----
 ...32c5619bec45534561967af9f0b16ad2e884217a34.json | 12 ---
 ...74ec773eda802bc571c86963b050288007e04f1e1.json} |  4 +-
 ...220f1b8256dbfc489ff7f25c9b64cd3c26cca58a93.json | 12 ---
 ...4dc4298b6c4cdf264ff5a6cec9acca5efc52d503e5.json | 12 +++
 ...598541b91f426e7278e33da0dee33e1ecd76951ed0.json | 26 ++++++
 ...c5111a2c4754319e0a77d102382940562772aba88.json} |  4 +-
 ...e34faa3fb90411d6290ca6176d2f43deb8b5d624b.json} |  6 +-
 ...ae781a1e429088a91357b5342314a65ac29380dca9.json | 21 +++++
 ...957a2738db601e88b7e8eb215698314d3ea95686bb.json | 26 ++++++
 ...ea68278a01a0a4030a50dfb4cecd1742ffd4e63b8.json} |  4 +-
 ...f3661a2474e2dfde979602d13f32959f1d48b44b96.json | 12 +++
 ...2f7ae8f7af0133eeea8ca132e2a7b418f7caf3bc8.json} |  4 +-
 ...57d93bb60859ae21b6a1e3f13aa377ca61ea70d0c.json} |  4 +-
 ...b6e32a6c65a0f4029c15ae7fa990eb3f4382cd9f25.json | 21 +++++
 ...3a64125078ab277451c702fdc48e950140ec3e4ca.json} |  4 +-
 ...1c7a58155bf3b01e539151eb10c9bf74c013dac8c.json} |  4 +-
 ...dffdb718587699abdb640ecfa6c916cbf3dc1d24c.json} | 10 +--
 ...9148ffc0334b19c9446efe6712bb33cb5804a41df.json} |  8 +-
 ...0300de0da171d5d478f4abd3ba447f10c8c5bc857.json} |  4 +-
 ...7736fc3afee1f48ffc4e92d8a81a2564821c56ab3.json} |  6 +-
 ...beb0fc57c982569456f8ec3166414ee34308e05e5.json} |  4 +-
 ...5f598b1aa0d5639fecb0d05f5cd8c1647f12530cf.json} |  4 +-
 ...dfd5b3f1c74553c58df3777466cc04cc90e9c14732.json | 26 ++++++
 ...421cc429e99d257178c9c0e541c8ebd42da427c64.json} |  4 +-
 ...14650b8cd43392340d81b257b37edf45ac5fc8b9d3.json | 26 ------
 ...1a5aab080300e9541b4aeb49f5718638522414f468.json | 21 -----
 crates/chorus-store/migrations/0001_schema.sql     | 49 ++++++-----
 crates/chorus-store/src/browse.rs                  | 24 +++---
 crates/chorus-store/src/library.rs                 | 99 ++++++++++++----------
 crates/chorus-store/src/links.rs                   |  2 +-
 crates/chorus-store/src/scrobble.rs                |  6 +-
 crates/chorus-store/src/search.rs                  | 12 +--
 docs/design/STORE.md                               |  4 +-
 34 files changed, 286 insertions(+), 220 deletions(-)

### fe8d2393 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 43 ++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 40 insertions(+), 3 deletions(-)

### 6c3d2c1f — feat(scanner): keep every version of every file's raw tags (A2 slice 3c)

- Author: alneb
- Date: 2026-12-09

 ...05111d5a91c28bb47b2acb9d17d8b8e62970a4afb6.json |  12 +
 ...80710b82966163ab55e6f63724b2f3c929269a491e.json |  26 ++
 ...87610c1341a114227f252ade3d8ef774a84fc6e713.json |  26 ++
 crates/chorus-api/tests/connect.rs                 |   1 +
 crates/chorus-api/tests/library.rs                 |   1 +
 crates/chorus-perf/src/main.rs                     |   1 +
 crates/chorus-perf/src/synth.rs                    |   1 +
 crates/chorus-services/Cargo.toml                  |   2 +-
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/rawtags.rs              | 321 +++++++++++++++++++++
 crates/chorus-services/src/scanner.rs              |   4 +
 crates/chorus-services/src/search.rs               |   1 +
 crates/chorus-store/src/browse.rs                  |   1 +
 crates/chorus-store/src/lib.rs                     |   3 +-
 crates/chorus-store/src/library.rs                 |  68 +++++
 crates/chorus-store/src/scan.rs                    |   1 +
 crates/chorus-subsonic/tests/http.rs               |   1 +
 docs/REFACTOR-base-schema.md                       |   2 +
 docs/design/STORE.md                               |   4 +-
 19 files changed, 474 insertions(+), 3 deletions(-)

### 3ee67d16 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 63 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 60 insertions(+), 3 deletions(-)

### 0759bcc1 — feat(store): missing files hide their recordings instead of deleting them (A2 slice 3b)

- Author: alneb
- Date: 2026-12-09

 ...f0535b7a511be9f7185f137406e61158736c924a7.json} |   4 +-
 ...db60636f609da8f016bc4f27b9333d563ad9ac70f.json} |   4 +-
 ...2e90a34b2eb546550c60c4ee0a5d7a9e17e9e7cce.json} |   4 +-
 ...7d1d3b713445759a960dd98886b8721a002786f69.json} |   4 +-
 ...7074ca6d872cf9c6f4c9edf3bce05405eeeaa29fe.json} |   4 +-
 ...dd53e324721f415b8e1b91c9d9625fa7fa9e6479b8.json |  26 +++
 ...ea35a56f9951fe12d4a8e494519013440ee95d1ab1.json |  12 ++
 ...fab869cdfbad9fc06f4bb1efc9e47443a455d6943.json} |   4 +-
 ...820d66aa82ebfc22f2f120c645cf93d5edbf0da93.json} |   4 +-
 ...484fd4f29aa1625c4c4203a5e628c1c4a91eb751c7.json |  26 +++
 ...306168fb90d0cf28c41ad31a52504c814de744b3e1.json |  26 +++
 ...0dadd9371d832dd77c51f594e6bb5173e9af3335dc.json |  12 ++
 ...0da7a3fbc5f346af3a75c53c4d04efdbb9a2a2bb52.json |  26 +++
 ...521694761ae6a0e6ffac9955c0c85f88a7ef3a8ac.json} |   4 +-
 ...324b4d8adbcf0bce860ff21df4368af6d34a20ae4.json} |   4 +-
 ...a3689a117b63c1897571c99bcae0712875a2e695e.json} |   4 +-
 ...e9cc97e2e7322c38785d1c214dfc18416a21b9a2a.json} |   4 +-
 ...6ee004b6350fab18bd2d58181f78bc7ff2aa78d306.json |  26 +++
 ...8c0c314307ea1e1a9a8f1ba320bfbfd859a7c8ea4.json} |   4 +-
 ...4650b8cd43392340d81b257b37edf45ac5fc8b9d3.json} |   4 +-
 ...48d2a72faf61f86c6b687d6c4396a4738e0fdb3fd.json} |   4 +-
 ...80abfe9238fbf2a045a158e1846241ba2310227326.json |  26 +++
 ...b01e59b61305ee799865ea407c222dcff492f698e.json} |   4 +-
 ...df944c12701f58f04fdf9b5c9aee1036a36d57efd.json} |   4 +-
 ...08161226b38eba4b7f4ec0500566d8b5a97137163.json} |   4 +-
 ...e63917178bbea3e196e6560fb43c06ee9df5804b1.json} |   6 +-
 ...d95a9220ca3f79943ca1996f25fb72d53c83374b1.json} |   4 +-
 ...7329c5a7e4c3f0aedab66232167a76fc499227fb02.json |  26 +++
 ...2dc48470ee23a0e1c63014a271699fdc15da3e54eb.json |  26 +++
 ...6af7965852503055eec8ab851aac51f79feca1e5e.json} |   4 +-
 ...e3333e9b6e2c89cdc6168ed67a99f3aabd654508af.json |  12 --
 crates/chorus-client-core/tests/sync.rs            |   8 +-
 crates/chorus-services/src/scanner.rs              |   8 +-
 crates/chorus-store/migrations/0001_schema.sql     |  14 +-
 crates/chorus-store/src/browse.rs                  |  44 ++---
 crates/chorus-store/src/library.rs                 | 184 +++++++++++++++++----
 crates/chorus-store/src/scan.rs                    |  30 +++-
 crates/chorus-store/src/search.rs                  |   7 +-
 docs/design/STORE.md                               |   8 +-
 39 files changed, 506 insertions(+), 123 deletions(-)

### e4384491 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 60 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 57 insertions(+), 3 deletions(-)

### 9aae1f40 — refactor(store): local_file becomes library_root + file + copy (A2 slice 3a)

- Author: alneb
- Date: 2026-12-09

 ...aa00264d22fe5ed04a554252f7da11b93054d64504.json |  26 +++
 ...c67073025dba72d4039f28b13a7536ddbd37e34c3.json} |   6 +-
 ...94adda3495015e809abd03d8d5496f6a0e9936139e.json |  12 ++
 ...985dd8b186860d4e511b8be682a701ee04e36f7574.json |  12 ++
 ...bb33cde44db7c5972001be4959bd9c9f8ff4c0536.json} |   8 +-
 ...9ca7428a6dfcf18a873057e05dd681456b5d586f54.json |  12 --
 ...cd1b50cd074ef52f9a7d75ce472a12ff1c3bee3e8b.json |  38 +++++
 ...426a6cb29198c4f52f56642fe212b0952ca2a44dd.json} |   6 +-
 ...e286eb77424da4456b0278a5998fd666c15a544599.json |  12 ++
 ...b5c2bb094a29784f620d794c61041ce3231524ddbc.json |  26 ---
 ...eec946ed3a7e1f7fd14446564565813f1463d44084.json |  38 +++++
 ...1712d81d2bea23f9bbdfa0ba31fd32f601135ad472.json |  12 ++
 ...99f58128e51c0bac6ca6ff83df8800c6b274ecaee4.json |  12 ++
 ...f26638a30abe26fd1598761f87eec5943c588df33.json} |  14 +-
 ...eb460f84b48e3517f88c9698d6ea2060174aa3f6e3.json |  12 ++
 ...437b5781dc32f10f051c02abf4d140801f1bd04f7a.json |  26 +++
 ...709d019bcce3bd7f2b9153a58fed0a22b091ebbcf7.json |  12 --
 ...400d67b6dfa7c34567d453370dd2b859c752bcc12.json} |  12 +-
 ...570cff1a890b2ae6076d01f280292e7b5e58408cc.json} |   4 +-
 ...6f1cc479b22e74fd0508d29f1f783b88830b1f94be.json |  12 ++
 ...6b5f1b07c50a3da27fa46b6434b8f99e589bf875f.json} |   6 +-
 ...2856e39af3183ec58b137a2c07bbc267a120104d9.json} |   4 +-
 ...22fe7c070e363cc6e1643a50bfaddbead4c36a9984.json |  12 ++
 ...a05ba3b4712622d05b016fcf26c46fa3a2d567ceec.json |  26 +++
 ...0219e8e9e8f0c0f8c6370e1681fc59b291787388b.json} |  10 +-
 ...e3333e9b6e2c89cdc6168ed67a99f3aabd654508af.json |  12 ++
 crates/chorus-domain/src/asset.rs                  |  64 +++++++
 crates/chorus-domain/src/path.rs                   |  14 ++
 crates/chorus-services/src/scanner.rs              |   2 +-
 crates/chorus-store/migrations/0001_schema.sql     | 111 ++++++++++--
 crates/chorus-store/src/browse.rs                  |  18 +-
 crates/chorus-store/src/lib.rs                     |  11 +-
 crates/chorus-store/src/library.rs                 | 188 +++++++++++++++++----
 crates/chorus-store/src/scan.rs                    |  11 +-
 docs/design/STORE.md                               |   9 +-
 35 files changed, 657 insertions(+), 153 deletions(-)

### 4c59d11a — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 48 +++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 45 insertions(+), 3 deletions(-)

### 395aae96 — feat(store): public uuids, name-keyed artist aliases, tag_key as evidence (A2 slice 2)

- Author: alneb
- Date: 2026-12-09

 ...bea6f133ce40151feb46de48f64ca4ed103c3fb6d0.json |  12 ++
 ...e0316e888a2d2f71fba96e1489b34dd74b7916e2aa.json |  12 --
 ...bec8cee7171f44f85f7a2a85236c67e070990dff11.json |  12 ++
 ...748d98e6a15d6eb7dbac892bdfdbf23aa9987ab3f.json} |   4 +-
 ...df1ab99f2ed137fa3455f88e0920fa93fd45a32df5.json |  26 ++++
 ...a2d97e6d65397cdac09cc927d5ec0bcab870a0ecab.json |  12 ++
 ...cc444857c22ee5dafdd6382f0dc02bb6d64a6e7a0.json} |   6 +-
 ...498c01be0de375a0c2325dbb4b8dbd94de650fad1.json} |   6 +-
 ...3f58079e9c05776ee73ed88d587a6eaf7fb8f88c9e.json |  12 --
 ...81904901d1bbb13b29241ffcf351afcd53dead2fdb.json |  21 +++
 ...a4467a2f1cd16f4adb20509684d4c34d2932367692.json |  12 --
 ...5d24ae3a5829066a6bc1450bfbc427f080fd9e53b.json} |   6 +-
 ...3a2d463b2bb785223e6202204263df8f44d900b8a0.json |  12 --
 ...2e67ddc1d435688a56a79bf2242cdac0f2663eabcc.json |  12 ++
 ...376c85a058c0bdf2429a627f05bba333804bf279c.json} |   4 +-
 Cargo.lock                                         |   1 +
 Cargo.toml                                         |   2 +-
 crates/chorus-domain/src/credit.rs                 |  16 ++
 crates/chorus-store/Cargo.toml                     |   1 +
 crates/chorus-store/migrations/0001_schema.sql     |  28 +++-
 crates/chorus-store/src/browse.rs                  |   5 +-
 crates/chorus-store/src/library.rs                 | 168 ++++++++++++++++++---
 docs/CREDITS.md                                    |   2 +-
 docs/design/STORE.md                               |   6 +
 24 files changed, 302 insertions(+), 96 deletions(-)

### 843e283c — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 50 +++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 47 insertions(+), 3 deletions(-)

### 21e1be92 — refactor(store): fold migrations 0002–0006 into 0001 (A2 slice 1)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-store/migrations/0001_schema.sql     | 330 ++++++++++++++++++++-
 crates/chorus-store/migrations/0002_scrobbles.sql  | 147 ---------
 .../chorus-store/migrations/0003_sink_accounts.sql |  37 ---
 crates/chorus-store/migrations/0004_likes.sql      |  84 ------
 .../migrations/0005_link_management.sql            |  59 ----
 .../migrations/0006_listen_key_time.sql            |   8 -
 docs/design/STORE.md                               |   3 +
 7 files changed, 329 insertions(+), 339 deletions(-)

### f471eff0 — docs(refactor): A2 slice plan

- Author: alneb
- Date: 2026-12-09

 docs/REFACTOR-base-schema.md | 24 ++++++++++++++++++++++++
 1 file changed, 24 insertions(+)

### 3e6e3fe4 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 50 +++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 47 insertions(+), 3 deletions(-)

### 0f80ca0c — feat(domain): name keys and artist-credit splitter; scanner reads every tag value (A1)

- Author: alneb
- Date: 2026-12-09

 Cargo.lock                                   |  10 +
 Cargo.toml                                   |   9 +
 crates/chorus-domain/Cargo.toml              |   1 +
 crates/chorus-domain/src/key.rs              | 236 +++++++++++++++++
 crates/chorus-domain/src/lib.rs              |   2 +
 crates/chorus-domain/src/listen.rs           |  10 +-
 crates/chorus-domain/src/split.rs            | 362 +++++++++++++++++++++++++++
 crates/chorus-services/src/scanner.rs        | 132 +++++-----
 crates/chorus-services/src/scrobble/tests.rs |   4 +-
 docs/CREDITS.md                              |   2 +
 10 files changed, 703 insertions(+), 65 deletions(-)

### ec6e3cfb — docs: Kaggle Spotify metadata layout, on-the-fly use, non-commercial licences

- Author: alneb
- Date: 2026-12-09

 docs/ROADMAP.md | 14 ++++++++++++++
 1 file changed, 14 insertions(+)

### 46515269 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 29 ++++++++++++++++++++++++++---
 1 file changed, 26 insertions(+), 3 deletions(-)

### c3c18061 — docs(research/10): local models for the organiser on the N100

- Author: alneb
- Date: 2026-12-09

 docs/INDEX.md                        |   1 +
 docs/ROADMAP.md                      |   6 +-
 docs/research/10-organiser-models.md | 139 +++++++++++++++++++++++++++++++++++
 3 files changed, 143 insertions(+), 3 deletions(-)

### a3971e3a — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 60d68de1 — docs(roadmap): what others already did with the Spotify scrape

- Author: alneb
- Date: 2026-12-09

 docs/ROADMAP.md | 5 +++++
 1 file changed, 5 insertions(+)

### 8d1145f7 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 27 ++++++++++++++++++++++++---
 1 file changed, 24 insertions(+), 3 deletions(-)

### 1265c08e — docs(roadmap): Spotify scrape, training (grey area) vs runtime lookup

- Author: alneb
- Date: 2026-12-09

 docs/ROADMAP.md | 22 +++++++++++-----------
 1 file changed, 11 insertions(+), 11 deletions(-)

### e5c1714c — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 33 +++++++++++++++++++++++++--------
 1 file changed, 25 insertions(+), 8 deletions(-)

### 03f8aa97 — docs(roadmap): owner's answers (deploy after TUI, PWA phone client), Spotify scrape note

- Author: alneb
- Date: 2026-12-09

 docs/ROADMAP.md | 41 +++++++++++++++++++++++++++++++----------
 1 file changed, 31 insertions(+), 10 deletions(-)

### 3b9093d8 — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 59 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 56 insertions(+), 3 deletions(-)

### 998f3b27 — docs: ROADMAP.md, the working order after session 005's decisions

- Author: alneb
- Date: 2026-12-09

 docs/INDEX.md   |   1 +
 docs/PLAN.md    |   2 +
 docs/ROADMAP.md | 112 ++++++++++++++++++++++++++++++++++++++++++++++++++++++++
 3 files changed, 115 insertions(+)

### 05d8e381 — docs(refactor): scorer hooks (features, scorer version, match_label)

- Author: alneb
- Date: 2026-12-09

 docs/REFACTOR-base-schema.md | 4 ++++
 1 file changed, 4 insertions(+)

### 99a51624 — docs: owner's answers to the base schema's open questions

- Author: alneb
- Date: 2026-12-09

 docs/REFACTOR-base-schema.md | 15 +++++++++------
 1 file changed, 9 insertions(+), 6 deletions(-)

### f4a1de8b — docs: history

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 113 ++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 110 insertions(+), 3 deletions(-)

### 0c3b2b08 — docs: base schema refactor design for review; INDEX; session log

- Author: alneb
- Date: 2026-12-09

 docs/INDEX.md                |   2 +
 docs/REFACTOR-base-schema.md | 264 +++++++++++++++++++++++++++++++++++++++++++
 2 files changed, 266 insertions(+)

### 3102354b — docs(research/09): part A (MusicBrainz, Discogs, AcoustID, ISRC; measured on real data)

- Author: alneb
- Date: 2026-12-09

 docs/research/09-identity-prior-art.md | 103 ++++++++++++++++++++++++++++++++-
 1 file changed, 101 insertions(+), 2 deletions(-)

### 4797cbf5 — docs(research/09): part B (beets, Picard, Lidarr, Navidrome, Roon, playlist formats)

- Author: alneb
- Date: 2026-12-09

 docs/research/09-identity-prior-art.md | 125 ++++++++++++++++++++++++++++++++-
 1 file changed, 123 insertions(+), 2 deletions(-)

### 56aa22a2 — docs(research/09): identity prior art, part C (owner code, chorus today, crates)

- Author: alneb
- Date: 2026-12-09

 docs/research/09-identity-prior-art.md | 113 +++++++++++++++++++++++++++++++++
 1 file changed, 113 insertions(+)

### a4c29aa7 — docs: session-005 crash recovery, build memory note

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 48 ++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 44 insertions(+), 4 deletions(-)

### d3146345 — fix(audio): clamp decoder output to full scale and survive a decoder panic

- Author: alneb
- Date: 2026-12-09

 crates/chorus-client-core/src/audio/decode.rs | 72 ++++++++++++++++++++++++---
 docs/research/07-m3-clients.md                | 43 ++++++++++++++++
 2 files changed, 107 insertions(+), 8 deletions(-)

### 6923d821 — docs(research): real-library identity measurements (read-only scan of homeserver)

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md                 | 30 +++++++++++++--
 docs/INDEX.md                   |  1 +
 docs/scripts/identity-report.py | 83 +++++++++++++++++++++++++++++++++++++++++
 3 files changed, 111 insertions(+), 3 deletions(-)

### d0d98caf — docs(plan): owner reorders: base schema, server discovery, TUI, then the rest

- Author: alneb
- Date: 2026-12-09

 docs/PLAN.md | 12 +++++++++++-
 1 file changed, 11 insertions(+), 1 deletion(-)

### 069dc95b — docs(identity): versions grouped in the UI, counted separately

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md         | 32 ++++++++++++++++++++++++++------
 docs/design/IDENTITY.md |  2 +-
 2 files changed, 27 insertions(+), 7 deletions(-)

### 61853476 — docs: identity proposal (formats, editions, artist graph), M5 tagger requirements

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md         |  75 +++++++++++++++++++++++++++++--
 docs/INDEX.md           |   1 +
 docs/design/IDENTITY.md | 114 ++++++++++++++++++++++++++++++++++++++++++++++++
 3 files changed, 187 insertions(+), 3 deletions(-)

### f64c4565 — fix(client-core): read only device_login from /api/auth/methods

- Author: alneb
- Date: 2026-12-09

 crates/chorus-client-core/src/login.rs | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 254b6197 — refactor: chorus-wire crate shares the API's DTOs between server and client-core

- Author: alneb
- Date: 2026-12-09

 Cargo.lock                                   |  14 +-
 Cargo.toml                                   |   1 +
 crates/chorus-api/Cargo.toml                 |   4 +-
 crates/chorus-api/src/lib.rs                 |  32 +---
 crates/chorus-api/src/library.rs             |  82 +-------
 crates/chorus-api/src/likes.rs               |  47 +----
 crates/chorus-api/src/links.rs               |  97 +---------
 crates/chorus-api/src/login.rs               |  78 ++------
 crates/chorus-api/src/openapi.rs             |   8 +-
 crates/chorus-api/src/pairing.rs             | 105 +----------
 crates/chorus-api/src/plays.rs               |  63 +------
 crates/chorus-api/src/queue.rs               |  70 ++-----
 crates/chorus-api/src/sync.rs                |  57 +-----
 crates/chorus-client-core/Cargo.toml         |   2 +
 crates/chorus-client-core/src/api.rs         | 270 +++------------------------
 crates/chorus-client-core/src/connect.rs     |  43 ++---
 crates/chorus-client-core/src/credentials.rs |   7 +-
 crates/chorus-client-core/src/login.rs       |  54 ++----
 crates/chorus-client-core/src/mirror.rs      |  23 ++-
 crates/chorus-client-core/src/outbox.rs      |  10 +-
 crates/chorus-client-core/src/player.rs      |   2 +-
 crates/chorus-client-core/src/queue_sync.rs  |   3 +-
 crates/chorus-client-core/src/sync.rs        |  13 +-
 crates/chorus-client-core/tests/connect.rs   |   5 +-
 crates/chorus-services/Cargo.toml            |   5 +-
 crates/chorus-services/src/connect.rs        | 115 +-----------
 crates/chorus-tui/src/main.rs                |   4 +-
 crates/chorus-wire/Cargo.toml                |  24 +++
 crates/chorus-wire/src/connect.rs            | 116 ++++++++++++
 crates/chorus-wire/src/error.rs              |  10 +
 crates/chorus-wire/src/lib.rs                |  62 ++++++
 crates/chorus-wire/src/library.rs            |  87 +++++++++
 crates/chorus-wire/src/likes.rs              |  51 +++++
 crates/chorus-wire/src/links.rs              | 104 +++++++++++
 crates/chorus-wire/src/login.rs              |  76 ++++++++
 crates/chorus-wire/src/pairing.rs            | 109 +++++++++++
 crates/chorus-wire/src/plays.rs              |  65 +++++++
 crates/chorus-wire/src/queue.rs              |  42 +++++
 crates/chorus-wire/src/sync.rs               |  56 ++++++
 docs/ARCHITECTURE.md                         |   6 +
 docs/INDEX.md                                |   3 +-
 docs/design/CLIENT-CORE.md                   |  19 +-
 docs/design/OPENAPI.md                       |  15 +-
 43 files changed, 1025 insertions(+), 1034 deletions(-)

### 8ef5238c — docs: session 005 answers (opus, terminal, lyrics, order)

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 21 ++++++++++++++++++---
 1 file changed, 18 insertions(+), 3 deletions(-)

### b276af2f — docs: owner answers every M2 open question (session 005)

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md              | 36 +++++++++++++++++++++++++++---------
 docs/design/SCROBBLES.md     | 27 +++++++++++++++------------
 docs/design/SINKS-IMPORTS.md |  8 +++++---
 3 files changed, 47 insertions(+), 24 deletions(-)

### de00b81c — docs: owner answers M3 and M2 open questions (session 005)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-client-core/src/player.rs     |  2 +-
 crates/chorus-client-core/src/queue_sync.rs |  2 +-
 docs/HISTORY.md                             | 37 ++++++++++++++++++++++++++---
 docs/design/CLIENT-CORE.md                  | 13 +++++-----
 docs/design/SCROBBLES.md                    | 17 ++++++-------
 docs/design/SINKS-IMPORTS.md                |  3 ++-
 docs/design/TUI.md                          | 13 +++++-----
 7 files changed, 61 insertions(+), 26 deletions(-)

### 26fc263b — feat(client-core): symphonia + libopus + cpal audio engine

- Author: alneb
- Date: 2026-12-09

 Cargo.lock                                        | 814 ++++++++++++++++++
 crates/chorus-client-core/Cargo.toml              |  24 +-
 crates/chorus-client-core/src/audio/convert.rs    | 224 +++++
 crates/chorus-client-core/src/audio/decode.rs     | 294 +++++++
 crates/chorus-client-core/src/audio/engine.rs     | 978 ++++++++++++++++++++++
 crates/chorus-client-core/src/audio/mod.rs        |  15 +-
 crates/chorus-client-core/src/audio/output.rs     | 325 +++++++
 crates/chorus-client-core/src/audio/source.rs     | 138 +++
 crates/chorus-client-core/src/audio/test_audio.rs |  56 ++
 crates/chorus-client-core/tests/audio.rs          | 105 +++
 docs/CREDITS.md                                   |   3 +-
 docs/design/CLIENT-CORE.md                        |  66 +-
 12 files changed, 3023 insertions(+), 19 deletions(-)

### 0bb27cd7 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 8b9b24d9 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### e7ea81d7 — docs(plan): M3 progress

- Author: alneb
- Date: 2026-12-09

 docs/PLAN.md | 3 ++-
 1 file changed, 2 insertions(+), 1 deletion(-)

### 6e0d3c2d — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 27 ++++++++++++++++++++++++---
 1 file changed, 24 insertions(+), 3 deletions(-)

### bd7f3015 — docs(m3): Opus decision (bundled libopus behind the decoder seam), pure-Rust candidates; audio backend status

- Author: alneb
- Date: 2026-12-09

 docs/design/CLIENT-CORE.md     | 13 ++++++++++---
 docs/research/07-m3-clients.md | 20 ++++++++++++++++++++
 2 files changed, 30 insertions(+), 3 deletions(-)

### 190a8f61 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 39 ++++++++++++++++++++++++++++++++++++---
 1 file changed, 36 insertions(+), 3 deletions(-)

### 1de9199a — feat(client-core): queue sync with intent replay (provisional) and the Chorus Connect client

- Author: alneb
- Date: 2026-12-09

 Cargo.lock                                     |  20 +-
 crates/chorus-client-core/Cargo.toml           |   4 +-
 crates/chorus-client-core/src/api.rs           | 143 +++++++++-
 crates/chorus-client-core/src/connect.rs       | 361 +++++++++++++++++++++++++
 crates/chorus-client-core/src/lib.rs           |   2 +
 crates/chorus-client-core/src/outbox.rs        |   5 +
 crates/chorus-client-core/src/player.rs        | 259 +++++++++++++++++-
 crates/chorus-client-core/src/player/tests.rs  |   1 +
 crates/chorus-client-core/src/queue_sync.rs    | 314 +++++++++++++++++++++
 crates/chorus-client-core/src/sync.rs          |  22 +-
 crates/chorus-client-core/tests/connect.rs     | 168 ++++++++++++
 crates/chorus-client-core/tests/plays.rs       |   1 +
 crates/chorus-client-core/tests/support/mod.rs |   6 +
 docs/CREDITS.md                                |   3 +-
 docs/design/CLIENT-CORE.md                     |  37 ++-
 15 files changed, 1311 insertions(+), 35 deletions(-)

### f03606bf — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 25 ++++++++++++++++++++++---
 1 file changed, 22 insertions(+), 3 deletions(-)

### b8a95d87 — test(api): keyset assertions in their own helper (clippy too_many_lines)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/tests/library.rs | 42 +++++++++++++++++++++-----------------
 1 file changed, 23 insertions(+), 19 deletions(-)

### 838549a4 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 42 +++++++++++++++++++++++++++++++++++++++---
 1 file changed, 39 insertions(+), 3 deletions(-)

### b4ab3ac4 — feat(api,client-core): keyset paging for full copies (after/next on artists, albums, tracks)

- Author: alneb
- Date: 2026-12-09

 ...5b0dff82e4a04711b67b1952ce14fb0be393d5654b.json |  26 +++
 ...506c852d2afd4883693e1e383aa18e2836b08fb247.json |  26 +++
 ...7bf15ac8200fc95810cb8b9ff9a2bff0457c5c84bc.json |  26 +++
 crates/chorus-api/src/lib.rs                       |   1 +
 crates/chorus-api/src/library.rs                   |  75 ++++++-
 crates/chorus-api/tests/library.rs                 |  21 ++
 .../chorus-client-core/migrations/0001_mirror.sql  |   7 +-
 crates/chorus-client-core/src/api.rs               |  17 +-
 crates/chorus-client-core/src/mirror.rs            | 106 +++++----
 crates/chorus-client-core/src/sync.rs              |  75 ++++---
 crates/chorus-client-core/tests/support/mod.rs     |  22 +-
 crates/chorus-client-core/tests/sync.rs            |  54 +++++
 crates/chorus-store/src/browse.rs                  | 112 +++++++++
 crates/chorus-store/src/lib.rs                     |   2 +-
 docs/api/openapi.json                              | 250 ++++++++++++++++++++-
 docs/design/API.md                                 |   6 +-
 docs/design/CLIENT-CORE.md                         |  12 +-
 web/src/lib/api/schema.ts                          | 119 +++++++++-
 18 files changed, 843 insertions(+), 114 deletions(-)

### 157062ef — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### ffaf2909 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 5730fe0a — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 3b456e9d — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 61 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 58 insertions(+), 3 deletions(-)

### 6abd3211 — feat(client-core): API client, SQLite mirror + sync engine, player actor with fake backend, play-event outbox

- Author: alneb
- Date: 2026-12-09

 Cargo.lock                                         |  10 +
 crates/chorus-client-core/Cargo.toml               |  18 +-
 .../chorus-client-core/migrations/0001_mirror.sql  |  90 +++
 crates/chorus-client-core/src/api.rs               | 372 ++++++++++++
 crates/chorus-client-core/src/audio/fake.rs        | 215 +++++++
 crates/chorus-client-core/src/audio/mod.rs         |  85 +++
 crates/chorus-client-core/src/clock.rs             |  72 +++
 crates/chorus-client-core/src/lib.rs               |  27 +-
 crates/chorus-client-core/src/mirror.rs            | 527 ++++++++++++++++
 crates/chorus-client-core/src/outbox.rs            | 244 ++++++++
 crates/chorus-client-core/src/player.rs            | 668 +++++++++++++++++++++
 crates/chorus-client-core/src/player/tests.rs      | 288 +++++++++
 crates/chorus-client-core/src/sync.rs              | 393 ++++++++++++
 crates/chorus-client-core/tests/plays.rs           | 157 +++++
 crates/chorus-client-core/tests/support/mod.rs     |  91 +++
 crates/chorus-client-core/tests/sync.rs            | 132 ++++
 docs/CREDITS.md                                    |   5 +
 docs/PLAN.md                                       |   3 +-
 18 files changed, 3386 insertions(+), 11 deletions(-)

### 8ed56c08 — fix(store,api): log Release changes when a surviving release's track list changes; TrackDto.recording

- Author: alneb
- Date: 2026-12-09

 ...9919d77c8db39e1ff52d99a8237905474923979e8d.json | 12 ---
 ...99a6db2b9a1fd6c554cdcc808dccb589f46e93bc5a.json | 26 +++++++
 ...31145795df150afda41ab02cdefed9c8069ea79c1.json} | 42 ++++++----
 crates/chorus-api/src/library.rs                   |  6 +-
 crates/chorus-store/src/browse.rs                  |  7 +-
 crates/chorus-store/src/library.rs                 | 91 +++++++++++++++++++---
 docs/api/openapi.json                              |  5 ++
 docs/design/API.md                                 |  3 +-
 docs/design/SYNC.md                                |  7 ++
 web/src/lib/api/schema.ts                          |  5 ++
 10 files changed, 163 insertions(+), 41 deletions(-)

### c3463755 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 27 ++++++++++++++++++++++++---
 1 file changed, 24 insertions(+), 3 deletions(-)

### f8b11b60 — docs(m3): prior art (research/07), CLIENT-CORE.md and TUI.md designs with open questions

- Author: alneb
- Date: 2026-12-09

 docs/INDEX.md                  |   4 +
 docs/design/CLIENT-CORE.md     | 192 +++++++++++++++++++++++++++++++++++++++++
 docs/design/TUI.md             |  76 ++++++++++++++++
 docs/research/07-m3-clients.md | 114 ++++++++++++++++++++++++
 4 files changed, 386 insertions(+)

### 11c42b3b — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### a9700c99 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 26 +++++++++++++++++++++++---
 1 file changed, 23 insertions(+), 3 deletions(-)

### b3df283b — docs: M2 night hardening (commit table, FindCache in Linking, status, session log)

- Author: alneb
- Date: 2026-12-09

 docs/design/SCROBBLES.md | 6 +++---
 1 file changed, 3 insertions(+), 3 deletions(-)

### 46698f49 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 55 +++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 51 insertions(+), 4 deletions(-)

### f918678e — perf(harness): chorus-perf --mode scrobbles; M2 measured at 100k

- Author: alneb
- Date: 2026-12-09

 Cargo.lock                          |   1 +
 crates/chorus-perf/Cargo.toml       |   1 +
 crates/chorus-perf/src/main.rs      |  64 ++++-
 crates/chorus-perf/src/scrobbles.rs | 549 ++++++++++++++++++++++++++++++++++++
 docs/design/PERF.md                 |  69 +++++
 docs/design/SCROBBLES.md            |  28 +-
 6 files changed, 693 insertions(+), 19 deletions(-)

### 40917248 — perf(store): migration 0006 and a cheaper unlinked report

- Author: alneb
- Date: 2026-12-09

 ...f479435c86cbaecfeda2a9ffea9ed6a09cedbf3b9ac.json | 21 ---------------------
 ...cf5ad347c726696a55e1ad778aeda1b1b67e69123a.json} |  4 ++--
 ...5de62d27f5c3f57a4917a18f63c7f858c2a69dd03bf.json | 21 +++++++++++++++++++++
 .../migrations/0006_listen_key_time.sql             |  8 ++++++++
 crates/chorus-store/src/links.rs                    | 17 ++++++++++-------
 docs/design/STORE.md                                |  4 ++++
 6 files changed, 45 insertions(+), 30 deletions(-)

### 0ff2066f — fix(outbox): pass again at once while a pass is full

- Author: alneb
- Date: 2026-12-09

 crates/chorus-server/src/sinks.rs             | 11 +++++++++--
 crates/chorus-services/src/scrobble/outbox.rs |  7 ++++++-
 crates/chorus-services/src/scrobble/tests.rs  | 24 ++++++++++++++++++++++++
 3 files changed, 39 insertions(+), 3 deletions(-)

### e73bbbfa — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 40 +++++++++++++++++++++++++++++++++++++---
 1 file changed, 37 insertions(+), 3 deletions(-)

### 9f42b62d — perf(import): resolve each distinct text once per import (FindCache)

- Author: alneb
- Date: 2026-12-09

 crates/chorus-server/src/import.rs             | 24 +++++++----
 crates/chorus-services/src/scrobble/mod.rs     | 12 +++++-
 crates/chorus-services/src/scrobble/resolve.rs | 44 ++++++++++++++++++-
 crates/chorus-services/src/scrobble/tests.rs   | 58 ++++++++++++++++++++++++++
 4 files changed, 128 insertions(+), 10 deletions(-)

### 37fa4e29 — fix(plays): a play holds at most 1000 events across requests

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/tests/plays.rs           | 43 ++++++++++++++++++++++++++++++
 crates/chorus-domain/src/listen.rs         |  5 ++++
 crates/chorus-services/src/scrobble/mod.rs |  3 +++
 crates/chorus-store/src/scrobble.rs        | 10 +++++--
 4 files changed, 59 insertions(+), 2 deletions(-)

### 0a0f9aa0 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 26 +++++++++++++++++++++++---
 1 file changed, 23 insertions(+), 3 deletions(-)

### 6c3b672f — fix(musicbrainz): a long Retry-After pauses lookups (clamped to 1 h) instead of holding the gate

- Author: alneb
- Date: 2026-12-09

 crates/chorus-providers/src/musicbrainz.rs         | 62 +++++++++++++++++++---
 .../chorus-providers/tests/musicbrainz_client.rs   | 31 ++++++++++-
 docs/design/SCROBBLES.md                           |  3 +-
 3 files changed, 87 insertions(+), 9 deletions(-)

### b040cf67 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 35 ++++++++++++++++++++++++++++++++---
 1 file changed, 32 insertions(+), 3 deletions(-)

### cd3d739a — fix(providers): bounded answers and capped import items

- Author: alneb
- Date: 2026-12-09

 crates/chorus-providers/src/http.rs                |  77 +++++
 crates/chorus-providers/src/import/json_stream.rs  | 369 +++++++++++++++++----
 crates/chorus-providers/src/import/lastfm.rs       |  45 ++-
 crates/chorus-providers/src/import/listenbrainz.rs |   2 +-
 crates/chorus-providers/src/import/maloja.rs       |   2 +-
 crates/chorus-providers/src/import/mod.rs          |  12 +
 crates/chorus-providers/src/import/spotify.rs      |   2 +-
 crates/chorus-providers/src/lastfm.rs              |   9 +-
 crates/chorus-providers/src/listenbrainz.rs        |  16 +-
 crates/chorus-providers/src/musicbrainz.rs         |   4 +-
 crates/chorus-providers/tests/bounded_answers.rs   | 125 +++++++
 docs/design/SINKS-IMPORTS.md                       |  21 +-
 12 files changed, 601 insertions(+), 83 deletions(-)

### 2e94e367 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 5b6dd5c1 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 25 ++++++++++++++++++++++---
 1 file changed, 22 insertions(+), 3 deletions(-)

### ef4e9eeb — docs: M2 night review — findings table, ingress time rule, open questions 21–26

- Author: alneb
- Date: 2026-12-09

 docs/design/SCROBBLES.md | 54 +++++++++++++++++++++++++++++++++++++++++-------
 1 file changed, 47 insertions(+), 7 deletions(-)

### 5557703a — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### fcb11d07 — fix(listenbrainz): a huge X-RateLimit-Reset-In saturates instead of overflowing

- Author: alneb
- Date: 2026-12-09

 crates/chorus-providers/src/listenbrainz.rs | 5 ++++-
 1 file changed, 4 insertions(+), 1 deletion(-)

### e94b7899 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 25 ++++++++++++++++++++++---
 1 file changed, 22 insertions(+), 3 deletions(-)

### ed72cbbb — fix(outbox): one failed request settles the user's other batches without sending them

- Author: alneb
- Date: 2026-12-09

 crates/chorus-services/src/scrobble/outbox.rs | 24 ++++++++++++++++++++++--
 crates/chorus-services/src/scrobble/tests.rs  |  6 +++++-
 2 files changed, 27 insertions(+), 3 deletions(-)

### 3b260eb4 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 31 ++++++++++++++++++++++++++++---
 1 file changed, 28 insertions(+), 3 deletions(-)

### 2af525c8 — fix(scrobbles): refuse listen times a clock can't have at every ingress; no overflow on huge heard or duration

- Author: alneb
- Date: 2026-12-09

 crates/chorus-api/src/plays.rs         |  6 ++++-
 crates/chorus-api/tests/plays.rs       |  8 ++++++
 crates/chorus-domain/src/listen.rs     | 46 +++++++++++++++++++++++++++++++++-
 crates/chorus-lb/src/audioscrobbler.rs | 22 +++++++++-------
 crates/chorus-lb/src/lib.rs            |  2 +-
 crates/chorus-lb/tests/http.rs         | 13 ++++++++++
 crates/chorus-subsonic/src/lib.rs      |  7 ++++++
 crates/chorus-subsonic/tests/http.rs   |  7 ++++++
 8 files changed, 99 insertions(+), 12 deletions(-)

### a828172d — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 36 +++++++++++++++++++++++++++++++++---
 1 file changed, 33 insertions(+), 3 deletions(-)

### 72da0282 — fix(likes): the relink sweep respects a person's "keep unlinked"

- Author: alneb
- Date: 2026-12-09

 ...12b8688ff5f5559b9619d5c053f65a2c475431d0d7.json | 26 +++++++++++++++++++
 crates/chorus-services/src/scrobble/likes.rs       |  6 +++--
 crates/chorus-services/src/scrobble/links_tests.rs | 29 ++++++++++++++++++++++
 crates/chorus-store/src/like.rs                    | 18 ++++++++++++++
 4 files changed, 77 insertions(+), 2 deletions(-)

### 07dea608 — fix(musicbrainz): space requests from the previous answer, not the previous send

- Author: alneb
- Date: 2026-12-09

 crates/chorus-providers/src/musicbrainz.rs | 7 +++++--
 1 file changed, 5 insertions(+), 2 deletions(-)

### a5f1f1f3 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 23f5c7f9 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 6e2469c7 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 96 +++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 93 insertions(+), 3 deletions(-)

### 7a807697 — docs: MusicBrainz matching and link management (SCROBBLES prior art, scoring, cache, link tools, failure modes, open questions 17-20; API, STORE, SINKS-IMPORTS, PLAN, CREDITS, INDEX, memory)

- Author: alneb
- Date: 2026-12-09

 docs/CREDITS.md              |  3 ++
 docs/INDEX.md                |  3 +-
 docs/PLAN.md                 |  3 +-
 docs/design/API.md           |  6 +++
 docs/design/SCROBBLES.md     | 95 +++++++++++++++++++++++++++++++++++++++++---
 docs/design/SINKS-IMPORTS.md |  3 +-
 docs/design/STORE.md         |  3 ++
 7 files changed, 108 insertions(+), 8 deletions(-)

### aa2cf75d — feat(scrobbles): MusicBrainz resolver step (off by default) and link management

- Author: alneb
- Date: 2026-12-09

 ...b7b1e961a1355ccb0ea725791251a36ae5f55a711e.json |  21 +
 ...479435c86cbaecfeda2a9ffea9ed6a09cedbf3b9ac.json |  21 +
 ...d75f1a325b7cb97ef413fe52cfaf69e9b16ef28459.json |  12 +
 ...5b098576e3e36edf0740b2201b28fe768a96ecf6f5.json |  12 +
 ...6169bf9d5dd5bbd19fe41ae0dac7a3d6a6e0402326.json |  12 +
 ...a517fe1f85385fffcc48a7e0787344d463f6ee4659.json | 158 +++++
 ...2f6e2463754c09e7000ae42f703c228039b21bbac5.json |  86 +++
 ...7120adaae0c72a54a353073b9bc7f20cbbe7d51224.json |  71 +++
 ...8aff387ad00209e45f2513c6480704a939c166a349.json |  26 +
 ...76ef874f6b7df6102485f78f5196459b675d275586.json |  12 +
 ...ba77202e9348bda70d041a2347d618d36c5a02d35d.json |  62 ++
 ...e7fc90a5be8d8577b1cd4200d1bb9ea1f9881cddac.json |  21 +
 ...92e92d3783752007d6d95f1caa8f869ce3d43daa10.json |  21 +
 ...821976bd350deb3a7d5d313ae8844c8c7c5a64b136.json |  21 +
 ...945bf88681e8babe9d18b00fd30ff158635752d144.json |  12 +
 ...6a6cd66f43ef1036fb56845a8349aff063ee89a2a.json} |   4 +-
 ...7153c5b8541cb3e0d1dee561c9300bb287905495ee.json | 213 +++++++
 ...5580aa8fb7497ccb53cdb00fbdf7ecd2d2d5c4210c.json |  74 +++
 ...bd015e693f95c741b370fc6a5a2eb08269f8f20e02.json |  12 +
 ...c955d5ba848084f4efd08c4044c95af9f2cf9b25cb.json | 258 ++++++++
 Cargo.lock                                         |   2 +
 Cargo.toml                                         |   2 +
 crates/chorus-api/src/lib.rs                       |   5 +
 crates/chorus-api/src/links.rs                     | 291 +++++++++
 crates/chorus-api/src/openapi.rs                   |   2 +-
 crates/chorus-api/src/plays.rs                     |   3 +
 crates/chorus-api/tests/links.rs                   | 112 ++++
 crates/chorus-domain/Cargo.toml                    |   1 +
 crates/chorus-domain/src/lib.rs                    |   2 +
 crates/chorus-domain/src/link.rs                   |  55 +-
 crates/chorus-domain/src/matching.rs               | 420 +++++++++++++
 crates/chorus-domain/src/openapi.rs                |   1 +
 crates/chorus-providers/Cargo.toml                 |   4 +-
 crates/chorus-providers/src/http.rs                |   7 +-
 crates/chorus-providers/src/lib.rs                 |   4 +-
 crates/chorus-providers/src/musicbrainz.rs         | 287 +++++++++
 .../chorus-providers/tests/musicbrainz_client.rs   | 119 ++++
 crates/chorus-server/Cargo.toml                    |   2 +
 crates/chorus-server/src/lib.rs                    |   7 +-
 crates/chorus-server/src/listens_cmd.rs            | 200 ++++++
 crates/chorus-server/src/main.rs                   |  25 +-
 crates/chorus-server/src/musicbrainz.rs            | 134 ++++
 crates/chorus-server/tests/e2e.rs                  |  98 +++
 crates/chorus-services/src/scrobble/links.rs       | 166 +++++
 crates/chorus-services/src/scrobble/links_tests.rs | 308 ++++++++++
 crates/chorus-services/src/scrobble/mod.rs         |  35 +-
 crates/chorus-services/src/scrobble/musicbrainz.rs | 256 ++++++++
 crates/chorus-services/src/scrobble/resolve.rs     |   5 +-
 .../migrations/0005_link_management.sql            |  59 ++
 crates/chorus-store/src/jobs.rs                    |  22 +
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/like.rs                    |  72 ++-
 crates/chorus-store/src/links.rs                   | 494 +++++++++++++++
 crates/chorus-store/src/scrobble.rs                |  49 +-
 docs/api/openapi.json                              | 676 ++++++++++++++++++++-
 web/src/lib/api/schema.ts                          | 383 ++++++++++++
 56 files changed, 5401 insertions(+), 38 deletions(-)

### eaf8960e — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 46f76175 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-09

 docs/HISTORY.md | 35 +++++++++++++++++++++++++++++++----
 1 file changed, 31 insertions(+), 4 deletions(-)

### 95b7223d — docs: likes and deletes (SCROBBLES.md prior art, model, typed outbox jobs, ingress, failure modes, open questions 12-16; SUBSONIC, SINKS-IMPORTS, API, PLAN, ARCHITECTURE, CREDITS, INDEX, project memory)

- Author: alneb
- Date: 2026-12-09

 docs/ARCHITECTURE.md         |  4 ++-
 docs/CREDITS.md              |  2 ++
 docs/INDEX.md                |  3 +-
 docs/PLAN.md                 |  3 +-
 docs/design/API.md           |  4 +++
 docs/design/SCROBBLES.md     | 76 +++++++++++++++++++++++++++++++++++++++++++-
 docs/design/SINKS-IMPORTS.md |  7 ++--
 docs/design/SUBSONIC.md      |  6 +++-
 8 files changed, 97 insertions(+), 8 deletions(-)

### d81c7463 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 28 +++++++++++++++++++++++++---
 1 file changed, 25 insertions(+), 3 deletions(-)

### f114749e — test: likes and deletes end to end: native API test; e2e with the real chorusd (star → one LB feedback + one Last.fm love, unstar → removed, deleted listen → one LB delete-listen, Last.fm untouched)

- Author: alneb
- Date: 2026-12-08

 Cargo.lock                        |   1 +
 crates/chorus-api/tests/likes.rs  |  94 ++++++++++++++++++++++++
 crates/chorus-server/Cargo.toml   |   2 +
 crates/chorus-server/tests/e2e.rs | 146 +++++++++++++++++++++++++++++++++++++-
 4 files changed, 242 insertions(+), 1 deletion(-)

### d0d4e599 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 38 +++++++++++++++++++++++++++++++++++---
 1 file changed, 35 insertions(+), 3 deletions(-)

### ec455fc7 — scrobbles: likes and deletes ingress: LB recording-feedback, get-feedback and delete-listen; Last.fm track.love/unlove; native /api/likes and DELETE /api/listens/{id} (OpenAPI blessed, TS regenerated)

- Author: alneb
- Date: 2026-12-08

 ...e67c19a0abc7abcf7b1a106b2dcc4ffa9942484a55.json | 146 ++++++++
 ...769f6994575e3fe0735903afb832a52b4e770f98f9.json |  26 ++
 crates/chorus-api/src/lib.rs                       |   4 +
 crates/chorus-api/src/likes.rs                     | 166 +++++++++
 crates/chorus-api/src/openapi.rs                   |   3 +-
 crates/chorus-domain/src/openapi.rs                |   2 +
 crates/chorus-lb/src/audioscrobbler.rs             |  39 ++-
 crates/chorus-lb/src/listenbrainz.rs               | 135 +++++++
 crates/chorus-lb/tests/http.rs                     |  81 +++++
 crates/chorus-services/src/scrobble/likes.rs       |  39 ++-
 crates/chorus-store/src/like.rs                    |   5 +
 crates/chorus-store/src/scrobble.rs                |  49 +++
 docs/api/openapi.json                              | 389 ++++++++++++++++++++-
 web/src/lib/api/schema.ts                          | 237 +++++++++++++
 14 files changed, 1310 insertions(+), 11 deletions(-)

### 6721a63d — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 86 +++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 83 insertions(+), 3 deletions(-)

### 06e0da4f — scrobbles: likes (love/hate per recording, migration 0004), Subsonic star/unstar/getStarred2 and starred fields, likes and listen deletes mirrored through the outbox as typed jobs (LB feedback, Last.fm love/unlove, LB delete-listen)

- Author: alneb
- Date: 2026-12-08

 ...b54051899bded3bd047e93e6ec5d312e9336ffc354.json |  38 ++
 ...3903f227a5cdfef483730c77abaebf0cb86ac4ece9.json |  12 +
 ...59bd9f09d07e6cd65d6175ca786d3ebe39d8c0307c.json |  12 +
 ...c9bc793951c404a26424f4194d6846de90100c7839.json |  38 ++
 ...ef8688b4aea7d75d6720b8f45ccf63f1745209f5de.json |  12 +
 ...3f756d2f3436708976eca9101d4160fc4dd87fcca6.json |  26 +
 ...d674c0314fb5334f546322e97f51c0fa38c0a5ca51.json |  26 +
 ...f08f119b2fb697034476b9df7a5ef5e8109d93a530.json |  98 ++++
 ...afa012dea263603d925c9a6146eab1f5167ca0b629.json |  12 +
 ...482a748bf91d45677930e9bc20148543dceabf32a1.json |  12 +
 ...88d772d7b96e27f35c99a543c38b40a1b062f74a6e.json |  12 +
 ...c7495901d4e479e8b7c4d2f6f68dec4798b8548ce4.json |  12 +
 ...c816c61c122e0cd10d1786d9ac0ee2a00cd807c24f.json |  26 +
 ...1922332b72ba1a73e2c80d4891771e1344e00831ba.json |  12 +
 ...dc981d32d8bd7b840d3384a420d96083a719f578d3.json |  12 +
 ...f71a7be57dac3d26cad3d59477c79273626e01a088.json |  12 +
 ...8bdb0ab970520edb1085b2260c9b8e8aca57e098cb.json | 134 +++++
 ...78e8042131d96ad8d9ba4d029f6a2d126163160921.json |  38 ++
 ...2512b326755a951a6521d0afbf67cf2396aaa7c573.json |  38 ++
 ...e3f946a1ed3466904c412bb8ab092d1475757f6613.json |  50 ++
 ...8a2a0e204d2ed36ed0b3c575ad8751f38ee00a8f60.json |  12 +
 ...94042762b626a7eccc5566ec4d8a32fc5bf21cab25.json |  12 +
 ...cb8f8ffc4688532f09ab0b1492dc1dead94b315497.json |  26 +
 ...92d0823487bd2a0c7a39c9aabc11ab021ba074ca9f.json |  38 ++
 ...2bd5d578135657e9283ab8a3f11e0a18f6150f7b08.json |  12 +
 ...6d654cd48fcd8fb60be45b9001b47350e2a95da960.json |  12 +
 ...e4a0b5dffbc680b563bd605103cf05c8f49246fe99.json |  12 +
 ...bc2d14b17b56147e11f4acd25953ae4542f3cd7afc.json |  26 +
 ...11bfbc2fbfbef3f3a9fe1369db6493fb6fd53f08b3.json |  26 +
 ...88c552f6ec57812ea9a3d95de3cadf5348bc2c2866.json |  74 +++
 ...cf73673930c522d14e46acf0833c72863e284f95f0.json |  74 +++
 ...048366f08439bf84f43beab4c7c01a40ac59f80bc3.json |  38 ++
 ...2401c702831c9b4ed11866a18fd8ab3ca931c87f88.json |  38 ++
 ...7ffaff3faa658639760d735ea42020f7f3651ffac6.json |  12 +
 ...e4ecbc6aaf478c5e0cfd224aba2947bb267675537a.json |  26 +
 ...7b539c0d7252e9cf944757610636afa220a47b9162.json |  12 +
 ...30f8505212b5322457cf5def40fdd196eca21ec801.json |  33 ++
 ...bba70b45dd3d267314ebed99472fea2e0f428ab024.json |  38 ++
 crates/chorus-domain/src/change.rs                 |  24 +-
 crates/chorus-domain/src/lib.rs                    |   4 +-
 crates/chorus-domain/src/like.rs                   |  96 ++++
 crates/chorus-domain/src/outbox.rs                 |  91 +++
 crates/chorus-providers/src/listenbrainz.rs        |  60 +-
 crates/chorus-providers/tests/listenbrainz_sink.rs |  19 +
 crates/chorus-server/src/sink_cmd.rs               |  11 +
 crates/chorus-server/src/sinks.rs                  |  83 ++-
 crates/chorus-services/src/scrobble/likes.rs       | 141 +++++
 crates/chorus-services/src/scrobble/mod.rs         |   5 +
 crates/chorus-services/src/scrobble/outbox.rs      |  64 ++-
 crates/chorus-services/src/scrobble/resolve.rs     |   9 +-
 crates/chorus-services/src/scrobble/tests.rs       | 111 +++-
 crates/chorus-store/migrations/0004_likes.sql      |  84 +++
 crates/chorus-store/src/jobs.rs                    | 273 +++++++++
 crates/chorus-store/src/lib.rs                     |   8 +-
 crates/chorus-store/src/like.rs                    | 634 +++++++++++++++++++++
 crates/chorus-store/src/scrobble.rs                |  47 +-
 crates/chorus-store/src/sink.rs                    |   5 +-
 crates/chorus-subsonic/src/lib.rs                  | 148 ++++-
 crates/chorus-subsonic/src/payload.rs              |  71 ++-
 crates/chorus-subsonic/tests/http.rs               |  40 ++
 docs/api/openapi.json                              |  55 ++
 web/src/lib/api/schema.ts                          |  12 +
 62 files changed, 3193 insertions(+), 55 deletions(-)

### 808e5cca — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 4a51f178 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 32 +++++++++++++++++++++++++++++---
 1 file changed, 29 insertions(+), 3 deletions(-)

### f4051f2d — docs: sink accounts and forwarding (SCROBBLES.md), SINKS-IMPORTS open questions trimmed, DEPLOY (LB token, Last.fm API account), CREDITS, INDEX, ARCHITECTURE, PLAN, project memory; session log

- Author: alneb
- Date: 2026-12-08

 docs/ARCHITECTURE.md         |  7 ++++-
 docs/CREDITS.md              |  3 ++
 docs/INDEX.md                |  3 +-
 docs/PLAN.md                 |  3 +-
 docs/design/SCROBBLES.md     | 67 +++++++++++++++++++++++++++++++++++++++++---
 docs/design/SINKS-IMPORTS.md | 17 +++++------
 6 files changed, 85 insertions(+), 15 deletions(-)

### c671bbac — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 25 ++++++++++++++++++++++---
 1 file changed, 22 insertions(+), 3 deletions(-)

### e32fd774 — test: end-to-end chorusd against mock ListenBrainz and Last.fm (forwarding once, outage and retry, revoked token held without requests, idempotent import, clean shutdown)

- Author: alneb
- Date: 2026-12-08

 crates/chorus-server/tests/e2e.rs | 297 ++++++++++++++++++++++++++++++++++++++
 1 file changed, 297 insertions(+)

### b5519af2 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 36 +++++++++++++++++++++++++++++++++---
 1 file changed, 33 insertions(+), 3 deletions(-)

### 79b63652 — server: forward listens to each user's ListenBrainz/Last.fm account (AccountSink over the core's ScrobbleSink), outbox and now-playing tasks, chorusd sink and import commands, relink after scans

- Author: alneb
- Date: 2026-12-08

 ...943824f4aeb6d1b88b64417a59b71f054e53588f86.json |  26 ++
 Cargo.lock                                         |   4 +
 crates/chorus-domain/src/listen.rs                 |  33 ++
 crates/chorus-server/Cargo.toml                    |  11 +
 crates/chorus-server/src/import.rs                 | 194 +++++++++++
 crates/chorus-server/src/lib.rs                    |  35 ++
 crates/chorus-server/src/main.rs                   | 125 +++++--
 crates/chorus-server/src/sink_cmd.rs               | 243 ++++++++++++++
 crates/chorus-server/src/sinks.rs                  | 366 +++++++++++++++++++++
 crates/chorus-server/tests/import.rs               |  77 +++++
 crates/chorus-server/tests/sinks.rs                | 234 +++++++++++++
 crates/chorus-store/src/scrobble.rs                |  11 +
 12 files changed, 1330 insertions(+), 29 deletions(-)

### 9c2802c6 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 51 ++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 48 insertions(+), 3 deletions(-)

### ce3a7f43 — store+auth: sink accounts (migration 0003) with credentials sealed under the server key; claim only enabled sinks; outbox wake, now-playing forwarding seam, relink sweep; Last.fm poll_session

- Author: alneb
- Date: 2026-12-08

 ...dac74f840fc0ae1abd0d7030572c0f043704cfc39f.json |  12 +
 ...5cb753a55517fc3f207bb183b1e7eb43efbff11482.json | 170 +++++++++
 ...368b52c7d3e2969c97003e8a07bd2c7e1baceb6728.json |  12 +
 ...b9fb520dc0748654b7b794a95ef6c8ee6a2f20afa9.json |  12 +
 ...637cd5912082dda211b25948d06e54a95035ad0a7f.json |  12 +
 ...e07cbc95550b90aa762347286eb0feee4a47ff1068.json |  26 ++
 ...ce194400e171574e89290f263cec531acc90957231.json |  26 ++
 ...6e04e1c12edcf78cf5b220f5d2c1c4fb621e5b748.json} |   4 +-
 ...46980c474fd96cb5d95c562386963995933895cb4d.json |  33 ++
 ...3b8541619d592786d4569d8269a212462f0186b95e.json | 134 +++++++
 ...86c37f8fcdd2366c74a8048a660fa0724e11e7961f.json |  12 +
 Cargo.lock                                         |  65 ++++
 Cargo.toml                                         |   2 +
 crates/chorus-auth/Cargo.toml                      |   2 +
 crates/chorus-auth/src/lib.rs                      |   3 +
 crates/chorus-auth/src/seal.rs                     | 152 ++++++++
 crates/chorus-domain/src/outbox.rs                 |  10 +
 crates/chorus-domain/src/secret.rs                 |  22 ++
 crates/chorus-providers/src/lastfm.rs              |  57 ++-
 crates/chorus-providers/tests/lastfm_sink.rs       |  25 ++
 crates/chorus-services/src/scrobble/mod.rs         |  61 +++-
 crates/chorus-services/src/scrobble/resolve.rs     |  10 +
 crates/chorus-services/src/scrobble/tests.rs       |  29 ++
 .../chorus-store/migrations/0003_sink_accounts.sql |  37 ++
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/scrobble.rs                |  34 +-
 crates/chorus-store/src/sink.rs                    | 397 +++++++++++++++++++++
 27 files changed, 1337 insertions(+), 24 deletions(-)

### 3d5450a9 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 113 ++++++++++++++++++++++++++++++++++++++++++++++++++++++--
 1 file changed, 109 insertions(+), 4 deletions(-)

### f0c00bc4 — merge: auth follow-ups (forwarded-for from trusted proxies, OIDC return_to), LB/Last.fm sinks, history importers

- Author: alneb
- Date: 2026-12-08

### 99b1d171 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 37 +++++++++++++++++++++++++++++++------
 1 file changed, 31 insertions(+), 6 deletions(-)

### a68b82e4 — docs: M2 scrobbles core in ARCHITECTURE, PLAN status, CREDITS, INDEX, SUBSONIC, project memory; session log

- Author: alneb
- Date: 2026-12-08

 docs/ARCHITECTURE.md    | 15 ++++++++++++++-
 docs/CREDITS.md         |  6 +++++-
 docs/INDEX.md           |  2 ++
 docs/PLAN.md            |  3 ++-
 docs/design/SUBSONIC.md |  3 ++-
 5 files changed, 25 insertions(+), 4 deletions(-)

### 2fe79edd — docs: SINKS-IMPORTS.md — how the per-account clients meet the core's per-service ScrobbleSink (adapter in chorus-server; owner question)

- Author: alneb
- Date: 2026-12-08

 docs/design/SINKS-IMPORTS.md | 3 ++-
 1 file changed, 2 insertions(+), 1 deletion(-)

### d4aa6faa — test: oidc-e2e.sh checks return_to against Dex (login from /pair lands back on /pair?code=…); PASS

- Author: alneb
- Date: 2026-12-08

 docs/design/AUTH.md      | 2 +-
 docs/scripts/oidc-e2e.sh | 8 +++++---
 2 files changed, 6 insertions(+), 4 deletions(-)

### bdd9a3cd — providers: ListenBrainz and Last.fm scrobble sinks, streaming history importers

- Author: alneb
- Date: 2026-12-08

 Cargo.lock                                         |  67 ++++
 crates/chorus-providers/Cargo.toml                 |  19 +
 crates/chorus-providers/src/http.rs                | 154 ++++++++
 crates/chorus-providers/src/import/json_stream.rs  | 189 ++++++++++
 crates/chorus-providers/src/import/lastfm.rs       | 142 ++++++++
 crates/chorus-providers/src/import/listenbrainz.rs | 207 +++++++++++
 crates/chorus-providers/src/import/maloja.rs       |  89 +++++
 crates/chorus-providers/src/import/mod.rs          | 335 +++++++++++++++++
 crates/chorus-providers/src/import/spotify.rs      | 222 ++++++++++++
 crates/chorus-providers/src/lastfm.rs              | 403 +++++++++++++++++++++
 crates/chorus-providers/src/lib.rs                 |  16 +-
 crates/chorus-providers/src/listenbrainz.rs        | 403 +++++++++++++++++++++
 crates/chorus-providers/src/scrobble.rs            |  51 +++
 .../tests/data/lastfm-sig-vector.txt               |   1 +
 .../tests/data/lastfm/recenttracks-page.json       |   6 +
 .../tests/data/listenbrainz/listens/2023/11.jsonl  |   5 +
 .../data/maloja/maloja_export_2023_11_14.json      |  37 ++
 .../spotify/Streaming_History_Audio_2023_0.json    |   9 +
 crates/chorus-providers/tests/lastfm_sink.rs       | 185 ++++++++++
 crates/chorus-providers/tests/listenbrainz_sink.rs | 180 +++++++++
 crates/chorus-providers/tests/mock/mod.rs          | 118 ++++++
 docs/CREDITS.md                                    |   8 +
 docs/INDEX.md                                      |   4 +-
 docs/design/SINKS-IMPORTS.md                       | 119 ++++++
 24 files changed, 2965 insertions(+), 4 deletions(-)

### ab02d63a — auth: client address behind trusted proxies (--forwarded-for-from) and OIDC return_to

- Author: alneb
- Date: 2026-12-08

 crates/chorus-api/src/client_addr.rs  | 227 ++++++++++++++++++++++++++++++++++
 crates/chorus-api/src/lib.rs          |   4 +
 crates/chorus-api/src/login.rs        |  62 +++++++---
 crates/chorus-api/src/mode.rs         |   5 +
 crates/chorus-api/src/pairing.rs      |  21 ++--
 crates/chorus-api/tests/common/mod.rs |  48 ++++++-
 crates/chorus-api/tests/connect.rs    |   1 +
 crates/chorus-api/tests/library.rs    |   1 +
 crates/chorus-api/tests/modes.rs      |  61 ++++++++-
 crates/chorus-api/tests/pairing.rs    |  49 ++++++++
 crates/chorus-api/tests/password.rs   |  22 ++++
 crates/chorus-api/tests/sync.rs       |   1 +
 crates/chorus-auth/src/device_flow.rs |  21 +++-
 crates/chorus-auth/src/lib.rs         |   1 +
 crates/chorus-auth/src/oidc.rs        |  25 ++--
 crates/chorus-auth/src/password.rs    |   5 +-
 crates/chorus-auth/src/return_to.rs   |  86 +++++++++++++
 crates/chorus-server/src/main.rs      |  16 +++
 docs/CREDITS.md                       |   2 +
 docs/api/openapi.json                 |  15 ++-
 docs/design/AUTH.md                   |  25 +++-
 web/src/Pair.svelte                   |  27 +++-
 web/src/lib/api/schema.ts             |  12 +-
 web/src/lib/session.ts                |  20 ++-
 24 files changed, 695 insertions(+), 62 deletions(-)

### 32b7dd86 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 63 ++++++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 58 insertions(+), 5 deletions(-)

### 399d988d — ingress: ListenBrainz /1/ (submit-listens, validate-token, user listens + playing-now) and Last.fm 2.0 (getMobileSession, track.scrobble, updateNowPlaying) in chorus-lb, mounted by chorusd; Subsonic scrobble records listens and now playing; POST /api/plays + GET /api/listens (OpenAPI blessed, TS regenerated); device_for_api_key shared; SCROBBLES.md ingress, setup, failure modes, open questions

- Author: alneb
- Date: 2026-12-08

 Cargo.lock                             |  16 ++
 Cargo.toml                             |   1 +
 crates/chorus-api/Cargo.toml           |   1 +
 crates/chorus-api/src/lib.rs           |  13 +-
 crates/chorus-api/src/openapi.rs       |   1 +
 crates/chorus-api/src/plays.rs         | 184 +++++++++++++
 crates/chorus-api/tests/common/mod.rs  |   1 +
 crates/chorus-api/tests/connect.rs     |   1 +
 crates/chorus-api/tests/library.rs     |   1 +
 crates/chorus-api/tests/plays.rs       |  80 ++++++
 crates/chorus-api/tests/sync.rs        |   1 +
 crates/chorus-auth/src/lib.rs          |  11 +
 crates/chorus-domain/src/openapi.rs    |   1 +
 crates/chorus-lb/Cargo.toml            |  16 ++
 crates/chorus-lb/src/audioscrobbler.rs | 392 ++++++++++++++++++++++++++++
 crates/chorus-lb/src/lib.rs            |  78 +++++-
 crates/chorus-lb/src/listenbrainz.rs   | 453 +++++++++++++++++++++++++++++++++
 crates/chorus-lb/tests/http.rs         | 253 ++++++++++++++++++
 crates/chorus-server/Cargo.toml        |   1 +
 crates/chorus-server/src/main.rs       |  12 +-
 crates/chorus-subsonic/src/lib.rs      |  83 +++++-
 crates/chorus-subsonic/tests/http.rs   |  39 ++-
 docs/api/openapi.json                  | 417 ++++++++++++++++++++++++++++++
 docs/design/SCROBBLES.md               |  75 +++++-
 web/src/lib/api/schema.ts              | 208 +++++++++++++++
 25 files changed, 2312 insertions(+), 27 deletions(-)

### c32092e1 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 45 +++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 41 insertions(+), 4 deletions(-)

### e2e4e6f9 — services: scrobble use cases (submit, library_listen, play_events with split listens, now playing), resolver v1 (MBID, ISRC, normalised text; MusicBrainz seam), outbox worker over a ScrobbleSink trait; dedup also by artist+title and by pre-resolved links; store test-util fixtures

- Author: alneb
- Date: 2026-12-08

 ...abd96c42838fa1c547fae3c353c1d1e5901513e04.json} |  40 +++-
 ...f5157b2eaca4d2e13a91f69846ba79813b86dc7072.json |  26 +++
 crates/chorus-domain/src/listen.rs                 |  41 +++-
 crates/chorus-services/Cargo.toml                  |   1 +
 crates/chorus-services/src/lib.rs                  |   3 +-
 crates/chorus-services/src/scrobble/mod.rs         | 242 +++++++++++++++++++++
 crates/chorus-services/src/scrobble/outbox.rs      | 120 ++++++++++
 crates/chorus-services/src/scrobble/resolve.rs     | 102 +++++++++
 crates/chorus-services/src/scrobble/tests.rs       | 216 ++++++++++++++++++
 crates/chorus-store/Cargo.toml                     |   5 +
 crates/chorus-store/src/lib.rs                     |  22 +-
 crates/chorus-store/src/scrobble.rs                |  55 +++--
 12 files changed, 838 insertions(+), 35 deletions(-)

### 50ce1b44 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 68 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 64 insertions(+), 4 deletions(-)

### 02e79365 — store: migration 0002_scrobbles (play, play_event, listen, listen_link, scrobble_sink, outbox, sink_ack); play events judged in the write tx, listens deduped by same_listen, per-key links with change log, outbox claim/settle/release with acks

- Author: alneb
- Date: 2026-12-08

 ...aaa14d1f7158ed1da6a4aa3a1505d696c2e87ec18e.json |   12 +
 ...a8786c2790ba391d4332857a0e8f2a84ddf6c4a629.json |   38 +
 ...757d5f6d3c0ac9de6d4a25486ed60f08d1f8a41f24.json |   12 +
 ...a9a72b5c5475263fa620e4a40dbfcf76bce7d1512d.json |   26 +
 ...b47762f09a2a214535642f8db20bf1bdbbbf889090.json |   12 +
 ...873b5e1f6719f4a16eac3b30435ab8753b813585bb.json |   12 +
 ...7a54df8bac4b3e84603ffec04055ebf4966127baac.json |   12 +
 ...2e6e9cb7f224a1cbe58d1fa4165706d35218630c7c.json |   26 +
 ...731830fcf7413a36a7d572026249114a7c7046190a.json |   12 +
 ...9af5ebe1803c5d500c71b00450cc1f17b599d9835a.json |   12 +
 ...de72714792caa12d90a17fe6207b33708578dd43cf.json |   26 +
 ...99ac8cab6e2e7be6ac6803ac040bdebded3fd5de9b.json |   12 +
 ...dbb9f86088446eb19b5865c5f572677d4fb519f8fd.json |   26 +
 ...3b5a67c3ebf5fb107368186f0391cb1036936fadb2.json |   26 +
 ...a4ad540e2bf0a6d58cfdb95e12ba5c64b4ed282a95.json |  110 ++
 ...71a944a03cb35abab375ec9f9fc10c2015647ea0c7.json |   12 +
 ...06e358c52397215cacec485a7da5c05cbb3110cb25.json |  124 ++
 ...b91dbe8137d7f17d51a5c23425e9020c886f92fada.json |   86 ++
 ...9595ef39de72ac0b4dfbe3d456589471068b21aaa6.json |   21 +
 ...32642e35901bdffa6eae975cfa6decde35cfef1d5c.json |   12 +
 ...5263f916fddb58356edef4bea972283f8de53d43c2.json |   47 +
 ...167386f28313a38e4198449b8bb65db334bb388553.json |   86 ++
 ...641c7c71c988aeb3d09f60939ff104ec4988d386a2.json |   26 +
 ...5d3a20c3d304908f80983f72ddcb59ff3ebc2c8a13.json |   33 +
 ...a84ff1c65df6c651ba31fd4f37a38030fa6966a683.json |   12 +
 ...ab06d4e943cafb04910c50990b23db223cff630ca3.json |  254 ++++
 ...9c386a77b176772045455d904a15d61ef842dc8150.json |   12 +
 ...a9e304d1471a331f2c48959ef6d51282e24f183f85.json |   12 +
 ...ad03dd7ebda20fa96d17f2a640373d54395f7632f5.json |  158 +++
 ...fccfbd44a7a4d935f8d3babdec2b24748c65d9f7ff.json |   12 +
 ...8726c6953675750fc44dfb73c9a14b6da7a7ba2789.json |   12 +
 ...38316e9ead58986912fac0e23f95e8cc41f2aba986.json |  242 ++++
 ...c71f3c7fe65a8cfec26356f1323c01c25bf4da9433.json |   74 ++
 ...ff0273582d310efe799341431ba12154e699ff2535.json |   12 +
 ...3fd8ba742d16a2452b3b7b619574fb153f9a6e8021.json |   12 +
 crates/chorus-domain/src/link.rs                   |    8 +-
 crates/chorus-store/migrations/0002_scrobbles.sql  |  147 +++
 crates/chorus-store/src/lib.rs                     |    5 +
 crates/chorus-store/src/scrobble.rs                | 1247 ++++++++++++++++++++
 docs/design/STORE.md                               |    6 +-
 40 files changed, 3043 insertions(+), 3 deletions(-)

### d64b3e3a — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 34 +++++++++++++++++++++++++++-------
 1 file changed, 27 insertions(+), 7 deletions(-)

### e67c511b — domain: M2 scrobble model: PlayEvent/PlayId/EventSeq, judge (heard-time rule + Maloja split), ListenText/ListenOrigin/NewListen, same_listen dedup, LinkMethod/Link, outbox Delivery state machine; property tests; SCROBBLES.md prior art + model

- Author: alneb
- Date: 2026-12-08

 crates/chorus-domain/src/lib.rs     |   6 +-
 crates/chorus-domain/src/link.rs    |  87 ++++++
 crates/chorus-domain/src/listen.rs  | 550 ++++++++++++++++++++++++++++++++++--
 crates/chorus-domain/src/openapi.rs |   3 +
 crates/chorus-domain/src/outbox.rs  | 243 ++++++++++++++++
 crates/chorus-domain/src/time.rs    |   2 +
 docs/design/SCROBBLES.md            |  76 +++++
 7 files changed, 944 insertions(+), 23 deletions(-)

### a74781f8 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 28 +++++++++++++++++++++++++---
 1 file changed, 25 insertions(+), 3 deletions(-)

### c0ec92d1 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### e574ba3a — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 25 ++++++++++++++++++++++---
 1 file changed, 22 insertions(+), 3 deletions(-)

### 312d80bd — docs: M1 wrap-up: real-library scan and OIDC e2e on the squashed schema

- Author: alneb
- Date: 2026-12-08

 docs/design/STORE.md | 2 ++
 1 file changed, 2 insertions(+)

### 7301c69d — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 51 +++++++++++++++++++++++++++++++++++++++++----------
 1 file changed, 41 insertions(+), 10 deletions(-)

### 1378778e — store: squash M1 migrations 0001-0010 into 0001_schema.sql (verified identical schema, 37 objects); perf rerun after auth: all budgets met

- Author: alneb
- Date: 2026-12-08

 crates/chorus-auth/src/password.rs                 |   2 +-
 crates/chorus-perf/src/synth.rs                    |   5 +-
 .../{0001_library.sql => 0001_schema.sql}          | 121 ++++++++++++++++++++-
 crates/chorus-store/migrations/0002_search.sql     |  79 --------------
 crates/chorus-store/migrations/0003_auth.sql       |  44 --------
 crates/chorus-store/migrations/0004_sessions.sql   |  17 ---
 crates/chorus-store/migrations/0005_queue.sql      |  14 ---
 .../migrations/0006_browse_indexes.sql             |  15 ---
 crates/chorus-store/migrations/0007_drop_fts.sql   |  21 ----
 crates/chorus-store/migrations/0009_passwords.sql  |   9 --
 .../migrations/0010_auth_hardening.sql             |  10 --
 crates/chorus-store/src/auth.rs                    |   5 +-
 crates/chorus-store/src/browse.rs                  |   4 +-
 docs/design/AUTH.md                                |   9 +-
 docs/design/CONNECT.md                             |   3 +-
 docs/design/PERF.md                                |  16 +++
 docs/design/STORE.md                               |   8 +-
 17 files changed, 154 insertions(+), 228 deletions(-)

### 6b09648d — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 82 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 77 insertions(+), 5 deletions(-)

### 7378ff69 — docs: session 004 (agents resumed, device logins merged); web UI milestone references M7→M6

- Author: alneb
- Date: 2026-12-08

 docs/design/AUTH.md              | 6 +++---
 web/src/Pair.svelte              | 2 +-
 web/src/lib/PasswordLogin.svelte | 2 +-
 web/src/main.ts                  | 2 +-
 4 files changed, 6 insertions(+), 6 deletions(-)

### b64d30b0 — auth: device logins after rebase onto main: Identity claims, UserRow.generation, --auth-mode in the e2e, a deterministic forged-signature test; gate and oidc-device-e2e PASS

- Author: alneb
- Date: 2026-12-08

 crates/chorus-auth/src/device_flow.rs | 9 ++++-----
 crates/chorus-auth/src/pairing.rs     | 2 +-
 docs/scripts/oidc-device-e2e.sh       | 4 ++--
 3 files changed, 7 insertions(+), 8 deletions(-)

### ed048983 — auth: device logins: native pairing (RFC 8628 shape), IdP device flow + ID-token exchange, chorus login

- Author: alneb
- Date: 2026-12-08

 Cargo.lock                                   |  57 +++
 crates/chorus-api/Cargo.toml                 |   2 +
 crates/chorus-api/src/lib.rs                 |   9 +
 crates/chorus-api/src/login.rs               |  34 +-
 crates/chorus-api/src/openapi.rs             |   2 +-
 crates/chorus-api/src/pairing.rs             | 519 ++++++++++++++++++++++
 crates/chorus-api/tests/common/mod.rs        |   1 +
 crates/chorus-api/tests/connect.rs           |   1 +
 crates/chorus-api/tests/library.rs           |   1 +
 crates/chorus-api/tests/openapi.rs           |   6 +
 crates/chorus-api/tests/pairing.rs           | 261 +++++++++++
 crates/chorus-api/tests/sync.rs              |   1 +
 crates/chorus-auth/Cargo.toml                |   5 +
 crates/chorus-auth/src/device_flow.rs        | 244 ++++++++++
 crates/chorus-auth/src/lib.rs                |   2 +
 crates/chorus-auth/src/oidc.rs               |  17 +-
 crates/chorus-auth/src/pairing.rs            | 454 +++++++++++++++++++
 crates/chorus-auth/tests/data/test-rsa.pem   |  27 ++
 crates/chorus-client-core/Cargo.toml         |  12 +
 crates/chorus-client-core/src/credentials.rs | 103 +++++
 crates/chorus-client-core/src/lib.rs         |   6 +
 crates/chorus-client-core/src/login.rs       | 432 ++++++++++++++++++
 crates/chorus-server/src/main.rs             |  32 +-
 crates/chorus-tui/Cargo.toml                 |   5 +
 crates/chorus-tui/src/main.rs                |  98 +++-
 docs/CREDITS.md                              |   5 +
 docs/INDEX.md                                |   4 +-
 docs/api/openapi.json                        | 642 ++++++++++++++++++++++++++-
 docs/design/AUTH.md                          | 103 ++++-
 docs/scripts/oidc-device-e2e.sh              | 153 +++++++
 web/src/Pair.svelte                          |  57 +++
 web/src/lib/api/schema.ts                    | 523 ++++++++++++++++++++++
 web/src/main.ts                              |   4 +-
 33 files changed, 3790 insertions(+), 32 deletions(-)

### cdc734ca — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 32 +++++++++++++++++++++++++++++---
 1 file changed, 29 insertions(+), 3 deletions(-)

### 7697a36e — docs: auth deployment modes built, password login, review fixes, failure modes and prior art (AUTH, DEPLOY, ARCHITECTURE, ADR 0006, PLAN, CREDITS)

- Author: alneb
- Date: 2026-12-08

 docs/ARCHITECTURE.md            |   8 +--
 docs/CREDITS.md                 |  12 +++++
 docs/INDEX.md                   |   3 +-
 docs/PLAN.md                    |  14 ++++--
 docs/adr/0006-auth-oidc-gate.md |   8 +++
 docs/design/AUTH.md             | 107 ++++++++++++++++++++++++++++++++--------
 6 files changed, 123 insertions(+), 29 deletions(-)

### 3928ad89 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 70 +++++++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 66 insertions(+), 4 deletions(-)

### 019470b3 — auth: security review fixes 2-9 and hardening (OIDC state cookie, link by preferred_username only behind --oidc-link-existing in one tx, absolute session lifetime, user logout + user generation for signed URLs, WebSocket Origin check, logout wakes sockets, generic errors, constant /rest work, loopback-only insecure cookies)

- Author: alneb
- Date: 2026-12-08

 ...caa666b212e00dc72352ba2cbbdf54b1e0ea9529b.json} |  12 +-
 ...acab20f199fe59c6c98005046b01f47ea573960614.json |  74 +++++++
 ...9e51c77ff1a285bda6d05944452f4ab246b32653a.json} |  16 +-
 ...9493f056b0df07c7950770a60d6c89312dc2f8834.json} |  32 ++-
 ...f259c5677075428c7c0817edad85ee3b48e72e60f.json} |  32 ++-
 ...18f426d876308be6a2e57eba5e36ad878620faefff.json |  12 ++
 ...e03e0691701eab95d6f36af6858bc07d148d819d5.json} |  32 ++-
 ...96723eda974d3a5cf59613734b3ec3bffbcb38251.json} |  16 +-
 ...4a4e7388a1e5385cf13d29fca50e5386eb78ad0a6.json} |  22 ++-
 ...e5947e763fcf4e82823f0d54d7bcf4e4466186cb07.json |  12 ++
 ...7f70230b79a6a2246204bd3a1cf2f69c97da5b829.json} |  32 ++-
 crates/chorus-api/src/lib.rs                       |  36 +++-
 crates/chorus-api/src/library.rs                   |  12 +-
 crates/chorus-api/src/login.rs                     | 130 +++++++++----
 crates/chorus-api/src/sync.rs                      |  66 +++++--
 crates/chorus-api/tests/auth.rs                    |  28 +++
 crates/chorus-api/tests/common/mod.rs              |   2 +
 crates/chorus-api/tests/connect.rs                 |   2 +
 crates/chorus-api/tests/library.rs                 |   2 +
 crates/chorus-api/tests/modes.rs                   |  39 ++++
 crates/chorus-api/tests/sync.rs                    |  36 ++++
 crates/chorus-auth/src/lib.rs                      |  42 ++--
 crates/chorus-auth/src/oidc.rs                     | 150 +++++++++------
 crates/chorus-server/src/main.rs                   |  32 ++-
 .../migrations/0010_auth_hardening.sql             |  10 +
 crates/chorus-store/src/auth.rs                    | 214 +++++++++++++++++----
 crates/chorus-store/src/lib.rs                     |   2 +-
 docs/api/openapi.json                              |  43 ++++-
 docs/scripts/oidc-e2e.sh                           |  51 +++--
 web/src/lib/api/schema.ts                          |  32 ++-
 30 files changed, 963 insertions(+), 258 deletions(-)

### 624bf51b — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 92 +++++++++++++++++++++++++++++++++++++++------------------
 1 file changed, 64 insertions(+), 28 deletions(-)

### b8a1ced5 — auth: password login for --auth-mode local (argon2id, dummy-hash verify, per-user+peer limit), POST /auth/login, POST /api/auth/token, chorusd user passwd, web login form

- Author: alneb
- Date: 2026-12-08

 ...1afa33056e935b7ac098a65186677dc4eedce1ebfc.json |  62 +++++
 ...49f7596468272a21be5011f42bb88a282bbdf2b3f3.json |  12 +
 Cargo.lock                                         |  55 +++++
 Cargo.toml                                         |   2 +
 crates/chorus-api/src/lib.rs                       |  42 +++-
 crates/chorus-api/src/login.rs                     | 135 ++++++++++-
 crates/chorus-api/src/mode.rs                      |  25 +-
 crates/chorus-api/tests/auth.rs                    |   6 +-
 crates/chorus-api/tests/connect.rs                 |   2 +-
 crates/chorus-api/tests/library.rs                 |   2 +-
 crates/chorus-api/tests/modes.rs                   |   2 +-
 crates/chorus-api/tests/password.rs                | 118 ++++++++++
 crates/chorus-api/tests/sync.rs                    |   2 +-
 crates/chorus-auth/Cargo.toml                      |   2 +
 crates/chorus-auth/src/lib.rs                      |  63 ++++-
 crates/chorus-auth/src/password.rs                 | 254 +++++++++++++++++++++
 crates/chorus-server/Cargo.toml                    |   1 +
 crates/chorus-server/src/main.rs                   |  45 +++-
 crates/chorus-store/migrations/0009_passwords.sql  |   9 +
 crates/chorus-store/src/auth.rs                    |  82 ++++++-
 crates/chorus-store/src/lib.rs                     |   9 +-
 docs/api/openapi.json                              | 242 ++++++++++++++++++++
 web/src/App.svelte                                 |   3 +-
 web/src/lib/PasswordLogin.svelte                   |  44 ++++
 web/src/lib/api/schema.ts                          | 188 +++++++++++++++
 25 files changed, 1368 insertions(+), 39 deletions(-)

### a2611136 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 29 ++++++++++++++++++++++++++---
 1 file changed, 26 insertions(+), 3 deletions(-)

### c228586b — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 35 ++++++++++++++++++++++++++++++++---
 1 file changed, 32 insertions(+), 3 deletions(-)

### a1193992 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 31 +++++++++++++++++++++++++++----
 1 file changed, 27 insertions(+), 4 deletions(-)

### d24eee1d — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 47 ++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 44 insertions(+), 3 deletions(-)

### 28760361 — plan: M5 designed from scratch (coldstore as inspiration); swap M6 (web UI) and M7 (Atlas plugin)

- Author: alneb
- Date: 2026-12-08

 docs/CREDITS.md                      |  3 ++-
 docs/PLAN.md                         | 12 +++++++-----
 docs/design/AUTH.md                  |  2 +-
 docs/research/00-existing-systems.md |  3 ++-
 4 files changed, 12 insertions(+), 8 deletions(-)

### fd6080ce — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 43 ++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 40 insertions(+), 3 deletions(-)

### 8629c084 — auth: deployment modes (--auth-mode local|oidc|oidc-gated|proxy-header) replace --gate; GET /api/auth/methods; web entry asks it

- Author: alneb
- Date: 2026-12-08

 crates/chorus-api/src/gate.rs         | 112 -----------------------
 crates/chorus-api/src/lib.rs          | 154 +++++++------------------------
 crates/chorus-api/src/login.rs        | 143 +++++++++++++++++++++++++++++
 crates/chorus-api/src/mode.rs         | 166 ++++++++++++++++++++++++++++++++++
 crates/chorus-api/tests/auth.rs       |  44 +++------
 crates/chorus-api/tests/common/mod.rs |  93 +++++++++++++++++++
 crates/chorus-api/tests/connect.rs    |   5 +-
 crates/chorus-api/tests/library.rs    |   5 +-
 crates/chorus-api/tests/modes.rs      |  76 ++++++++++++++++
 crates/chorus-api/tests/sync.rs       |   5 +-
 crates/chorus-domain/src/lib.rs       |   1 +
 crates/chorus-domain/src/login.rs     | 104 +++++++++++++++++++++
 crates/chorus-domain/src/openapi.rs   |   9 +-
 crates/chorus-server/src/main.rs      |  64 ++++++-------
 docs/api/openapi.json                 |  74 ++++++++++++++-
 docs/scripts/oidc-e2e.sh              |   2 +-
 web/src/App.svelte                    |  39 ++++++--
 web/src/lib/api/schema.ts             |  63 ++++++++++++-
 web/src/lib/session.ts                |  56 ++++++++++++
 19 files changed, 895 insertions(+), 320 deletions(-)

### 8eb14568 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 24 +++++++++++++++++++++---
 1 file changed, 21 insertions(+), 3 deletions(-)

### 3dabe3cd — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 37 ++++++++++++++++++++++++++++++++++---
 1 file changed, 34 insertions(+), 3 deletions(-)

### 3fe02876 — auth: device last_seen_at on every device auth path (bearer, Subsonic apiKey/legacy, signed URLs), at most one write a minute; shown in device list

- Author: alneb
- Date: 2026-12-08

 ...126d911c516f02b8cb93dce426a4215e11d3ae7b2.json} |  18 +++-
 ...aeac946e6c44c60133a3f64c40c0bf56d1705112b.json} |  18 +++-
 ...f751075e15ed0cb6e73cad1e4011f8ce20cba9ffd.json} |  18 +++-
 ...912896f57c963585d8fdb5f92b753965178be5e952.json |  12 +++
 ...2c5f3c504036abe79692205eb2003fc06f020d214.json} |  18 +++-
 crates/chorus-api/src/lib.rs                       |   4 +-
 crates/chorus-api/src/library.rs                   |  17 ++--
 crates/chorus-api/src/sync.rs                      |   1 +
 crates/chorus-api/tests/auth.rs                    |  26 ++++++
 crates/chorus-api/tests/library.rs                 |  27 +++++-
 crates/chorus-auth/src/lib.rs                      |  27 ++++++
 crates/chorus-server/src/main.rs                   |  35 +++++++-
 crates/chorus-store/src/auth.rs                    | 100 ++++++++++++++++++++-
 crates/chorus-store/src/lib.rs                     |   2 +-
 14 files changed, 296 insertions(+), 27 deletions(-)

### c1a40ebb — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 31 ++++++++++++++++++++++++++++---
 1 file changed, 28 insertions(+), 3 deletions(-)

### c71a1885 — docs: auth deployment modes (local, oidc, oidc-gated, proxy-header) and session 004 log

- Author: alneb
- Date: 2026-12-08

 docs/design/AUTH.md | 16 ++++++++++++++++
 1 file changed, 16 insertions(+)

### efbe5128 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 45 ++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 42 insertions(+), 3 deletions(-)

### 2fad2f94 — search: read the library as packed JSON rows (sqlx fetch 550 -> 110 ms); memory budget 256 MiB PSS (owner)

- Author: alneb
- Date: 2026-12-08

 ...ee2ecca47572519baa840bc363ec3dc88efacbcb40.json |  21 +++
 ...e1f8f01a4bb50b15f570257d81a14f8cc6e99c34b0.json |  62 --------
 ...561b4973d4e973b02e32565f9dee62b4050607bfe0.json |  50 ------
 ...3f8f1f0c3184871e72f40d12425e338933fff3adaa.json |  21 +++
 ...ad08edd6ce975e2ff0d6f857c4fd69b0558df9e313.json |  50 ------
 ...258017db731d9c5305c5f4d2ac91713b07c68c0fcc.json |  50 ------
 ...4d189cd02233f9485c3bb80308c2019d79d7212f86.json |  21 +++
 ...32555d35b6f1569c9c90bb24de9fa63ee1f3bde48d.json |  50 ------
 ...cc4c15d9398ac00aadd9b1ce95b82ec18dda88addf.json |  50 ------
 ...f730ef7b926407fd35793bf100866b35a2c871ffaa.json |  21 +++
 ...3b6774d37027e0643c30d45bd64947c9f10d837c7d.json |  21 +++
 ...1a5aab080300e9541b4aeb49f5718638522414f468.json |  21 +++
 Cargo.lock                                         |   1 +
 crates/chorus-perf/src/main.rs                     |   5 +-
 crates/chorus-store/Cargo.toml                     |   1 +
 crates/chorus-store/src/search.rs                  | 176 ++++++++++++---------
 docs/PLAN.md                                       |   2 +-
 docs/design/PERF.md                                |  37 ++++-
 18 files changed, 272 insertions(+), 388 deletions(-)

### 1468be26 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 72 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 69 insertions(+), 3 deletions(-)

### 7e83fc5d — M1: exact importance-ranked search in memory (chorus-search), FTS5 dropped

- Author: alneb
- Date: 2026-12-08

 ...a3cc345bf26db162ed8b6fba8c48e9ad6e66b125f9.json |  26 ++
 ...e68a0636e4dff486400775b1ca3b84fe86a42295d8.json |  45 +++
 ...8f70d6c79b870cb8a3dc4e9d9b018e45cd154b8f61.json |  45 ---
 ...e1f8f01a4bb50b15f570257d81a14f8cc6e99c34b0.json |  62 ++++
 ...561b4973d4e973b02e32565f9dee62b4050607bfe0.json |  50 +++
 ...76f5f1d974569dd103ee12e3f465bab4dcfa83b510.json |  12 -
 ...74c76bbebbd3e15330943067e4bde16687df16eade.json |  26 --
 ...5e757d36bec55aa0b0af9020e2be4a3035181ab7fd.json |  26 ++
 ...ad08edd6ce975e2ff0d6f857c4fd69b0558df9e313.json |  50 +++
 ...10b3e129608089ee4a034fba51c6a6ffcf98ebe46a.json |  38 +++
 ...258017db731d9c5305c5f4d2ac91713b07c68c0fcc.json |  50 +++
 ...c9e4653cad301f54cf55105b386ab1df3a4758df8d.json |  38 +++
 ...50e01e05bd6b9780f21b0581006f8ca95fa18690e3.json |  26 --
 ...32555d35b6f1569c9c90bb24de9fa63ee1f3bde48d.json |  50 +++
 ...cc4c15d9398ac00aadd9b1ce95b82ec18dda88addf.json |  50 +++
 Cargo.lock                                         |   9 +
 Cargo.toml                                         |   1 +
 crates/chorus-api/src/lib.rs                       |   2 +
 crates/chorus-api/src/library.rs                   |  10 +-
 crates/chorus-api/tests/auth.rs                    |   1 +
 crates/chorus-api/tests/connect.rs                 |   1 +
 crates/chorus-api/tests/library.rs                 |   1 +
 crates/chorus-api/tests/sync.rs                    |   1 +
 crates/chorus-search/Cargo.toml                    |  13 +
 crates/chorus-search/src/index.rs                  | 354 +++++++++++++++++++++
 crates/chorus-search/src/lib.rs                    | 194 +++++++++++
 crates/chorus-search/src/model.rs                  |  94 ++++++
 crates/chorus-search/src/text.rs                   |  62 ++++
 crates/chorus-server/src/main.rs                   |  12 +-
 crates/chorus-services/Cargo.toml                  |   1 +
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/search.rs               | 263 +++++++++++++++
 crates/chorus-store/Cargo.toml                     |   1 +
 crates/chorus-store/migrations/0007_drop_fts.sql   |  21 ++
 crates/chorus-store/src/browse.rs                  | 165 ++++------
 crates/chorus-store/src/lib.rs                     |   5 +-
 crates/chorus-store/src/library.rs                 |  23 --
 crates/chorus-store/src/search.rs                  | 227 +++++++++++++
 crates/chorus-subsonic/src/lib.rs                  |  18 +-
 crates/chorus-subsonic/tests/http.rs               |   3 +-
 docs/INDEX.md                                      |   1 +
 docs/design/PERF.md                                |  50 +++
 docs/design/SEARCH.md                              | 144 +++++++++
 43 files changed, 2019 insertions(+), 253 deletions(-)

### 1b031a87 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 28 +++++++++++++++++++++++++---
 1 file changed, 25 insertions(+), 3 deletions(-)

### 830ed2ed — build: fat LTO release profile (22.6 -> 15.0 MB, latency unchanged)

- Author: alneb
- Date: 2026-12-08

 Cargo.toml          |  8 ++++++++
 docs/design/PERF.md | 27 +++++++++++++++++++++++++++
 2 files changed, 35 insertions(+)

### f8ecd813 — docs: update HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 52 ++++++++++++++++++++++++++++++++++++++++++++++++----
 1 file changed, 48 insertions(+), 4 deletions(-)

### 19b4f6a9 — perf: meet every 100k budget (ids-first browse, sync PK walk, PSS memory)

- Author: alneb
- Date: 2026-12-08

 ...35a2e0874ccf11208c71be86ff6cbf9dcceafc8af.json} |   4 +-
 ...03259b07a1070da9a52bb2f0df376e44482620fbf4.json |  26 ++
 ...74c76bbebbd3e15330943067e4bde16687df16eade.json |  26 ++
 ...c3ffa76ad7a0107f202d41b3cca75fe20cb49776ba.json |  26 ++
 ...a72bc89ae382bb73786e8bb11aa41873d06144b8a.json} |   6 +-
 ...1bd581a6101518aa09a820d36c65708ad4e158d09.json} |   4 +-
 ...585379b6adbc5c10aac9970f2d2d5f989c7d20bab3.json |  26 ++
 ...7b2e4b5dea37b89e556b01da8541cd7a5a87ec38db.json |  26 ++
 ...6f87b53a48fb9b7d1e98af0375927732d01a91d99.json} |   4 +-
 ...a2e4c9ccfe4aceae8af76427cb5abdfe5d51090948.json |  83 -----
 ...50e01e05bd6b9780f21b0581006f8ca95fa18690e3.json |  26 ++
 ...71b6c2d8e0c36a685d2ff9e171d374d1c1516fd5fe.json |  95 ------
 ...55dafe8bf9d9d1c3a230c8a655c8d61573b9f0ede4.json |  26 ++
 ...5c150479eb4197e1601dda448ee0bde62be3c710fa.json |  26 ++
 ...4fb0cb8200b99b95c8a32fa20ceb059ec2d6f90d4d.json |  26 ++
 crates/chorus-perf/src/main.rs                     | 109 +++++--
 .../migrations/0006_browse_indexes.sql             |  15 +
 crates/chorus-store/src/browse.rs                  | 342 +++++++++++++--------
 crates/chorus-store/src/lib.rs                     |   6 +
 crates/chorus-store/src/library.rs                 |  15 +
 crates/chorus-store/src/sync.rs                    |   9 +-
 docs/design/PERF.md                                | 100 +++++-
 22 files changed, 666 insertions(+), 360 deletions(-)

### bd3a9f87 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 30 +++++++++++++++++++++++++++---
 1 file changed, 27 insertions(+), 3 deletions(-)

### 3f8dcf9c — M1: perf harness — synthetic 100k library + budget runner against the real chorusd binary

- Author: alneb
- Date: 2026-12-08

 Cargo.lock                      |  45 ++++
 crates/chorus-perf/Cargo.toml   |  30 +++
 crates/chorus-perf/src/main.rs  | 509 ++++++++++++++++++++++++++++++++++++++++
 crates/chorus-perf/src/synth.rs | 257 ++++++++++++++++++++
 docs/INDEX.md                   |   2 +
 docs/design/PERF.md             | 115 +++++++++
 docs/scripts/perf.sh            |  16 ++
 7 files changed, 974 insertions(+)

### bf9b287b — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 63 ++++++++++++++++++++++++++++++++++++++++++++++++++++-----
 1 file changed, 58 insertions(+), 5 deletions(-)

### 72aa3a40 — M1: OpenAPI 3.1 for the native API + generated TypeScript client with branded ids

- Author: alneb
- Date: 2026-12-08

 Cargo.lock                            |   46 +
 Cargo.toml                            |    4 +-
 crates/chorus-api/Cargo.toml          |    6 +-
 crates/chorus-api/src/lib.rs          |  116 +-
 crates/chorus-api/src/library.rs      |  169 ++-
 crates/chorus-api/src/openapi.rs      |   73 +
 crates/chorus-api/src/queue.rs        |   45 +-
 crates/chorus-api/src/sync.rs         |   52 +-
 crates/chorus-api/tests/library.rs    |    6 +
 crates/chorus-api/tests/openapi.rs    |  122 ++
 crates/chorus-domain/Cargo.toml       |    5 +
 crates/chorus-domain/src/change.rs    |   36 +-
 crates/chorus-domain/src/entity.rs    |   13 +
 crates/chorus-domain/src/id.rs        |   17 +
 crates/chorus-domain/src/lib.rs       |    3 +
 crates/chorus-domain/src/openapi.rs   |   67 +
 crates/chorus-domain/src/queue.rs     |   14 +-
 crates/chorus-domain/src/time.rs      |    1 +
 crates/chorus-services/Cargo.toml     |    3 +
 crates/chorus-services/src/connect.rs |   64 +-
 docs/INDEX.md                         |    5 +-
 docs/api/openapi.json                 | 2548 +++++++++++++++++++++++++++++++++
 docs/design/API.md                    |    4 +-
 docs/design/CONNECT.md                |    4 +-
 docs/design/OPENAPI.md                |  111 ++
 docs/scripts/gate.sh                  |    4 +-
 web/eslint.config.js                  |    4 +-
 web/package-lock.json                 |  344 +++++
 web/package.json                      |   12 +-
 web/scripts/gen-api.mjs               |   67 +
 web/src/lib/api/client.ts             |   23 +
 web/src/lib/api/schema.ts             | 1312 +++++++++++++++++
 32 files changed, 5139 insertions(+), 161 deletions(-)

### 168a40e5 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 51 ++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 48 insertions(+), 3 deletions(-)

### 3c483299 — M1: Chorus Connect — versioned per-user queue (REST, 409 on stale) and live hub on the events socket

- Author: alneb
- Date: 2026-12-08

 ...b04c4f2e715c76b40dabbef31db169b072c6bfedb8.json |  38 ++
 ...2cdbe548fb9fb3d924f6d5cc0030446e5a3f8fa6d0.json |  12 +
 ...b7c3262c377110680d34270c2177057faa2ac08cd2.json |  26 ++
 ...49ce409dbfc086bb0fe15fe62695a44ef9024796d7.json |  26 ++
 ...f59a92239c8cddc6e84594794c328da5498900fc4b.json |  12 +
 Cargo.lock                                         |   2 +
 crates/chorus-api/Cargo.toml                       |   2 +-
 crates/chorus-api/src/lib.rs                       |   4 +
 crates/chorus-api/src/queue.rs                     | 104 +++++
 crates/chorus-api/src/sync.rs                      |  81 +++-
 crates/chorus-api/tests/auth.rs                    |   1 +
 crates/chorus-api/tests/connect.rs                 | 217 ++++++++++
 crates/chorus-api/tests/library.rs                 |   1 +
 crates/chorus-api/tests/sync.rs                    |  11 +-
 crates/chorus-domain/src/lib.rs                    |   2 +
 crates/chorus-domain/src/queue.rs                  | 341 +++++++++++++++
 crates/chorus-server/src/main.rs                   |   1 +
 crates/chorus-services/Cargo.toml                  |   2 +
 crates/chorus-services/src/connect.rs              | 467 +++++++++++++++++++++
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-store/migrations/0005_queue.sql      |  14 +
 crates/chorus-store/src/lib.rs                     |  38 +-
 crates/chorus-store/src/library.rs                 |  33 +-
 crates/chorus-store/src/queue.rs                   | 208 +++++++++
 docs/INDEX.md                                      |   1 +
 docs/design/CONNECT.md                             | 127 ++++++
 26 files changed, 1728 insertions(+), 44 deletions(-)

### 71abd4ad — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 38 +++++++++++++++++++++++++++++++++++---
 1 file changed, 35 insertions(+), 3 deletions(-)

### 31950a73 — M1: sync — /api/sync cursors over the change log, /api/events WebSocket push

- Author: alneb
- Date: 2026-12-08

 ...3980bde7d3fbdb19c139249e297503c29683995262.json |  28 +++
 ...fbbab4e5dc0526808d117824fa18d4cda0e3187914.json |  50 ++++
 ...2a19b4ec23d8afe0ecfa28b1f0ee3ee2f3643ac6b7.json |  21 ++
 Cargo.lock                                         |  46 +++-
 crates/chorus-api/Cargo.toml                       |   4 +-
 crates/chorus-api/src/lib.rs                       |  13 +-
 crates/chorus-api/src/sync.rs                      | 264 +++++++++++++++++++++
 crates/chorus-api/tests/sync.rs                    | 161 +++++++++++++
 crates/chorus-domain/src/change.rs                 |  35 ++-
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-store/src/sync.rs                    | 177 ++++++++++++++
 docs/INDEX.md                                      |   1 +
 docs/design/API.md                                 |   2 +-
 docs/design/SYNC.md                                | 115 +++++++++
 14 files changed, 910 insertions(+), 9 deletions(-)

### 4e2c348b — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 40 +++++++++++++++++++++++++++++++++++++---
 1 file changed, 37 insertions(+), 3 deletions(-)

### eac8e1be — M1: native library API with signed stream/cover URLs; shared playback; cold start fixed

- Author: alneb
- Date: 2026-12-08

 Cargo.lock                             |   7 +-
 crates/chorus-api/Cargo.toml           |   2 +
 crates/chorus-api/src/lib.rs           |  24 ++-
 crates/chorus-api/src/library.rs       | 338 +++++++++++++++++++++++++++++++++
 crates/chorus-api/tests/auth.rs        |  22 ++-
 crates/chorus-api/tests/library.rs     | 129 +++++++++++++
 crates/chorus-auth/src/lib.rs          |  99 +++++++---
 crates/chorus-server/src/main.rs       |  13 +-
 crates/chorus-services/Cargo.toml      |   9 +
 crates/chorus-services/src/lib.rs      |   1 +
 crates/chorus-services/src/playback.rs | 136 +++++++++++++
 crates/chorus-store/src/lib.rs         |  20 +-
 crates/chorus-subsonic/Cargo.toml      |   6 +-
 crates/chorus-subsonic/src/lib.rs      |  83 ++------
 docs/INDEX.md                          |   1 +
 docs/design/API.md                     |  65 +++++++
 16 files changed, 851 insertions(+), 104 deletions(-)

### 98a3bd92 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 30 +++++++++++++++++++++++++++---
 1 file changed, 27 insertions(+), 3 deletions(-)

### 75703cca — M1: Authelia gate modes (Remote-User only from a trusted proxy, never cross-site)

- Author: alneb
- Date: 2026-12-08

 crates/chorus-api/src/gate.rs    | 112 ++++++++++++++++++++++++++
 crates/chorus-api/src/lib.rs     |  49 ++++++++++--
 crates/chorus-api/tests/auth.rs  |  33 +++++++-
 crates/chorus-server/src/main.rs | 164 ++++++++++++++++++++++++++-------------
 docs/design/AUTH.md              |  19 ++++-
 5 files changed, 313 insertions(+), 64 deletions(-)

### 8bc42b74 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 49 ++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 46 insertions(+), 3 deletions(-)

### 644bba7b — M1: OIDC login, sessions, chorus-api with typed Authed<S> extractor

- Author: alneb
- Date: 2026-12-08

 ...b944138cfb9200c4c70f95849baac42a9793df2ab9.json |   12 +
 ...e323715c03afb1c915d36c27cd8c671f734f3dc049.json |   12 +
 ...5529b7e7d15783097184491700e39917005424b305.json |   12 +
 ...6cfbd95d3a3e601e2dfb550c409be1d1a3f5dc8d4c.json |   50 +
 ...eea900d22e00fbe0b4ccaa179b30394099bb99d11f.json |   12 +
 ...2be054de8c2e21170a8594a1f64fe20dec9a8e09c6.json |   12 +
 ...c3560ed3aebf719a489d4da8bfee3793f825e87c09.json |   74 ++
 ...a672315f19f3e3191fb0b685956aa9c7dcb24ccfa7.json |   12 +
 ...ea63ed88e1a758ad547248147103079a9dde375776.json |   21 +
 Cargo.lock                                         | 1364 +++++++++++++++++++-
 Cargo.toml                                         |    2 +
 crates/chorus-api/Cargo.toml                       |   14 +
 crates/chorus-api/src/lib.rs                       |  293 ++++-
 crates/chorus-api/tests/auth.rs                    |   76 ++
 crates/chorus-auth/Cargo.toml                      |    3 +
 crates/chorus-auth/src/lib.rs                      |   12 +
 crates/chorus-auth/src/oidc.rs                     |  340 +++++
 crates/chorus-server/Cargo.toml                    |    1 +
 crates/chorus-server/src/main.rs                   |   58 +-
 crates/chorus-store/migrations/0004_sessions.sql   |   17 +
 crates/chorus-store/src/auth.rs                    |  145 +++
 crates/chorus-store/src/lib.rs                     |    2 +-
 docs/INDEX.md                                      |    3 +-
 docs/design/AUTH.md                                |   38 +-
 docs/scripts/oidc-e2e.sh                           |   96 ++
 25 files changed, 2616 insertions(+), 65 deletions(-)

### f54aa172 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 57 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 54 insertions(+), 3 deletions(-)

### 245f7c90 — M1: device auth (hashed API keys, derived app passwords, signed URLs, scopes)

- Author: alneb
- Date: 2026-12-08

 ...39778c67fc276896bd34165f565eec30c833a91ce8.json |  26 ++
 ...381a402654efa53e7f57441d21c062115ab7500b91.json |  26 ++
 ...b23485860c43510a094dbd5bbe59ad59637f8656f5.json | 146 ++++++++++
 ...151a11170af85d55829422e889b4d02dab67d9fc24.json |  50 ++++
 ...3d45104d545a03c4951f5ac376458368cd523a3f43.json |  12 +
 ...8fa55935a565e2ab345cc61d76b8046cd76de4f45d.json |  26 ++
 ...0fda09e5cc36abb86551ffa9ad1434d32e99a11517.json | 146 ++++++++++
 ...0aa3914c8b318749b404f849edfd8e8680cd7be2b1.json | 146 ++++++++++
 ...91c4fe073299bc121d3db94a07ee7496d83cd9629d.json | 146 ++++++++++
 ...1261fbb64b2f2636be24e852704335b59785cc72a1.json |  12 +
 Cargo.lock                                         |  18 +-
 Cargo.toml                                         |   4 +
 crates/chorus-auth/Cargo.toml                      |  14 +
 crates/chorus-auth/src/lib.rs                      | 319 ++++++++++++++++++++-
 crates/chorus-domain/src/device.rs                 |  36 +++
 crates/chorus-domain/src/lib.rs                    |   1 +
 crates/chorus-domain/src/scope.rs                  |  39 ++-
 crates/chorus-domain/src/wire.rs                   |   2 +-
 crates/chorus-server/Cargo.toml                    |   1 +
 crates/chorus-server/src/main.rs                   | 183 +++++++++---
 crates/chorus-store/migrations/0003_auth.sql       |  44 +++
 crates/chorus-store/src/auth.rs                    | 267 +++++++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +
 crates/chorus-subsonic/Cargo.toml                  |   3 +-
 crates/chorus-subsonic/src/auth.rs                 | 129 ---------
 crates/chorus-subsonic/src/lib.rs                  |  83 ++++--
 crates/chorus-subsonic/src/response.rs             |   2 +
 crates/chorus-subsonic/tests/http.rs               |  58 ++--
 docs/INDEX.md                                      |   1 +
 docs/design/AUTH.md                                |  66 +++++
 docs/design/SUBSONIC.md                            |  17 +-
 31 files changed, 1783 insertions(+), 242 deletions(-)

### 7d3db396 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 38 +++++++++++++++++++++++++++++++++++---
 1 file changed, 35 insertions(+), 3 deletions(-)

### 29e75641 — M1: stream transcoding with a disk cache (Opus/MP3, maxBitRate, format, timeOffset)

- Author: alneb
- Date: 2026-12-08

 ...e108fb6210152744dbe0c39a44a7b57aac4fd3ab6.json} |  30 +-
 Cargo.lock                                         |   3 +
 Cargo.toml                                         |   3 +-
 crates/chorus-domain/src/wire.rs                   |  17 +-
 crates/chorus-server/src/main.rs                   |  29 +-
 crates/chorus-services/Cargo.toml                  |   1 +
 crates/chorus-services/src/lib.rs                  |   1 +
 crates/chorus-services/src/transcode.rs            | 375 +++++++++++++++++++++
 crates/chorus-store/src/browse.rs                  |  13 +-
 crates/chorus-subsonic/Cargo.toml                  |   2 +
 crates/chorus-subsonic/src/lib.rs                  |  60 +++-
 crates/chorus-subsonic/src/payload.rs              |   5 +-
 crates/chorus-subsonic/tests/http.rs               |   4 +-
 docs/design/SUBSONIC.md                            |  25 +-
 14 files changed, 540 insertions(+), 28 deletions(-)

### e97fb1be — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 39 ++++++++++++++++++++++++++++++++++++---
 1 file changed, 36 insertions(+), 3 deletions(-)

### f529103d — M1: FTS5 search (accents ignored, prefix-as-you-type, trigger-maintained)

- Author: alneb
- Date: 2026-12-08

 ...f70d6c79b870cb8a3dc4e9d9b018e45cd154b8f61.json} |  6 +-
 ...76f5f1d974569dd103ee12e3f465bab4dcfa83b510.json | 12 +++
 ...98f203dc3e77026b082438b313ac7fd1d1fe811bb.json} |  4 +-
 ...1b6c2d8e0c36a685d2ff9e171d374d1c1516fd5fe.json} |  6 +-
 Cargo.lock                                         |  1 +
 crates/chorus-store/migrations/0002_search.sql     | 79 ++++++++++++++++++
 crates/chorus-store/src/browse.rs                  | 95 +++++++++++++++++++---
 crates/chorus-store/src/library.rs                 | 23 ++++++
 crates/chorus-subsonic/Cargo.toml                  |  1 +
 crates/chorus-subsonic/src/lib.rs                  | 35 +++-----
 crates/chorus-subsonic/src/payload.rs              | 11 +--
 docs/design/STORE.md                               | 11 ++-
 docs/design/SUBSONIC.md                            | 11 ++-
 13 files changed, 243 insertions(+), 52 deletions(-)

### aaff5121 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 38 +++++++++++++++++++++++++++++++++++---
 1 file changed, 35 insertions(+), 3 deletions(-)

### f4c79fe9 — M1: OpenSubsonic first cut (chorusd serve)

- Author: alneb
- Date: 2026-12-08

 Cargo.lock                             | 310 +++++++++++++++++++++++++++++++++
 Cargo.toml                             |   8 +-
 crates/chorus-server/Cargo.toml        |   3 +
 crates/chorus-server/src/main.rs       |  74 +++++++-
 crates/chorus-subsonic/Cargo.toml      |  16 ++
 crates/chorus-subsonic/src/auth.rs     | 129 ++++++++++++++
 crates/chorus-subsonic/src/ids.rs      |  52 ++++++
 crates/chorus-subsonic/src/lib.rs      | 307 +++++++++++++++++++++++++++++++-
 crates/chorus-subsonic/src/payload.rs  | 260 +++++++++++++++++++++++++++
 crates/chorus-subsonic/src/response.rs | 228 ++++++++++++++++++++++++
 crates/chorus-subsonic/tests/http.rs   | 122 +++++++++++++
 docs/INDEX.md                          |   1 +
 docs/design/SUBSONIC.md                |  58 ++++++
 13 files changed, 1561 insertions(+), 7 deletions(-)

### f19477cf — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 34 +++++++++++++++++++++++++++++++---
 1 file changed, 31 insertions(+), 3 deletions(-)

### 44e2a88c — M1: browse read models (artists, albums, tracks, search, best file, cover folder)

- Author: alneb
- Date: 2026-12-08

 ...864d6e30b275d92d0d45d1cbce4c30ac52c6b58c6c.json |  95 +++++
 ...369ea80313af40dbb547290d39cc8e91ef07002478.json |  95 +++++
 ...a2e4c9ccfe4aceae8af76427cb5abdfe5d51090948.json |  83 +++++
 ...79bde45dcf4ccf74cefd27562e9c88d819ccd7a350.json |  50 +++
 ...1bd297acea56a4d7cb1562b1c3bc3d75f5a384aa2f.json |  45 +++
 ...e069553714a14981e5bc6bb31a01fec83849b15c1c.json | 177 +++++++++
 ...a85dffbfab351e7e5970f9c3a3bd7658516a83ae3c.json |  33 ++
 ...3fe91489d8c73f47034d30f7dd0db19ea9643b3c1d.json |  26 ++
 crates/chorus-store/src/browse.rs                  | 400 +++++++++++++++++++++
 crates/chorus-store/src/lib.rs                     |   2 +
 10 files changed, 1006 insertions(+)

### 53baff41 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 29 ++++++++++++++++++++++++-----
 1 file changed, 24 insertions(+), 5 deletions(-)

### ebd37ced — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 84 ++++++++++++++++++++++++++++++++++++++++++++++++++++++---
 1 file changed, 81 insertions(+), 3 deletions(-)

### 39634329 — M1: store + scanner

- Author: alneb
- Date: 2026-12-08

 .cargo/config.toml                                 |    3 +
 ...7b982ca998c049805f728ffd35102de835d0f556da.json |   12 +
 ...a4e60972b42b2e1c6454b3ebe519006a90e9240b97.json |   26 +
 ...32c5619bec45534561967af9f0b16ad2e884217a34.json |   12 +
 ...dc3267f62b963fe3a5c07446373164cdec850c9e8c.json |   33 +
 ...f3d03451b0fafcd9404d132949e9ba07b5998a8ce4.json |   21 +
 ...28f6f957035a3b23d2495423937a5948e3dd0374f4.json |   21 +
 ...220f1b8256dbfc489ff7f25c9b64cd3c26cca58a93.json |   12 +
 ...e0316e888a2d2f71fba96e1489b34dd74b7916e2aa.json |   12 +
 ...f0a2d860010d142e541bb73468b3af78c82e62ef16.json |   26 +
 ...caaee130926c9cb66507c2a34277ead34b3e5db5ee.json |   12 +
 ...9919d77c8db39e1ff52d99a8237905474923979e8d.json |   12 +
 ...8f009fab44d4e75e569efbe739d6ff4ba596241f29.json |   12 +
 ...6a77c0ebc21d8b69301bff7696c5e28dff66485870.json |   26 +
 ...9cd9d3147da4781738b9518f995c0a2976b1b88631.json |   26 +
 ...9ca7428a6dfcf18a873057e05dd681456b5d586f54.json |   12 +
 ...d1949cd53b79a36d547f8979477fedfb90ee5d4fc8.json |   26 +
 ...788c87a170c3506f3ec203b28beacede6ccf121744.json |   26 +
 ...b5c2bb094a29784f620d794c61041ce3231524ddbc.json |   26 +
 ...4ab1b2880e778bae4016af906ecbdf1f94f81f063d.json |   26 +
 ...401506631c477b294f3e978469b214c301ed9cf03e.json |   26 +
 ...3f58079e9c05776ee73ed88d587a6eaf7fb8f88c9e.json |   12 +
 ...cd23d1bf7e9a83ea13799f47358cb9b90d8671dde9.json |   26 +
 ...ac1e1fd41ace90ed7b7d9d3faae547a0b62054275b.json |   26 +
 ...7b2427713b970b538149c36f92d5d30f720482b8e6.json |   26 +
 ...709d019bcce3bd7f2b9153a58fed0a22b091ebbcf7.json |   12 +
 ...a4467a2f1cd16f4adb20509684d4c34d2932367692.json |   12 +
 ...ef950231f00d27947f5bc1f088bd7e5285412260c0.json |   50 +
 ...49a085e423496ae060dd0aa98b4b1ffcd1916ede27.json |   42 +
 ...3a2d463b2bb785223e6202204263df8f44d900b8a0.json |   12 +
 ...368face5515cb65d64624500f9d42cc6469b8e4d68.json |   50 +
 ...f5a92d0efcc1ef17e72920ecf4808eeafefb1a2a4b.json |   26 +
 ...7d124806cfc18dbf72d8c9e0028dce037e9ed0e84f.json |   26 +
 ...55568104aa72f9b4791c9d8450b31158f5cfda7d19.json |   12 +
 ...a7ecf36dab5d9b20dfdd233d9de6ef44007794e4fb.json |   26 +
 Cargo.lock                                         | 1798 ++++++++++++++++++--
 Cargo.toml                                         |   13 +-
 crates/chorus-domain/src/audio.rs                  |   32 +-
 crates/chorus-domain/src/credit.rs                 |   30 +-
 crates/chorus-domain/src/lib.rs                    |    2 +
 crates/chorus-domain/src/path.rs                   |   34 +-
 crates/chorus-domain/src/wire.rs                   |   92 +
 crates/chorus-server/Cargo.toml                    |    8 +
 crates/chorus-server/src/main.rs                   |   65 +-
 crates/chorus-services/Cargo.toml                  |   11 +
 crates/chorus-services/src/lib.rs                  |    2 +
 crates/chorus-services/src/scanner.rs              |  507 ++++++
 crates/chorus-store/Cargo.toml                     |   10 +
 crates/chorus-store/migrations/0001_library.sql    |  174 ++
 crates/chorus-store/src/lib.rs                     |  151 +-
 crates/chorus-store/src/library.rs                 |  664 ++++++++
 crates/chorus-store/src/scan.rs                    |  166 ++
 crates/chorus-store/src/write.rs                   |  130 ++
 docs/ARCHITECTURE.md                               |    8 +-
 docs/INDEX.md                                      |    5 +-
 .../0008-single-writer-pool-and-offline-sqlx.md    |   20 +
 docs/design/STORE.md                               |  110 ++
 docs/scripts/gate.sh                               |    2 +
 docs/scripts/sqlx-prepare.sh                       |   23 +
 59 files changed, 4598 insertions(+), 225 deletions(-)

### 5f49854e — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 29 ++++++++++++++++++++++++++---
 1 file changed, 26 insertions(+), 3 deletions(-)

### 352f71c2 — M0 complete: owner's design decisions recorded (server-side album colour, Inter only, ambient on Now Playing + album, 4 presets)

- Author: alneb
- Date: 2026-12-08

 docs/design/DESIGN-UI.md | 14 +++++++++-----
 1 file changed, 9 insertions(+), 5 deletions(-)

### e140d474 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 40 ++++++++++++++++++++++++++++++++++++----
 1 file changed, 36 insertions(+), 4 deletions(-)

### 5b5bb616 — M0: deploy survey, design study (DESIGN-UI + research 06), strict web skeleton in the gate

- Author: alneb
- Date: 2026-12-08

 docs/INDEX.md              |    6 +
 docs/design/DESIGN-UI.md   |  127 ++
 docs/research/06-design.md |   59 +
 web/eslint.config.js       |   39 +
 web/index.html             |   12 +
 web/package-lock.json      | 2760 ++++++++++++++++++++++++++++++++++++++++++++
 web/package.json           |   26 +
 web/src/App.svelte         |   15 +
 web/src/lib/tier.ts        |   22 +
 web/src/main.ts            |    8 +
 web/svelte.config.js       |    2 +
 web/tsconfig.json          |   31 +
 web/vite.config.ts         |   10 +
 13 files changed, 3117 insertions(+)

### 62a42e54 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 111 ++++++++++++++++++++++++++++++++++++++++++++++++++++++++
 1 file changed, 111 insertions(+)

### 1cbbd17b — M0: chorus foundations: workspace, chorus-domain types, gate, merged plan, research, ADRs

- Author: alneb
- Date: 2026-12-08

 .gitignore                                         |  18 +
 Cargo.lock                                         | 680 +++++++++++++++++++++
 Cargo.toml                                         |  42 ++
 LICENSE                                            | 662 ++++++++++++++++++++
 README.md                                          |  21 +
 clippy.toml                                        |   2 +
 crates/chorus-api/Cargo.toml                       |  12 +
 crates/chorus-api/src/lib.rs                       |   5 +
 crates/chorus-auth/Cargo.toml                      |  12 +
 crates/chorus-auth/src/lib.rs                      |   6 +
 crates/chorus-client-core/Cargo.toml               |  12 +
 crates/chorus-client-core/src/lib.rs               |   7 +
 crates/chorus-domain/Cargo.toml                    |  22 +
 crates/chorus-domain/src/asset.rs                  | 101 +++
 crates/chorus-domain/src/audio.rs                  |  90 +++
 crates/chorus-domain/src/change.rs                 | 130 ++++
 crates/chorus-domain/src/credit.rs                 | 179 ++++++
 crates/chorus-domain/src/entity.rs                 |  44 ++
 crates/chorus-domain/src/id.rs                     | 266 ++++++++
 crates/chorus-domain/src/lib.rs                    |  39 ++
 crates/chorus-domain/src/listen.rs                 | 218 +++++++
 crates/chorus-domain/src/name.rs                   | 193 ++++++
 crates/chorus-domain/src/path.rs                   | 176 ++++++
 crates/chorus-domain/src/pipeline.rs               |  84 +++
 crates/chorus-domain/src/provider.rs               | 108 ++++
 crates/chorus-domain/src/retry.rs                  |  72 +++
 crates/chorus-domain/src/scope.rs                  |  70 +++
 crates/chorus-domain/src/secret.rs                 |  49 ++
 crates/chorus-domain/src/time.rs                   |  42 ++
 crates/chorus-domain/src/why.rs                    | 127 ++++
 crates/chorus-jobs/Cargo.toml                      |  12 +
 crates/chorus-jobs/src/lib.rs                      |   5 +
 crates/chorus-lb/Cargo.toml                        |  12 +
 crates/chorus-lb/src/lib.rs                        |   5 +
 crates/chorus-providers/Cargo.toml                 |  12 +
 crates/chorus-providers/src/lib.rs                 |   6 +
 crates/chorus-server/Cargo.toml                    |  16 +
 crates/chorus-server/src/main.rs                   |   6 +
 crates/chorus-services/Cargo.toml                  |  12 +
 crates/chorus-services/src/lib.rs                  |   6 +
 crates/chorus-store/Cargo.toml                     |  12 +
 crates/chorus-store/src/lib.rs                     |   6 +
 crates/chorus-subsonic/Cargo.toml                  |  12 +
 crates/chorus-subsonic/src/lib.rs                  |   5 +
 crates/chorus-tui/Cargo.toml                       |  16 +
 crates/chorus-tui/src/main.rs                      |   6 +
 docs/ARCHITECTURE.md                               |  95 +++
 docs/CREDITS.md                                    |  43 ++
 docs/INDEX.md                                      |  38 ++
 docs/PLAN.md                                       | 506 +++++++++++++++
 docs/adr/0001-modular-monolith-sqlite.md           |  12 +
 docs/adr/0002-binary-names.md                      |   8 +
 docs/adr/0003-domain-types.md                      |  13 +
 docs/adr/0004-tier-is-derived.md                   |   9 +
 docs/adr/0005-scrobble-hub.md                      |  11 +
 docs/adr/0006-auth-oidc-gate.md                    |   9 +
 docs/adr/0007-client-core.md                       |  13 +
 docs/design/plan-history/plan-v1-2026-12-08.md     | 150 +++++
 docs/design/plan-history/plan-v4-2026-12-08.md     | 417 +++++++++++++
 docs/research/00-existing-systems.md               |  54 ++
 docs/research/01-clients-and-frameworks.md         |  79 +++
 .../research/02-servers-scrobblers-recommenders.md |  88 +++
 docs/research/03-metadata-acquisition-cd.md        |  78 +++
 ...le-projects-alistral-maloja-listendeck-koito.md |  70 +++
 docs/research/05-oidc-authelia-gate.md             |  79 +++
 docs/scripts/gate.sh                               |  37 ++
 docs/scripts/update-history.sh                     |  48 ++
 rustfmt.toml                                       |   2 +
 68 files changed, 5497 insertions(+)

## Working tree status at generation time

```
## work/round-2
 M docs/HISTORY.md
```
