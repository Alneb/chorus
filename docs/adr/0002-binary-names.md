# ADR 0002: the binaries are called `chorusd` and `chorus`

- **Status:** accepted
- **Context:** the server and the terminal app both have a claim to the name `chorus`.
- **Decision:** the server is `chorusd` (crate `chorus-server`), after the convention for daemons. The terminal app is
  `chorus` (crate `chorus-tui`), because that is what a person types. The desktop and Android apps are called "Chorus".
- **Consequences:** packages, services and the container image use `chorusd` for the server.
