# ADR 0002: binary names, `chorusd` and `chorus`

- **Status:** accepted (2026-12-08)
- **Context:** the owner chose "chorus for everything". The server and the terminal client both want the name.
- **Decision:** the server binary is `chorusd` (crate `chorus-server`), following the daemon
  convention. The terminal client and CLI is `chorus` (crate `chorus-tui`), since that is what a person types.
  Android and desktop apps are "Chorus".
- **Consequences:** packaging and the homeserver service use `chorusd`.
