# chorus

**One self-hosted music system**: a Rust server that owns your library, your scrobbles, discovery,
radio and release radar, with its own clients (terminal, web, desktop, Android) and an
[Atlas](../../atlas) capture plugin. Every OpenSubsonic player (Symfonium, Feishin, Tempus…) works too.

> **Status: milestone M0 (foundations).** The domain types and the quality gate exist; the server
> does not serve yet. See the plan.

- **Start here:** [docs/INDEX.md](docs/INDEX.md)
- The plan (all versions merged): [docs/PLAN.md](docs/PLAN.md)
- Architecture: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)

```sh
bash docs/scripts/gate.sh        # fmt + clippy (pedantic, -D warnings) + tests
cargo run -p chorus-server       # chorusd (skeleton)
cargo run -p chorus-tui          # chorus  (skeleton)
```

Licence: **AGPL-3.0-or-later** ([LICENSE](LICENSE)). Code borrowed from other projects is listed in
[docs/CREDITS.md](docs/CREDITS.md).
