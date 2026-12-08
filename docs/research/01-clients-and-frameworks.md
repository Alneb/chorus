# Research 01: clients, UI forks and frameworks (2026-12-08)

_A web research pass made in session 001 by a research agent. Star counts and dates are as of 2026-12-08.
Some GitHub API calls were refused (403), so a few numbers come from repo pages or listings._

**Licence rule.** GPLv3 §13 lets GPL-3.0 code be combined with AGPL-3.0, and MIT and MPL-2.0 code can be absorbed.
Clients that talk to chorus only over its API are not bound by the server's licence. A client's licence matters only when we fork and distribute that client.

## 1. Existing clients

Directories: [Navidrome apps page](https://www.navidrome.org/apps/?api=opensubsonic) (~140 entries), [opensubsonic clients](https://opensubsonic.github.io/docs/opensubsonic-clients/).

### Web / desktop
| Client | Licence | Stack | Activity | Notes |
|---|---|---|---|---|
| [Feishin](https://github.com/jeffvli/feishin) | GPL-3.0 | Electron + React + TS; mpv or web audio; web + Docker builds | ~10.6k★, v1.17.0 (2026-09-15) | The most complete: synced lyrics, scrobble, smart playlists, waveform seekbar, crossfade. No offline mode; gapless only via mpv. Its multi-server abstraction makes our own endpoints easy to add. |
| [Aonsoku](https://github.com/victoralvesf/aonsoku) | MIT | React + Electron, web/Docker | ~990★, v0.15.0 (2026-07-13) | Polished, LRCLIB lyrics, radio, scrobble, themes. The MIT licence means it can be relicensed into AGPL. |
| [Psysonic](https://github.com/psychotoxical/psysonic) | GPL-3.0 + app-store exception | **Tauri v2 + React + Rust** | ~600★ | Offline, synced lyrics, Last.fm, EQ, AutoDJ crossfade, "Orbit" shared queue; Psysonic Mobile in beta. The closest match to our desktop design. |
| [Mist](https://github.com/Kusefiru/Mist) | MIT | **Svelte** | 12★, pushed 2026-12-06 | Young; can be mined for code. |
| [NaviThingy](https://github.com/vMohammad24/NaviThingy) | MIT | **Tauri + Svelte** (desktop + Android) | 27★, 0.8.6 (Apr 2026) | Young. |
| [Supersonic](https://github.com/dweymouth/supersonic) | GPL-3.0 | Go + Fyne + libmpv | ~2.4k★, v0.22.1 | Gapless, ReplayGain, EQ, downloads, radio, DLNA. Wrong stack for us. |
| [Gelly](https://github.com/Fingel/gelly) | GPL-3.0 | Rust + gtk-rs + GStreamer | ~520★, active | Gapless, offline, Instant Mix. A reference for a Rust client core. |
| Sonixd | GPL-3.0 | | archived 2024 | Replaced by Feishin. |
| Rust TUIs | various | ratatui | | Ferrosonic, Ratune, Nokkvi, nori; Sonora uses gpui. Worth mining for our TUI. |
| Navidrome UI | GPL-3.0 | React-Admin | | Works, but plain. |
| Jellyfin web | GPL-2.0 (unconfirmed whether "or later") | | | **Avoid** unless it turns out to be GPL-2.0+. |

### Android / mobile
| Client | Licence | Stack | Notes |
|---|---|---|---|
| [Tempus](https://github.com/eddyizm/tempus) (Tempo fork) | GPL-3.0 | Java/Kotlin, Media3, XML views | ~1.5k★, v4.33.0 (2026-11-26). Gapless, instant mix, LB/Last.fm scrobbling, Android Auto, rudimentary Cast, UPnP, auto-downloads; offline mode still in progress. **Our feature checklist.** |
| Tempo | GPL-3.0 | | No pushes since 2025-01-31: dead. |
| [Subtracks](https://github.com/austinried/subtracks) | GPL-3.0 | **Kotlin + Jetpack Compose** (v3 rewritten from scratch) | ~820★, pushed 2026-12-06 ([F-Droid](https://f-droid.org/repository/browse/?fdid=com.subtracks)). **The cleanest Compose codebase to fork.** |
| [Navic](https://github.com/paigely/Navic) | GPL-3.0-only | Material 3 Expressive, Android + iOS | ~1.2k★; probably Kotlin (unconfirmed). |
| [Naviamp](https://github.com/goosepod/naviamp) | GPL-3.0 + BASS exception | KMP + Compose Multiplatform, SQLDelight | Offline, gapless, Android Auto, lyrics, "Connect" handoff. BASS is proprietary, so it would have to be replaced with Media3. |
| Chora, Resonance, Youamp (MIT, incomplete), Ultrasonic, DSub | | | Smaller or older. |
| [Finamp](https://github.com/jmshrv/finamp) | MPL-2.0 | Flutter | ~4.7k★, 1.0.2 (2026-10-29), Jellyfin-first. |
| Musly | CC BY-NC-SA | Flutter | **Not usable** (non-commercial). |
| [Substreamer](https://github.com/ghenry22/substreamer) | GPL-3.0 (now open) | React Native/Expo | Offline downloads. |
| Symfonium | proprietary | | The gold standard; a reference for UX only. |

**Forking verdict:** for the web, write our own Svelte UI and copy the UX of Feishin and Aonsoku. For Android, fork **Subtracks** (Compose) and use **Tempus**'s feature set as the checklist.
Our tiers, triage and discovery go into an OpenSubsonic extension (`chorus`) that the server advertises.

## 2. Android frameworks
- **Jetpack Compose + Media3**: the first-party path.
  - [Media3 1.9.0](https://android-developers.googleblog.com/2025/12/media3-190-whats-new.html) added `media3-ui-compose-material3`, a rewritten CastPlayer and Android Auto button preferences.
  - `MediaLibraryService` gives Android Auto browsing and background playback.
  - [Android 17 restricts background audio](https://developer.android.com/about/versions/17/changes/bg-audio) to properly structured MediaSessionServices. **Chosen.**
- **Compose Multiplatform**: stable on iOS since [1.8](https://blog.jetbrains.com/kotlin/2025/05/compose-multiplatform-1-8-0-released-compose-multiplatform-for-ios-is-stable-and-production-ready/); [1.11 in May 2026](https://blog.jetbrains.com/kotlin/2026/05/compose-multiplatform-1-11-0). Only worth it for iOS.
- **Flutter**: [audio_service 0.18.18](https://pub.dev/packages/audio_service/changelog) still uses the old androidx.media, not Media3. That is a long-term risk under Android 17.
- **Tauri v2 mobile**: the WebView can be suspended in the background, and audio needs community plugins ([native-audio](https://docs.rs/crate/tauri-plugin-native-audio/1.0.5/source/README.MD), [media-session](https://docs.rs/crate/tauri-plugin-media-session/0.2.3/source/README.md)). Android Auto and Cast mean writing your own Kotlin.
- **Dioxus mobile / Slint Android** ([Slint 1.15](https://slint.dev/blog/slint-1.15-released)): no MediaSession or Android Auto.
- **Kotlin + Rust via [UniFFI](https://docs.rs/crate/uniffi/latest)**: mature. The pattern is documented by [Crux](https://redbadger.github.io/crux/getting_started/Android/android.html), and Deeztracker is a music app that uses it. **Chosen** for client-core.

## 3. Embeddable web engines (alternatives to WebKitGTK)
- **Ladybird**: [first alpha 2026-11-23](https://www.ghacks.net/2026/11/27/ladybird-browser-enters-alpha-bringing-a-fourth-independent-engine-to-the-web/), macOS and Linux only. Beta in 2027, stable in 2028. LibWebView is internal and has no Tauri/wry integration. **Not viable.**
- **Servo**: [0.1.0 on crates.io, 2026-04-13](https://servo.org/blog/2026/04/13/servo-0.1.0-release/), with an embedding API (`ServoBuilder`/`WebView`) and monthly releases.
  Verso and tauri-runtime-verso have stalled since Oct 2025 ([review](https://www.youngju.dev/blog/2026-07-17-servo-embedding-crates-io-verso-archived.en)).
- **CEF via Tauri**: [Tauri 3.0.0-alpha.0](https://newreleases.io/project/github/tauri-apps/tauri/release/tauri-v3.0.0-alpha.0) makes the runtime pluggable, with a first-party `tauri-runtime-cef`.
  About +170 MB, but gives consistent Chromium rendering and codecs. **The escape route if WebKitGTK hurts.**
- **Blitz / Dioxus Native**: renders HTML/CSS only, no JavaScript, so it can't host a Svelte app.
- No credible 2026 memory benchmarks were found.

## 4. Rust GUI toolkits that look good (2026)
- **gpui + [gpui-component](https://github.com/longbridge/gpui-component)**: the most polished-looking (shadcn-style). The crates.io release is stale, so projects pin git. Sonora uses it.
- **Freya** ([0.4](https://docs.freyaui.dev/posts/0.4), Skia): attractive but young.
- **Makepad 1.0**: GPU shaders, mobile support; documentation is thin.
- **Slint** 1.15–1.17 (GPL-3 is OK for us).
- **iced + libcosmic**: COSMIC-flavoured.
- **Xilem**: experimental.

## Bottom line (adopted in PLAN §7)
- **Web:** our own Svelte 5 UI.
- **Desktop:** Tauri v2 with the same UI, and CEF later if needed.
- **Android:** Compose + Media3 on client-core via UniFFI, forking Subtracks.
- **Licences to avoid:** Musly, Naviamp's BASS, and Jellyfin-web unless it is GPL-2+.

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
