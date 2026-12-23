# ADR 0007: one client core in Rust for all apps

- **Status:** accepted
- **Context:** sync, offline use, the queue, playback and Connect are hard to get right, and should not be written once per
  app.
- **Decision:**
  - `chorus-client-core` holds this logic. Its player is the only owner of the playback state; the apps send commands and
    draw what it reports.
  - The terminal app and the Tauri apps link it directly. The Kotlin Android app uses it through UniFFI, with Compose for the
    screens.
  - The web app in a browser uses a generated TypeScript client and a player of its own.
- **Alternatives:**
  - Flutter: a second implementation of playback and sync.
  - Tauri alone on Android: the system suspends the web view in the background. The older Android app therefore plays from a
    native service.
  - Slint and Dioxus on Android: no media session.
  - iced and gpui for the desktop: more work for a polished interface.
- **Consequences:** a fix in the core reaches every app. Rules that the browser needs as well are kept equal by shared test
  examples (`view-examples.json`).
