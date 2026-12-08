# ADR 0007: one Rust client-core; Android via UniFFI + Compose + Media3

- **Status:** accepted (2026-12-08)
- **Decision:**
  - Sync, offline, queue, the player actor (the single owner of playback state), the outbox and Connect live in `chorus-client-core`.
  - The TUI and Tauri link it directly. Android binds it with UniFFI, with Compose screens and a Media3 `MediaLibraryService` for playback, Auto and Cast. The web uses the generated TS client.
  - Android starts from a fork of Subtracks v3 (GPL-3).
- **Rejected:**
  - Flutter: its audio stack is not on Media3;
  - Tauri mobile: no Android Auto, webview suspended in the background;
  - Slint/Dioxus mobile: no MediaSession;
  - Ladybird: no embedding API;
  - iced/gpui for the desktop: hard to make look polished.
