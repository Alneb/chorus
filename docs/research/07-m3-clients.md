# Research 07: prior art for M3 (client-core and the chorus TUI)

_Session 004 (night of 2026-12-09), at the start of M3, following the owner's standing rule: know what exists before building._
_Facts were checked on 2026-12-09 against crates.io (`/api/v1/crates/<name>`), the GitHub API (licence, stars, last push) and each project's README. Star counts are rounded and dated. Licences are the SPDX id GitHub or crates.io reports._

**Licence rule (decisions_owner.md):** chorus is AGPL-3.0-or-later, so MIT, BSD, ISC, Zlib, Apache-2.0, MPL-2.0, LGPL, GPL-2.0-or-later, GPL-3 and AGPL-3 code can be reused with credit. GPL-2.0-only, CDDL, EPL-1.0, SSPL, non-commercial and proprietary code is **inspiration only**: we study the design and behaviour and never copy or translate the code. Nothing below is incompatible except where marked.

## 1. tuna (the owner's TUI, which M3 retires)

`~/Projects/apps/tuna`, ~9.4k lines (5.5k in `main.rs`), ratatui 0.29 + mpv over JSON IPC + souvlaki + rustfft + lofty + ureq + tiny_http. Read: source and `docs/memory/*.md` only. Its config file (live ListenBrainz/Last.fm credentials) was **not** opened.

**What the owner likes, and we keep (UX):**
| Feature | tuna | chorus TUI |
|---|---|---|
| Numbered views | `1` Track (now playing) · `2` Queue · `3` Library · `4` Playlists · `5` Explorer; `Tab`/`BackTab` cycle; `Esc` goes home | same numbers and home key; Explorer becomes "Discover" (M8) |
| Library tree | artist → album → track, `J`/`K` jump artist, albums newest first | same, fed from the local mirror |
| Search | `/` live filter of the library, grouped into a tree | `/` uses the server's ranked search (SEARCH.md), with a mirror fallback offline |
| Play semantics | `Enter` plays; on a collapsed album/artist `Enter` expands, `Enter` again plays all and replaces the queue; `e` enqueue; `a`/`A` play next; `i` "enqueue mode" | same keys (owner's muscle memory), mapped to `QueueOp::{Replace, Append, PlayNext}` |
| Transport | `Space`/`p` pause, `←→`/`h l` seek 5 s, `n`/`N` (also `.`/`,`) next/prev, `+`/`-` volume | same |
| Queue editing | `Shift+J/K` reorder, `d`/`Del` remove, `Shift+Del` clear, `r` shuffle, `x` save as playlist | same, as queue ops (shuffle waits for the server's shuffle model, CONNECT.md gap) |
| Multi-select | `Shift+↑↓` ranges, kept while moving | same |
| Now playing | cover art (ratatui-image), accent colour taken from the cover, FFT visualiser, synced lyrics with scrub (`↑↓`), select (`v`) and copy (`y`) | same; the accent comes from the server's album colour (DESIGN-UI §6) |
| Help | `?`/`F6` two-column help | `?` overlay plus a command palette and rebindable keys (PLAN §7.2) |
| Mouse | click tabs and rows; `F9` toggles capture so text can be selected | same |
| MPRIS | souvlaki; play/pause/next/prev/seek from media keys | same crate (§5) |
| Settings | `F7`, secrets masked | the TUI has no service secrets any more (the server holds them); settings are local prefs |

**What we drop or move:**
- **YouTube Music explorer, downloads, `u` paste-a-URL, the web UI, the LB "created for you" playlist sync (`F8`):** these are acquisition and discovery. In chorus they belong to the server (M5 acquire, M8 discovery, M7 capture), so every client gets them. The TUI shows them as screens over the API. Open question 3 in TUI.md asks whether any of them must survive in the interim.
- **Scrobbling from the client:** tuna posted to LB and Last.fm itself. In chorus the client posts raw play events to `/api/plays`; the server counts and forwards (PLAN §2).

**Lessons (bugs tuna hit, written down in its notes or visible in its code):**
1. **Two queues** (tuna's `Vec<Track>` and mpv's playlist, followed through `playlist_pos`): the root cause of the "odd playback". Workarounds piled up: mpv only touched on the UI thread, a barriered `mpv::batch()`, and `loadlist` from a temp `.m3u8` because writing thousands of `loadfile` commands filled mpv's socket and froze the UI. **chorus:** one owner of queue and playback state (the player actor); the audio backend never holds a playlist, only "this track now, that one next".
2. **Scrobble rule:** tuna counted a listen at `min(½ length, 2 min)` of *position*. That differs from the LB/Last.fm rule (½ or **4** min) and counts seeked-over time. Submissions were fire-and-forget (`let _ =` in a spawned thread): an offline play was lost. **chorus:** raw events go into a durable outbox; the server applies `judge` on heard time.
3. **MPRIS flooding:** publishing the position on every poll backed up souvlaki's D-Bus queue and made the desktop lag; tuna publishes only on a ≥ 1 s jump or a pause flip. **Keep that rule.**
4. **Blocking the UI thread:** cover fetches, playlist parsing and searches blocked rendering until moved to threads with channels. **chorus:** the TUI's event loop never awaits the network; client-core work runs in tasks and returns through channels/`watch`.
5. **Visualiser capture fell back to the microphone** (`pw-record --target <sink>.monitor` without `stream.capture.sink=true`). With our own audio pipeline the visualiser can read the samples we already decode, so no capture is needed.
6. **Unbounded concurrency** (one yt-dlp per track) saturated the network: bound every fan-out (the offline downloader will have a fixed worker count).
7. **Never move files** (tuna-never-move-files.md): the owner's hard rule. The offline manager writes only into its own cache directory.

## 2. The owner's other projects

| Project | What's relevant | Take |
|---|---|---|
| ferrowarden (`apps/ferrowarden`, `fw-tui`, `docs/REFACTOR-offline-writes.md`) | ratatui **0.30** with deliberate feature choices (its Cargo.toml documents the 0.29 → 0.30 bump: RUSTSEC-2024-0436 `paste` and RUSTSEC-2026-0002 `lru` are gone in 0.30); `unicode-width` for column maths; an **outbox admission policy** as an exhaustive match on the API error: transport errors, 5xx, 429 and **401** queue; 403, 404, other 4xx and decode failures refuse | ratatui 0.30, `unicode-width`; the admission policy shape for the play-event outbox (CLIENT-CORE.md §Outbox) |
| nitro-saga `poke-audio` (`reverse/nitro-saga`) | cpal output with `Output::{Device, Wav(path), Silent}`: no device → silence instead of an error; a WAV sink for checking audio without speakers; f32/i16 sample formats; mono devices get both sides averaged | the same three outputs for our cpal backend (tests and headless machines use `Silent`/`Wav`) |
| coldstore | the music pipeline (M5, from scratch) | nothing for M3 |
| fileparty, Atlas | UI style for the web (M6) | the TUI follows research/06 "terminal players" instead |

## 3. Terminal music clients (open source)

| Project | Licence | Activity (2026-12-09) | What it does well | We take | We avoid |
|---|---|---|---|---|---|
| [termusic](https://github.com/tramhao/termusic) | GPL-3.0 | ~2.3k★, pushed 2026-12-08 | Rust; a **server/TUI split** (`termusic-server` speaks protobuf/gRPC to the TUI); three backends: "rusty" (symphonia, default), mpv, GStreamer; podcasts | the backend-behind-a-trait shape; its README documents that **symphonia can't decode Opus** without the `rusty-libopus` feature (libopus) | a separate daemon process and gRPC: our "server" is the player actor inside the same process; the TUI links client-core directly (ADR 0007) |
| [ncspot](https://github.com/hrkfdn/ncspot) | BSD-2-Clause | ~6.8k★, 2026-12-07 | lean ncurses-style UI, vim keys by default, IPC socket for remote control, small footprint | vim defaults; a lean status line | Spotify/librespot specifics |
| [rmpc](https://github.com/mierak/rmpc) | BSD-3-Clause | ~3.6k★, 2026-12-08 | MPD client; ranger-style three-column browser; Kitty/Sixel/iTerm2 art; every key rebindable, vim defaults; configurable queue columns; LRC; script hooks | rebindable keymap with vim defaults; configurable queue columns (later) | MPD's model (the queue lives in the daemon: the two-queue trap again) |
| [spotify-player](https://github.com/aome510/spotify-player) | MIT | ~7.3k★, 2026-11-17 | a **named-command model**: every action is a `Command` with default shortcuts and a searchable help page; command palette; media control via souvlaki; desktop notifications; daemon mode | **the action enum + keymap file + searchable `?` page + palette** (all three render from the same table) | — |
| [jellyfin-tui](https://github.com/dhonus/jellyfin-tui) | GPL-3.0 | ~640★, 2026-12-08 | full offline mode with a **SQLite metadata cache**, track downloads and background updates; keymap file with add/override/`null` to unbind and parameterised actions (`!Seek -10`); MPRIS; ReplayGain through mpv; "Spotify-like double queue" (a temporary "next up" + the main queue) | keymap semantics (add/override/unbind, parameters); the offline cache + "repair downloads" idea | libmpv as the engine (two owners of state again); the double queue (the owner chose one queue: CONNECT.md) |
| [stmp](https://github.com/wildeyedskies/stmp) / [stmps](https://github.com/spezifisch/stmps) | GPL-3.0 | 124★ / 59★, last pushed 2024-10 / 2025-01 | Go + tview Subsonic TUIs over mpv | — (stale) | — |
| termsonic | GPL-3.0 (mirror `mksafavi/termsonic`) | inactive (2024) | Go Subsonic TUI | — | — |
| [SubTUI](https://github.com/MattiaPun/SubTUI) | MIT | ~290★, 2026-12-05 | Go Subsonic TUI | — | — |
| [Ratune](https://github.com/acmagn/ratune) | "Other" (unclear) | ~100★, 2026-11-22 | Rust Subsonic TUI | ideas only until its licence is clear | copying anything |
| tuna's inspiration, kew | GPL-2.0-only (reported in research/06; not re-checked) | — | F-key views, cover-colour accent | ideas only | **any code** (GPL-2.0-only) |

## 4. Queue and offline models in GUI clients
- **[Feishin](https://github.com/jeffvli/feishin)** (GPL-3.0, ~10.6k★, pushed 2026-11-30): its desktop app plays through **mpv or web audio**, so its queue is mirrored into mpv the way tuna's was; its README's troubleshooting ("MPV … rapidly switching between pause/play states", version pins) shows the cost. No offline mode. **Take:** UX (queue sidebar, lyrics). **Avoid:** the external engine.
- **[Supersonic](https://github.com/supersonic-app/supersonic)** (GPL-3.0, ~2.4k★, pushed 2026-12-07; moved to the `supersonic-app` org): gapless through libmpv, ReplayGain "depends on files being tagged on server", offline mode "eventually planned". **Take:** ReplayGain is metadata from the server, applied by the player.
- **jellyfin-tui** (above): the only surveyed TUI with a real offline mode, and it uses SQLite for it, as PLAN §4 planned.
- **Spotify** (proprietary, UX reference only): one queue, "Playing on <device>", explicit transfer: the owner's Connect choice.
- **Lesson across all of them:** every client that delegates playback to mpv/an external engine keeps a second copy of the queue. Our symphonia pipeline (§5) is what makes the single owner possible on the desktop; Android gets the same shape with ExoPlayer as a "renderer" told one track at a time (ADR 0007).

## 5. Audio building blocks (Rust)

| Crate | Version, licence (crates.io 2026-12-09) | Role | Verdict |
|---|---|---|---|
| [symphonia](https://github.com/pdeljanov/Symphonia) | 0.6.1, MPL-2.0 | pure-Rust demux + decode: FLAC, MP3, Vorbis, WAV, ALAC, AAC-LC, MKV/WebM, OGG, MP4; **gapless** (encoder delay/padding trimmed) for FLAC, MP3, Vorbis, ALAC, WAV | **use** (decoder). README status: **Opus "-" (no decoder)**, AAC gapless "No" |
| [symphonia-adapter-libopus](https://github.com/aschey/symphonia-adapters) | 0.3.0, MIT OR Apache-2.0 (repo Apache-2.0), targets symphonia-core 0.6 | Opus through libopus, as a symphonia `Decoder`; feature `bundled` (default) builds libopus from source through `opusic-sys` (BSD-3-Clause; needs cmake + a C compiler, both present here). This machine has `libopus.so.0` but no `opus.pc` dev files | **use for Opus** (the owner's `Sync/` library is Opus): the reference decoder, no system package needed with `bundled`. See CLIENT-CORE.md open question 2 |
| pure-Rust Opus: [ropus](https://github.com/0x4D44/ropus) (BSD-3-Clause, 0.12, 9★), [opus-decoder/Rusopus](https://github.com/TadeuszWolfGang/Rusopus) (MIT OR Apache-2.0, 0.1, 11★), mousiki (MIT, 0.2) | young; ropus claims bit-exact parity with the C reference | **watch**; swap in behind the same decoder seam if one matures (no C in the build, easier Android/Windows) |
| [cpal](https://github.com/RustAudio/cpal) | 0.18.2, Apache-2.0 | the audio device (ALSA/PipeWire/Pulse via ALSA, CoreAudio, WASAPI, AAudio); callback-driven | **use** (device). ALSA dev headers are present (1.2.16) |
| [rtrb](https://github.com/mgeier/rtrb) | 0.4.1, MIT OR Apache-2.0 | wait-free single-producer single-consumer ring buffer made for real-time audio (no locks or allocation in the callback) | **use** between the decode thread and the cpal callback |
| [ringbuf](https://github.com/agerasev/ringbuf) | 0.6.0, MIT OR Apache-2.0 | general SPSC ring buffer | alternative; rtrb is narrower and audio-first |
| [rubato](https://github.com/HEnquist/rubato) | 5.1.0, MIT OR Apache-2.0 | resampling (Opus is always 48 kHz; devices are often 44.1 kHz) | **use** when the device rate differs |
| [rodio](https://github.com/RustAudio/rodio) | 0.23.0, MIT OR Apache-2.0 | a convenient player (Sink, sources, symphonia decoding, cpal output) | **avoid as the engine**: it hides the clock we need for exact play-event positions and decode-ahead control; study its source chaining |
| [kira](https://github.com/tesselode/kira) | 0.12.6, MIT OR Apache-2.0 | game audio (tweens, mixer tracks, spatial) | **avoid**: wrong problem (sound effects, not long-form playback) |
| [ebur128](https://github.com/sdroege/ebur128) | 0.1.11, MIT | EBU R128 loudness (what ReplayGain 2.0 is based on) | **server-side, later**: loudness is a property of the file, computed once at scan time and sent with the track; the client only applies a gain. Opus files carry `R128_TRACK_GAIN` (Q7.8 dB) and an output-gain header; other formats `REPLAYGAIN_*` tags |
| [souvlaki](https://github.com/Sinono3/souvlaki) | 0.9.3, MIT | media keys + now-playing on Linux (MPRIS), macOS, Windows | **use** in the TUI (cross-platform; tuna's experience) |
| [mpris-server](https://github.com/SeaDve/mpris-server) | 0.11.0, MPL-2.0 | full MPRIS (TrackList, Playlists interfaces) on zbus, Linux only | **later**, for the Tauri desktop if TrackList/Playlists are wanted |

**Gapless, how others do it:** mpv's `gapless-audio` (Feishin, Supersonic, jellyfin-tui) keeps the output open and appends the next file; symphonia trims encoder delay/padding when `enable_gapless` is set; rodio appends sources to one sink. Our plan (PLAN §4): the decode thread opens track *n + 1* before *n* ends and keeps writing into the same ring buffer, so the device never starts or stops between tracks; the boundary is recorded as a frame count, which is how the player knows exactly when "now playing" changes.

### 5a. Opus: the decision, and the pure-Rust candidates (2026-12-09)

**The owner (2026-12-09): "opus is super important".** Opus playback is a must: most of the YT part of the library is Opus. **Decision** (technical, reversible; recorded in CLIENT-CORE.md §AudioBackend): **`symphonia-adapter-libopus` 0.3** (MIT OR Apache-2.0; targets symphonia 0.6) with its default `bundled` feature, which builds libopus (BSD-3-Clause) from source through `opusic-sys` 0.7. The build needs cmake + a C compiler (both installed) and **no** system dev package: `opus-devel` isn't installed here, only the runtime `libopus.so` 1.6. It sits behind the decoder seam (a symphonia `CodecRegistry` entry inside the backend), so a pure-Rust decoder can replace it by changing one registration.

Pure-Rust candidates, checked on crates.io (2026-12-09; READMEs read from the published crates):

| Crate | Version, licence | Claims | Maturity signals | Verdict |
|---|---|---|---|---|
| [opus-decoder](https://crates.io/crates/opus-decoder) (repo "Rusopus") | 0.1.1, MIT OR Apache-2.0, MSRV 1.85 | decoder only; "**RFC 8251 conformant**: all 12 official test vectors pass `opus_compare`"; CELT, SILK, Hybrid; PLC; multistream; `#![forbid(unsafe_code)]`, no FFI | 0.1, ~11★; one dependency (`thiserror`); the README's CI badge names another repo path than crates.io does (`tadeuszwojcik/rasopus` vs `TadeuszWolfGang/Rusopus`), a small sign of youth | **the first to try** when we revisit: conformance-tested, no unsafe, licence-compatible, small. Would need a ~100-line symphonia `Decoder` adapter (the libopus adapter is the model) |
| [opus-rs](https://crates.io/crates/opus-rs) | 0.1.42, BSD-3-Clause | a port of libopus **1.6** (encoder and decoder), "production-ready", `no_std` and heap-free, "competitive with C libopus" | 42 patch releases of 0.1; claims rather than published conformance results in the README | **second**: a port of the reference is promising for bit-exactness, but "production-ready" at 0.1 needs our own check (decode the RFC vectors, compare to libopus) |
| ropus, mousiki | see §5 | | young | watch |

**When to revisit** (any one):
- (a) the Android build (M11), where a C toolchain for libopus is the main cross-compilation pain;
- (b) a candidate reaches 1.0, or publishes RFC 8251 results in CI that we can reproduce;
- (c) libopus bundling breaks a build target.

The check before switching: decode the 12 RFC 8251 vectors plus our own test files with both decoders and compare (`opus_compare`, or an SNR threshold), and keep the gapless test (pre-skip and end trimming) green.

### 5b. symphonia-opus evaluation (2026-12-09)

**Candidate:** [symphonia-opus](https://github.com/jiztastamablastamarang/symphonia-opus) 0.1.3 (MPL-2.0, like symphonia itself; licence-compatible with AGPL-3.0-or-later): a pure-Rust Opus decoder written directly as a symphonia 0.6 `AudioDecoder`, the code of the still-open upstream PR [pdeljanov/Symphonia#398](https://github.com/pdeljanov/Symphonia/pull/398). It was not in §5a's list (published 2026-11). Compared with what we ship: `symphonia-adapter-libopus` 0.3.0 over libopus **1.6.1** (bundled by `opusic-sys` 0.7.9).

**How it was run** (eval branch only; the default is unchanged): a non-default cargo feature `opus-rust` in `chorus-client-core` registers `audio::opus_rust::TrimmedOpus` instead of the libopus adapter in `decode.rs::codecs()`. libopus is still built under the feature; only the registration changes. `opus_rust.rs` also holds the ignored `eval` tests that produced the numbers below (`cargo test -p chorus-client-core --features opus-rust --release --lib -- --ignored --nocapture eval::`; `CHORUS_OPUS_EVAL_LIST` = a file of Opus paths, `OPUS_TESTVECTORS_DIR` = the RFC 8251 vectors). Machine: this laptop, release build, one thread.

**Finding 1, the important one: symphonia-opus does no gapless trimming.** symphonia 0.6 decoders trim each packet's `trim_start`/`trim_end` themselves (the Vorbis decoder and the libopus adapter call `AudioBuffer::trim`); symphonia-opus 0.1.3 ignores both, and it parses the Ogg pre-skip (`OpusDecoder::pre_skip()`) without applying it. Registered as is, a 3 s test file decodes to 144,960 frames instead of 144,000 (312 pre-skip + 648 end padding), and 6 of our 20 audio tests fail (exact length, gapless seam, seek length, the engine's end positions: `Ended at 1020 ms` instead of 1000). Its README says "pre-skip … full support"; that is only true for a caller that trims by hand. So `TrimmedOpus` (~60 lines) wraps it and trims exactly as the libopus adapter does: `trim_start` + pre-skip on the first packet, `trim_end` on every packet. With the wrapper every test passes; everything below is measured through it.

| Test | libopus 1.6.1 (adapter 0.3.0) | symphonia-opus 0.1.3 (+ `TrimmedOpus`) |
|---|---|---|
| Our audio tests, `--lib audio` (21) and `--test audio` (2) | all pass | all pass with the wrapper; **6 fail without it** (no trimming, above) |
| Exact length, 3 s sine (frames) | 144,000 | 144,000 (144,960 raw) |
| Max error vs the ideal sine, whole file | 0.011249542 | 0.011249632 |
| Gapless, one sine cut in two files at 1.5 s | 144,000 frames, max error 0.01125 | identical (0.01125) |
| Seek, 200 ms pre-roll, to 1234 / 5 / 2500 / 0 / 700 ms | exact frame counts; max error 0.0090 (first 10 ms after the target: 0.0048 / 0.0112 / 0.0034 / 0.0112 / 0.0035) | the same frame counts; errors equal to 6 decimals |
| RFC 8251 vectors, crate's own conformance suite (`tests/rfc6716_conformance.rs`) | n/a | **120 / 120 runs PASS** (12 vectors × 5 rates × mono/stereo), final range checked on every packet; 48 kHz stereo `opus_compare` Q 99.8–100.0 vs `.dec` |
| RFC 8251 vectors, 48 kHz stereo, our own cross-check vs libopus | SNR vs the reference `.dec`/`m.dec` (best of the two): 65.6–82.7 dB (CELT/Hybrid), ~328 dB (SILK, i.e. exact) | **the same SNR vs reference on all 12**; vs libopus: SILK vectors 02–04 **bit-identical**, others SNR 135–161 dB, worst sample difference 2.4e-7 |
| Real library: all 792 decodable Opus files in `~/Music` (52 h of audio) | reference | **identical lengths on all 792**, minimum SNR vs libopus 132.1 dB, worst sample difference 1.07e-6 (float rounding, ~-120 dBFS); 0 decode errors, 0 panics |
| Speed, real library (decode only, demux excluded) | 537 s for 52 h: **349× real time** | 580 s: **323× real time** (0.93× libopus) |
| Speed, 3 min 48 kHz stereo at 160 kb/s (tones + noise; 2 runs) | 0.377–0.380 s, 474–478× | 0.424–0.434 s, 415–425× (0.89× libopus) |
| 20,040 mutated packets straight into the decoder (truncations, bit flips, random bytes, random lengths ≤ 1.5 kB) | 15,832 ok / 4,208 errors / **0 panics**; 191k output samples beyond ±2 | 15,832 ok / 4,208 errors (same split) / **0 panics**; 190k samples beyond ±2 |
| Damaged files through `TrackDecoder` (new test `a_damaged_opus_file_ends_or_fails_without_a_panic`) | truncated at 60 %: 47,688 frames then a clean end; 400 bytes flipped at 75 %: the bad page dropped, 96,648 frames, clean end | identical (the Ogg demuxer's CRC check drops the page before any decoder sees it) |
| `unsafe` | C library through FFI | `#![forbid(unsafe_code)]`, `deny(clippy::unwrap_used)` outside tests; the remaining `assert!`s guard constant tables, not packet data |
| Build | cmake + C compiler (libopus from source) | pure Rust; deps `symphonia-core`, `log`, `thiserror` 1 |

Notes on the numbers: "samples beyond ±2" on garbage packets is not a defect: libopus's float API doesn't clip either, and the two decoders produce it on the same packets; the output stage must clamp anyway. The crate's `rfc8251_reference_decoder_sample_comparison` needs `opus_demo -d` outputs (`OPUS_REFERENCE_OUTPUT_DIR`) and was skipped; our libopus cross-check stands in for it. The conformance suite grades with the crate's own Rust port of `opus_compare`; the libopus cross-check is the independent one. Mono rows that fail against one of `.dec`/`m.dec` and pass against the other are the RFC 8251 rule (either set passes). Vectors from `materials-98-codec-opus-newvectors-00.tar.gz`, sha256 `6b26a22f…fedfa55`.

**pts_offset and pre-roll need no per-decoder handling, provided the wrapper trims like the libopus adapter.** Both decoders output a full packet per packet and drop the pre-skip only from the first decoded packet, so `decode.rs`'s `pts_offset` (track delay for Opus) and the 200 ms Opus pre-roll are right for both; the seek errors match to 6 decimals. Without the wrapper the output would be *longer*, not shifted: `pts_offset` would then be wrong for the first packet (its 312 pre-skip frames would play) and the end padding would play at every track end, breaking gaplessness. One quirk shared by both: the pre-skip is dropped from the first packet decoded, even if that packet comes after a seek; our timestamp-based seek dropping absorbs it (the seek tests pass at 5 ms and 0 ms).

**Maintenance signals (GitHub, 2026-12-09):** one author (28 commits, all theirs), repo created 2026-11-12, last push 2026-11-15, 2 stars, 1 fork, 0 issues ever; 0.1.x. The upstream PR #398 has been open since 2025-07 with 33 review comments; a symphonia reviewer said in 2026-11 they have little interest in reviewing AI-generated code (the repo's `AGENTS.md` suggests it is), so an upstream merge is not near. The README is long and measurement-heavy, and the numbers we could reproduce (120/120 conformance, bit-exact SILK, ~0.8–0.9× libopus on CELT) held up. It registers on symphonia's `CodecRegistry` exactly like the libopus adapter, so swapping back is one line.

**Recommendation: keep libopus as the default now; keep `symphonia-opus` (behind our `TrimmedOpus` wrapper) as the ready replacement, and switch when one of §5a's triggers fires**, most likely (a) the Android build (M11). On quality it is indistinguishable from libopus on the owner's whole Opus library and conformant on the RFC vectors; on speed 0.9× libopus is irrelevant at 300×+ real time. It is the strongest pure-Rust candidate so far and it beats §5a's `opus-decoder`/`opus-rs` on integration (no adapter to write beyond trimming). Not switching yet because libopus costs us nothing today (cmake is present, the build works) and the crate is three weeks old with a single author.

**Risks if we switch:**
- **Trimming is ours to own.** If the crate starts trimming in a later version (it should, by symphonia's contract), our wrapper would trim twice: the exact-length and gapless tests catch that loudly, but pin the version (`=0.1.3`) and re-run them on every bump.
- **Bus factor 1, young code, possibly AI-generated**, not merged upstream. A latent bug on some stream shape is likelier than in libopus; the 792-file, 0-difference library run lowers that risk for our own content. Untested here: multichannel (family 1 surround), Opus in MP4/MKV (its README notes a symphonia 0.6.1 `dOps` endianness bug for non-zero output gain in MP4), packet-loss concealment quality.
- **No fuzzing evidence in the published crate** (`cfg(fuzzing)` is declared but no fuzz targets ship); our 20k mutated-packet run found no panic, which is a smoke test, not a fuzz campaign. A panic would kill the decode thread: worth a `catch_unwind` around `decode` in the backend whichever decoder we use.
- Licence: MPL-2.0 is file-level copyleft; using it unmodified as a dependency is fine (as with symphonia). If we patch it, the patched files stay MPL-2.0.

**Owner's decision (2026-12-09): libopus only.** The evaluation branch (the `opus-rust` feature and the `TrimmedOpus` wrapper) was dropped. Kept on main: these findings and the decoder-independent test `a_damaged_opus_file_ends_or_fails_without_a_panic`. Re-evaluate from this section if a §5a trigger fires (e.g. Android, M11). The output clamp and the panic guard found here were applied to the engine for every decoder.


## 6. Ratatui ecosystem

| Crate | Version, licence | Use |
|---|---|---|
| [ratatui](https://github.com/ratatui/ratatui) | 0.30.2, MIT (MSRV 1.88, same as ours) | the TUI; follow ferrowarden's notes on its feature flags |
| crossterm | 0.29.0, MIT | terminal backend (ratatui's default) |
| [ratatui-image](https://github.com/ratatui/ratatui-image) | 12.0.0, MIT | cover art (Kitty, Sixel, iTerm2, half-blocks fallback); tuna used v4 |
| [tui-input](https://github.com/sayanarijit/tui-input) | 0.15.5, MIT | single-line inputs (search, palette) |
| unicode-width | (ratatui dependency) | column widths for CJK and combining marks (ferrowarden's lesson) |

## 7. The API client: generated or written by hand?
- **[progenitor](https://github.com/oxidecomputer/progenitor)** (MPL-2.0, 0.17.1, Oxide): generates a Rust client from an OpenAPI document. Its README: "OpenAPI **3.0.x**". Ours is **3.1** (OPENAPI.md), with `oneOf` unions for the socket messages. Not usable without down-converting the document.
- **openapi-generator** (Java toolchain, Rust template of uneven quality): heavy for one Rust consumer.
- **The server and the client are in the same workspace.** Most wire vocabulary is already shared through chorus-domain (`Change`, `QueueOp`, `Entry`, `Repeat`, `PlayEventKind`, ids, `Codec`, `Feeling`), so a generator would re-create types we already have. Decision in CLIENT-CORE.md §API client: a hand-written, thin, typed client over domain types, with the DTO shapes checked by tests against a real in-process chorusd. Open question 1 there: move the DTOs into a shared `chorus-wire` crate.

## 8. What this means for M3 (summary)
1. One owner of playback state (the player actor); the backend plays "this, then that", never a playlist.
2. symphonia + libopus adapter → rtrb → cpal, resampled with rubato when needed; `Silent`/`Wav` outputs for tests and headless boxes (poke-audio).
3. Raw play events through a durable outbox with an exhaustive admission policy (ferrowarden), never fire-and-forget (tuna).
4. A SQLite mirror fed by `/api/sync` (jellyfin-tui proves the offline-TUI case).
5. Keys as named actions in one table → keymap file, `?` page and palette (spotify-player, jellyfin-tui, rmpc), with tuna's bindings as the defaults.
6. Media keys through souvlaki, position published only on a ≥ 1 s jump or a pause flip (tuna).

_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (M3 prior art)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (Opus decision; pure-Rust candidates)._
_Updated in [session-005](../memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (symphonia-opus evaluation; the owner chose libopus only)._
