# Audit: everything the owner asked for, decided or reported

The owner, 2026-12-11: "we need to make sure we will not forget any of this, and that we have not
forgotten anything, check past session summaries". This audit walks every owner message of
sessions 001–012 and checks each request, decision, complaint and question against the code,
the design docs, [GAPS.md](GAPS.md) and [ROADMAP.md](ROADMAP.md).

**Sources, in this order:** the curated session logs (001–012); then the ground truth, the
owner's own messages in the raw transcripts (242 messages and question answers, extracted by a
script that keeps only owner-typed text and the answers to question rounds, never tool output);
then every design doc's open-question and "not built" lists, compared with the answers.

**Classes:**
- **DONE**: built, or answered and the answer is in the docs (cited).
- **TRACKED**: not done, but it has a gap id or a roadmap step.
- **ANSWERED-NOT-WRITTEN-BACK**: the owner answered, but a design doc still showed the question
  open (or the answer in the wrong place).
- **FORGOTTEN**: nowhere in the public docs or the registry (now registered: the new id is given).

## Counts
Counted over the full table's rows (the FORGOTTEN list below groups them by what was registered).

| Class | Rows |
|---|---:|
| DONE | 100 |
| TRACKED | 45 |
| ANSWERED-NOT-WRITTEN-BACK | 6 |
| FORGOTTEN (now registered) | 16 |
| **all** | 167 |

Plus today's decisions (2026-12-11), registered as G-110–G-125, G-142 and G-143, and the new order
in the roadmap of that day (now [design/plan-history/roadmap-2026-12-09-to-12-11.md](design/plan-history/roadmap-2026-12-09-to-12-11.md); superseded by ROADMAP.md v6). Rows marked 013 are the owner's answers given during
this audit (2026-12-11).

## FORGOTTEN (now registered)
| # | What the owner asked | Since | New id |
|---|---|---|---|
| 1 | Spotify import: rows of tracks not in the library count from 30 s; the listen rule once linked. Answered "≥ 30 s counts"; the importer keeps every row of 15 s or more and nothing reads the played time | session 005 | G-137 |
| 2 | Maloja's `"Main • Feature"` split at import (owner delegated: "decide"); the importer keeps the raw names | session 005 | G-138 |
| 3 | Strong (MBID/ISRC) listen links shared between users ("share strong links"); `listen_link` is per user | session 005 | G-139 |
| 4 | The web player registers a device per browser on its first play | session 005 | G-140 |
| 5 | The tagger, "at least as good as Picard, hopefully better": multi-source consensus, automatic when confident, undo and history, one consistency policy; cover, ReplayGain 2, lyrics into files, rename by template | session 005 | G-134 |
| 6 | Identifying tagless songs from the audio ("open versions of Shazam": AcoustID, Panako/Olaf, SongRec) | session 005 | G-134 |
| 7 | The library reorganisation ("eventually we will recreate the dir structure") and the old-copy cleanup suggestion in settings | sessions 005, 009 | G-135 |
| 8 | Video playback of the Blu-ray concerts (only a ROADMAP line, no id) | session 005 | G-141 |
| 9 | Client binaries in GitHub releases ("when we have [clients], release [them] in a release"); Windows/macOS CI jobs and an ARM image, all "later, with the clients" | session 009 | G-136 |
| 10 | TUI: the review inbox and the journal (A6 moved the inbox view "to phase C", where no step listed it) | sessions 006, 010 | G-132 |
| 11 | TUI: editing ("still will need to be done eventually") | session 010 | G-133 |
| 12 | Build times and sizes: one test binary per crate, `target/` per worktree, automatic pruning, two builds at once, "there must be something more general"; after the lyrics and sync branches merge | session 012 | G-128 |
| 13 | The web import page shows the "deleted before" count ("sure") | session 012 | G-131 |
| 14 | Playlist ownership transfer (imported playlists belong to the admin, "and then he can change ownership"): in progress on a branch, no id until now | session 012 | G-129 |
| 15 | `--read-only-library` locks the mode ("Flag locks it"): in progress on a branch, no id until now | session 012 | G-130 |

## ANSWERED-NOT-WRITTEN-BACK
| # | Where | The owner's answer | Fixed? |
|---|---|---|---|
| 1 | MIRROR.md questions 1–3 | Answered the evening before session 008 (also mirror recent listens; lists first, details on Wi-Fi; local full-text), which then built the defaults "because the owner was asleep". Shown the conflict, the owner **confirmed the defaults** on 2026-12-11 | **Fixed**: written back as the confirmed defaults; G-126 and G-127 registered and closed as not needed |
| 2 | SCROBBLES.md questions 1 and 2 | Listen pages private on chorus; `submission=false` stays now-playing only. The answers had been written onto the wrong numbered lists (the model's `PlayEvent`/`Listens` items and the MusicBrainz step's "search", which were struck through as if closed) | **Fixed**: the three lines restored to their original text, answers moved to the questions |
| 3 | API-LIBRARY-MODEL.md questions 1–3 | Keep the flat library routes (session 008); lossless-first copy pick (session 007); the survivor's uuid in the 308 body (session 007) | **Fixed** |
| 4 | SCHEMA-AUDIT.md questions 1–10 | Answered in session 009 (only the status line said so) | **Fixed**: the answers listed under the questions |
| 5 | SINKS-IMPORTS.md question 3 / SCROBBLES.md question 10 | Answered and marked so, but never built and without an id | **Fixed**: G-138, G-137 |
| 6 | SCROBBLES.md questions 5 and 6 | Answered, unbuilt, without an id | **Fixed**: G-140, G-139 |

## Owner questions never answered (with recommended defaults)
| Question | Where | Recommended default |
|---|---|---|
| Use the Anna's Archive / Kaggle scrape of Spotify's metadata? | ROADMAP §The Spotify metadata scrape | Training pairs only, optional and user-fetched, decided at phase E |
| Phase B: which providers' ToS and fragility are acceptable; the stream cache size | ROADMAP §Decisions still open | All three behind isolated adapters (one breaking breaks nothing else); a 20 GB cap, liked and playlisted songs pinned |
| The perf budgets | PERF.md, G-088 | Accept PERF.md's proposals |
| Split one artist into two same-name artists now? ("I am not sure") | G-021 | Wait for MusicBrainz ids (M4) |
| Import progress that survives a restart | API-ADMIN.md question 4, G-002 | In memory until a screen needs it |
| The last scan's identify summary kept across restarts | API-CURATION.md question 3, G-003 | No, until a screen wants it |
| LB tokens and Last.fm session keys sealed in the database (chosen) | SCROBBLES.md question 7 | Keep (built) |
| An alert when a scrobble account needs new credentials | SCROBBLES.md question 8, G-033 | Yes, with the in-app alerts |
| Which user settings beyond "show hidden songs" sync between devices | API-PER-USER.md question 2 | Playback quality and exclusions sync; theme and layout per device |
| Internet radio and podcasts (in today's vanilla list with "?") | G-123, G-124 | Out of scope: the owner said "no radio stations" (session 005) and "music only, forever" (session 008) |
| The local LLM benchmark on the home server; the AcoustID key | ROADMAP §Phase E | Asked when phase E starts |
| Snapshot routes for the mirror ("I guess I am not sure") | MIRROR.md | Closed: built and measured (session 012 first-sync work) |

## The full table
Sessions as numbered in the private session logs; quotes are the owner's words, shortened.

| Session | The owner | Class | Where |
|---|---|---|---|
| 001 | "just chorus for everything" | DONE | PLAN.md |
| 001 | "can you make typescript more strict than atlas" | DONE | `web/tsconfig.json` |
| 001 | "ladybird … might it be a good alternative to webkit?" | DONE | PLAN.md §7, research/01 |
| 001 | "forking some open source project that has already done most of the UI", a better Android framework | TRACKED | PLAN.md §7 (Subtracks fork), M11 |
| 001 | Reuse self-hosted ListenBrainz-like code; look at Alistral, Maloja, listendeck, Koito | DONE | research/02, research/04, CREDITS.md |
| 001 | Spotify metadata, MusicBrainz, YouTube Music, Last.fm, Bandcamp, SoundCloud, slskd, "everything" | TRACKED | PLAN.md §9, ROADMAP B and E |
| 001 | "cd playback, metadata scrobbling" | TRACKED | M13 |
| 001 | OIDC working with Authelia as an HTTPS gate | DONE | AUTH.md; the Authelia test G-008 |
| 001 | No Spotify Premium; yt-dlp with QuickJS; no PO tokens | DONE | PLAN.md constraints |
| 001 | Hub + raw play events; chorus-managed offline; stream everything new; just me, multi-user ready | DONE | SCROBBLES.md; offline G-012; discovery phase B |
| 001 | Radio "mostly familiar, a dial"; alerts in the apps; full stats + Wrapped; capture "stream now, own on like" | TRACKED | G-036, G-033, G-086, M7 |
| 001 | Album colour on the server, Inter only, ambient field, the four layout presets | TRACKED | DESIGN-UI.md, M6 |
| 001 | OpenSubsonic first; strictly read-only in M1 | DONE | SUBSONIC.md |
| 001 | "can't the app passwords be kept hashed as well?" | DONE | AUTH.md (derived app passwords) |
| 001 | Local test IdP now, Authelia later | TRACKED | G-008 |
| 002 | One queue per user; "1, like spotify right?" | DONE | CONNECT.md |
| 002 | "accurate importance based search fast … a very general model" | DONE | SEARCH.md |
| 002 | "is our database engine optimal? are we optimizing the binary?" | DONE | ADR 0008, fat LTO, x86-64-v3 |
| 003 | "why is sqlx slower than rusqlite? … trick sqlx" | DONE | ADR 0008 |
| 003 | "a bit more of ram is a worthy sacrifice for speed"; "do we save the index to drive" | DONE | PERF.md, SEARCH.md |
| 004 | TUI login: "both, and authelia is not mandatory … a normal login"; keep device keys | DONE | AUTH.md |
| 004 | The four deployment modes; "everything protected by authelia" with the gate on | DONE | AUTH.md |
| 004 | Third-party apps through trusted networks and the shared bypass key | DONE | AUTH.md |
| 004 | Bare functional web UI for now | DONE | ROADMAP D |
| 004 | M5 designed from scratch; swap M6 and M7 | DONE | PLAN.md §10, ROADMAP |
| 004 | Reuse open source; know prior art first; licences; previous projects | DONE | the standing rules, CREDITS.md |
| 004 | "opus is super important" | DONE | CLIENT-CORE.md (libopus) |
| 004 | "clean up space" | DONE | the build cap script |
| 005 | TUI day one: library + queue + MPRIS, cover + accent, synced lyrics, the visualiser | TRACKED | built except the visualiser (G-064); lyrics on a branch (C2) |
| 005 | tuna's keys; TOML config; `d` = devices | DONE | TUI.md |
| 005 | Acquisition moves to the server | TRACKED | G-035, M5/M7/M8 |
| 005 | Offline queue edits: replay my edits | DONE | `queue_sync`; persisted intents G-009 |
| 005 | `chorus-wire` crate | DONE | CLIENT-CORE.md |
| 005 | "full everywhere … I cannot explore if only pins" | DONE | MIRROR.md |
| 005 | Load the queue paused at start | DONE | TUI.md |
| 005 | MusicBrainz lookups on by default | DONE | G-054 |
| 005 | "server settings should be in a file … we can have both" | TRACKED | G-013 |
| 005 | Per-import forwarding opt-in | TRACKED | G-080 |
| 005 | Hate → `track.unlove`; tombstones for deleted listens | DONE | SCROBBLES.md, G-049 |
| 005 | Love by MSID, "we will need to test this well" | DONE | G-051 |
| 005 | Stars survive rescans; "how do [we] make IDs … is there a global standard?" | DONE | G-052 (hidden, never deleted); public uuids + MBIDs |
| 005 | Ratings 5 → love, 1 → hate | DONE | G-053 |
| 005 | A bad installation key pauses Last.fm server-wide | TRACKED | G-055 |
| 005 | "I'll create it later" (the Last.fm key) | TRACKED | G-087 |
| 005 | Listens past Last.fm's window: just mark failed | DONE | SINKS-IMPORTS.md |
| 005 | `submission=false`: now-playing only | ANSWERED-NOT-WRITTEN-BACK | SCROBBLES.md question 2 (fixed) |
| 005 | Listen pages private on chorus; "our scrobbles will have an UI as well right?" | ANSWERED-NOT-WRITTEN-BACK | SCROBBLES.md question 1 (fixed); the UI G-086 |
| 005 | Spotify rows of non-library tracks: ≥ 30 s counts | FORGOTTEN | G-137 |
| 005 | Maloja: "decide" (split at import) | FORGOTTEN | G-138 |
| 005 | Removing a sink account drops its queue | DONE | REFACTOR-scrobble-accounts.md |
| 005 | "I will not be using the command line" | DONE | the standing rule (every action has a UI) |
| 005 | A device per browser | FORGOTTEN | G-140 |
| 005 | Mostly me; share strong links | FORGOTTEN | G-139 |
| 005 | MBID upgrade + normalised-title index, tested on real data | TRACKED | G-084, G-083 |
| 005 | A match for a song not owned feeds LB loves and a want list | TRACKED | G-082 |
| 005 | Tune the thresholds on my data | TRACKED | G-081 |
| 005 | libopus compiled in; "the readme of symphonia … an opus crate" | DONE | research/07 §5 |
| 005 | Konsole / foot, sixel | DONE | TUI.md §Cover art |
| 005 | Lyrics: tags and `.lrc`, LRCLIB, Musixmatch/Genius | TRACKED | lyrics branch (C2); Musixmatch/Genius on that branch's gap list |
| 005 | "the most important i guess is the phone"; keep the plan; no deploy yet | DONE | ROADMAP |
| 005 | A metadata writer "at least as good, and hopefully better" than Picard; the four pains; extras | FORGOTTEN | G-134 |
| 005 | Files are the source of truth unless the DB knows more; "open versions of shazam" | FORGOTTEN | G-134 |
| 005 | Remasters merged, live separate; family stats with a toggle; auto merge when sure | DONE | IDENTITY.md; families G-018 |
| 005 | "live edit re-recordings still show up as grouped right?" | TRACKED | G-019 |
| 005 | Old copies: a cleanup suggestion hidden in settings; the chaotic folders | FORGOTTEN | G-135 |
| 005 | "we need to fix the base"; discovery in every client; playlists as files | DONE | phase A; discovery phase B, C4, D1 |
| 005 | Order: base → discovery → TUI → web; wait for our own phone app; M3U8 + XSPF; cache everything played | TRACKED | ROADMAP; B4 |
| 005 | "the unreadable may be very long names or weird characters" | DONE | investigated in session 005 (folder permissions) |
| 005 | Evaluate symphonia-opus, then libopus only | DONE | research/07 §5b |
| 005 | Fold every migration into one `0001` | DONE | STORE.md |
| 005 | Music only + music videos as links + Blu-ray concerts linked to albums | DONE | REFACTOR-base-schema.md |
| 005 | Concert video playback "only for the very end" | FORGOTTEN | G-141 |
| 005 | Segments | TRACKED | schema built; CUE parsing G-060 |
| 005 | Full credits; keep every tag "in a good structured way" | DONE | A2, A3 |
| 005 | Printed names; romanised search and sort; every tag version ever seen | PARTLY: readings shown and searched since session 018; sorting by a generated reading and the TUI hint are not built | A1–A3, session 018 |
| 005 | Tag writes automatic when sure; on Originals only if "the certainty calculator is accurate" | TRACKED | ROADMAP E3, G-134 |
| 005 | Hidden songs with a settings button; never in Subsonic apps | DONE | the user setting, SUBSONIC.md |
| 005 | 5 stars on songs, albums, artists; genres from every source + one taxonomy | DONE | ratings; genres G-057 |
| 005 | `Playlists/` with nested folders; OSTs under the composer; per-user exclude from shuffle/radio; several lyrics | DONE | A5, schema; exclusions used by G-015 and M9 |
| 005 | Covers linked, not grouped; a quiet review inbox | TRACKED | G-019; web inbox (D), TUI inbox G-132 |
| 005 | "1 and 2 is the most important so that it feels like spotify, but stats are very important" | DONE | REFACTOR-base-schema.md (trade-off order) |
| 005 | Streamed songs in playlists and stats | TRACKED | phase B3 |
| 005 | "could you train a small AI to improve the organizer?"; survey the N100 | TRACKED | research/10 (done), ROADMAP E |
| 005 | Keep A → E; deploy after C; a minimal phone client earlier | TRACKED | ROADMAP D1, C5 |
| 005 | The Spotify metadata scrape: "a legal gray area", Kaggle "on the fly", non-commercial is fine | TRACKED | ROADMAP §The Spotify metadata scrape (not decided) |
| 006 | Editions grouped by edition words; remasters merged when strict; "Auto only with a remaster word"; narrow rule; inherit + review | DONE | A3, STORE.md |
| 006 | "add more api's so that everything is properly available, and with the right permissions" | DONE | API-SURFACE.md, A6 |
| 006 | Admins curate, grantable | DONE | API-CURATION.md |
| 006 | Shared playlists, "with public … for the far future" | DONE | members built; public links G-031 |
| 006 | Deleting an imported playlist leaves a tombstone; "make sure [Jellyfin] recognizes the playlists" | DONE | research/12, A5 |
| 006 | "I want to leave spotify behind" | DONE | no push-to-Spotify |
| 006 | "normalize the whole library … sync in the clients that downloads own tracks" | TRACKED | G-012, G-135 |
| 006 | The players used (VLC, mpv, foobar2000, Strawberry, Rhythmbox, Tauon) | DONE | research/12 |
| 006 | Subsonic ids = the API's uuids | DONE | REFACTOR-public-ids.md |
| 006 | A Spotify CSV → YouTube Music matcher | TRACKED | ROADMAP B |
| 006 | "exposes everything, the commandline is just testing" | DONE | A6, the layer parity test |
| 007 | Deleting a playlist folder: "both? give a choice" | DONE | `?contents=keep|delete` |
| 007 | Every feature with its API, tests at the end | DONE | the standing rule |
| 007 | "client core and wire need … to be updated with new features" | DONE | the standing rule; G-112 widens it |
| 007 | "api and mirror should be parity at all times" | DONE | MIRROR.md parity test |
| 007 | Manual edits now; roots and settings into the DB | DONE | MANUAL-EDITS.md, SETTINGS.md |
| 007 | Safe offline writes only; a size cap on `target/`; the order after the merge | DONE | MIRROR.md, the cap script |
| 007 | `createPlaylist` "we should not loose"; `user_setting`; stars ids only | DONE | API-PER-USER.md |
| 007 | "TUI and the webUI first"; the desktop uses the web UI over a client backend; offline playlist editing not a priority | TRACKED | phase C/D, M12, G-025 |
| 007 | Two data adapters for the web UI; Tauri; TUI in tuna's style | TRACKED | D, M12; TUI.md |
| 007 | Lossless first, "i will enable live transcoding to opus" | ANSWERED-NOT-WRITTEN-BACK | API-LIBRARY-MODEL.md question 2 (fixed) |
| 007 | Survivor uuid in the 308 body; per-user undo later; old routes "you choose" | ANSWERED-NOT-WRITTEN-BACK | API-LIBRARY-MODEL.md questions 1 and 3 (fixed; session 008 kept the routes) |
| 007 | Uuids for users and devices; admin browser only; folder import admin only; disable now, delete later | DONE | API-FINISH.md; delete G-001 |
| 007 | "finish the api, do a check that there are no more things to expose, then the wire, then the offline mirror" | DONE | API-FINISH.md, MIRROR.md |
| 007 | Mirror: "Also recent listens"; "Lists first, details on Wi-Fi"; local full-text | ANSWERED-NOT-WRITTEN-BACK | MIRROR.md (fixed); superseded 2026-12-11: the owner confirmed the defaults (G-126, G-127 closed) |
| 008 | Schema finished = final keys, and prepare for hypothetical features | DONE | SCHEMA-AUDIT.md |
| 008 | Music only; per-user folders later | DONE | G-041 |
| 008 | "thats a very important check that we need to mecanize" (layer parity) | DONE | the layer parity test |
| 008 | Type the person's name to share | DONE | API-SURFACE.md |
| 008 | `chorusd` covers admin actions; social, mixes, several servers in the audit; keys as they are | DONE | SCHEMA-AUDIT.md |
| 008 | "you wait too much on checks and build" | DONE | the standing rule |
| 008 | Copy rules: format, source, "stream, don't use mine"; four levels; per network | DONE | COPY-RULES.md |
| 008 | "I don't get the pins"; "What is exactly the difference?"; "explain better" | DONE | explained and answered the same session |
| 008 | "why were you not working" | DONE | the standing rule (context size never a reason to idle) |
| 009 | Professional public repo, personal references cleaned, CI | DONE | public repository, CI workflows |
| 009 | "read only is my [server], ci just build a docker image … release the [clients] in a release" | FORGOTTEN | image built; client releases G-136 |
| 009 | x86-64-v3; ARM later; edge/tags; Windows/macOS later | FORGOTTEN | DEPLOY.md has the image; the "later" parts G-136 |
| 009 | Schema audit answers 1–10 | ANSWERED-NOT-WRITTEN-BACK | SCHEMA-AUDIT.md (fixed: listed under the questions) |
| 009 | Scrobble accounts as protocol + address; every account that can; backfill | DONE | REFACTOR-scrobble-accounts.md |
| 009 | Quality presets; "if the phone will use opus transcode" | DONE | SETTINGS.md |
| 009 | Moving the playlist folder moves the playlists; relative paths | DONE | REFACTOR-library-dirs.md |
| 009 | "eventually we will recreate the dir structure" | FORGOTTEN | G-135 |
| 009 | No commit attribution; "claude still appears as contributor" | DONE | history rewritten |
| 010 | "subsonic mobile preset" | DONE | SETTINGS.md §Slice 4 |
| 010 | "start building TUI in parallel" | DONE | TUI.md |
| 010 | "the 100k performance run is not too important now" | TRACKED | G-029 |
| 010 | Split now; services refactor "ideally 2" | TRACKED | split done; G-075 |
| 010 | Split an artist into two: "I am not sure" | TRACKED | G-021 (unanswered) |
| 010 | "plays follows the file, everthing"; per-playlist history | TRACKED | G-024, G-023 |
| 010 | TUI only core; answers decode; "we should have a plan for what is offline" | DONE | G-076, G-078; G-077 partial |
| 010 | "why does it build it from scrach dont we have release binaries" | DONE | `tui-demo.sh --no-build` |
| 010 | Cover column; contextual hints; borderless dim; centered progress; "a better design for pop ups" | DONE | TUI.md §Redesign (G-079 partial) |
| 010 | "we need to implement a lot more things, like editing, reviewing, exploring, settings" | FORGOTTEN | settings and exploring built; review G-132, editing G-133 |
| 010 | "sixel … make sure there are no weird rendering bugs"; "i had already told you" | DONE | TUI.md §Cover art |
| 010 | "pay a bit of attention on how we do the suffle … why shuffle was not implemented" | TRACKED | G-015 (SHUFFLE.md, another agent) |
| 010 | "we will need to measure all of these things that are missing" | DONE | GAPS.md and its gate check |
| 010 | "connect had itself as the only player" | DONE | the picker says "Only this device is online" |
| 012 | Merge the TUI; delete stale build dirs | DONE | merged |
| 012 | "yes ofc why wasnt this the case alrady" (a device sets its own quality); client-core + TUI row | DONE | `account_settings`, TUI Settings |
| 012 | Hide the cover column below ~90 columns | DONE | TUI.md |
| 012 | Lyrics right after the services merge; the visualiser after | TRACKED | lyrics branch (C2); G-064 |
| 012 | "thats what a device does, stream"; the private store field | DONE | decisions applied |
| 012 | "have we found and fixed all the gaps, is the architecture with tests in such a way that the api is shared across all places" | TRACKED | this audit; G-112 |
| 012 | "why did konsole refuse sixel … kitty? … what files dont have cover" | DONE | TUI.md §Cover art, COVER-ART.md |
| 012 | "the covers are also in the metadata"; "the server should keep a cache of covers" | DONE | COVER-ART.md |
| 012 | "just keep the embeded image" | DONE | COVER-ART.md (embedded always wins) |
| 012 | "in the tui test it takes a while before the library is visible" | TRACKED | first-sync branch (MIRROR.md §First sync speed) |
| 012 | The "deleted before" count on the web import page: "sure" | FORGOTTEN | G-131 |
| 012 | "Flag locks it" | FORGOTTEN | G-130 (in progress on a branch) |
| 012 | "admin, and then he can change ownership" | FORGOTTEN | G-129 (in progress on a branch) |
| 012 | "if they dont commit they loose progress?" | DONE | the agent commit rule |
| 012 | "we need to do something about build times and build sizes" | FORGOTTEN | G-128 |
| 012 | "I want to measure debt, we should pay it before continuing" | TRACKED | G-110, G-111 (today) |
| 012 | "features in the code propagate to all clients api etc, and gaps as well" | TRACKED | G-112 (today) |
| 012 | "the shuffler algorithm, we should have several" | TRACKED | G-015 (another agent) |
| 012 | "like in spotify and youtube a difference between the queue and play next" | TRACKED | G-113 (today) |
| 012 | "did we leave any vanilla features behind?" | TRACKED | G-114–G-125 (today), plus G-010, G-011, G-012, G-057, G-086, G-036 |
| 013 | A star rating wins over love/hate: 5★ = love, 1★ = hate, 2–4★ clears them (reverses the "independent" default) | TRACKED | G-143; SCROBBLES.md question 16 |
| 013 | The paused visualiser keeps its last frame, frozen and dimmed; Up next stays 3 | TRACKED | TUI.md; G-064 |
| 013 | The MIRROR.md defaults confirmed | DONE | MIRROR.md questions 1–3 |
| 013 | Enter on a track: its album becomes the context from that track | DONE | TUI.md question 7 (answered); built with G-113 |
| 012 | "shuffle, then offline downloads, sort, recently most playes smart playlists, and B in parallel, we need to design B properly too" | TRACKED | ROADMAP §The owner's order from here; G-142 |

## How this was checked, and its limits
- The owner's messages were extracted from the raw transcripts by a script (user-role text and
  question answers only; tool output, reminders and hook text skipped) and read in full.
- "DONE" was checked against the docs and, where a doc only said "Answered", against the code
  (that is how G-137 and G-138 were found: both were marked answered for weeks and never built).
- Sessions whose transcript ends before their last messages (a session still running) are
  covered by the curated logs only.
- The counts above are the table's rows; one owner message can hold several requests, and some
  rows group a round of answers.

_Written in session-012 — 2026-12-11 (owner-request audit)._
