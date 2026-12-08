# History

Generated from the git log by `docs/scripts/update-history.sh`.
Last regenerated: 2026-12-08 11:58:17 CET

## Summary

- Commits: 5
- Branch: main
- First commit: 2026-12-08
- Latest commit: 2026-12-08

## Graph

```
* a16a239 2026-12-08 alneb  (HEAD -> main) M0 complete: owner's design decisions recorded (server-side album colour, Inter only, ambient on Now Playing + album, 4 presets)
* 8b8e434 2026-12-08 alneb  docs: HISTORY.md
* 905ed7d 2026-12-08 alneb  M0: deploy survey, design study (DESIGN-UI + research 06), strict web skeleton in the gate
* 298763e 2026-12-08 alneb  docs: HISTORY.md
* 4cc16bc 2026-12-08 alneb  M0: chorus foundations: workspace, chorus-domain types, gate, merged plan, research, ADRs
```

## Commits with stats

### a16a239 — M0 complete: owner's design decisions recorded (server-side album colour, Inter only, ambient on Now Playing + album, 4 presets)

- Author: alneb
- Date: 2026-12-08

 docs/design/DESIGN-UI.md                       | 14 +++++++++-----
 docs/memory/decisions_owner.md                 |  1 +
 docs/memory/sessions/session-001-2026-12-08.md |  2 +-
 3 files changed, 11 insertions(+), 6 deletions(-)

### 8b8e434 — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 40 ++++++++++++++++++++++++++++++++++++----
 1 file changed, 36 insertions(+), 4 deletions(-)

### 905ed7d — M0: deploy survey, design study (DESIGN-UI + research 06), strict web skeleton in the gate

- Author: alneb
- Date: 2026-12-08

 docs/DEPLOY.md                                 |   57 +
 docs/INDEX.md                                  |    6 +
 docs/design/DESIGN-UI.md                       |  127 ++
 docs/memory/sessions/session-001-2026-12-08.md |   17 +-
 docs/research/06-design.md                     |   59 +
 web/eslint.config.js                           |   39 +
 web/index.html                                 |   12 +
 web/package-lock.json                          | 2760 ++++++++++++++++++++++++
 web/package.json                               |   26 +
 web/src/App.svelte                             |   15 +
 web/src/lib/tier.ts                            |   22 +
 web/src/main.ts                                |    8 +
 web/svelte.config.js                           |    2 +
 web/tsconfig.json                              |   31 +
 web/vite.config.ts                             |   10 +
 15 files changed, 3187 insertions(+), 4 deletions(-)

### 298763e — docs: HISTORY.md

- Author: alneb
- Date: 2026-12-08

 docs/HISTORY.md | 111 ++++++++++++++++++++++++++++++++++++++++++++++++++++++++
 1 file changed, 111 insertions(+)

### 4cc16bc — M0: chorus foundations: workspace, chorus-domain types, gate, merged plan, research, ADRs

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
 docs/memory/MEMORY.md                              |   5 +
 docs/memory/decisions_owner.md                     |  42 ++
 docs/memory/project_chorus.md                      |  22 +
 docs/memory/sessions/session-001-2026-12-08.md     |  74 +++
 docs/research/00-existing-systems.md               |  54 ++
 docs/research/01-clients-and-frameworks.md         |  79 +++
 .../research/02-servers-scrobblers-recommenders.md |  88 +++
 docs/research/03-metadata-acquisition-cd.md        |  78 +++
 ...le-projects-alistral-maloja-listendeck-koito.md |  70 +++
 docs/research/05-oidc-authelia-gate.md             |  79 +++
 docs/scripts/gate.sh                               |  37 ++
 docs/scripts/log_notification.py                   |  27 +
 docs/scripts/remind_session_log.py                 | 120 ++++
 docs/scripts/render_session.sh                     | 339 ++++++++++
 docs/scripts/save_transcript.py                    | 133 ++++
 docs/scripts/update-history.sh                     |  48 ++
 docs/scripts/usage_guard.py                        | 158 +++++
 docs/scripts/usagelib.py                           | 460 ++++++++++++++
 rustfmt.toml                                       |   2 +
 78 files changed, 6877 insertions(+)

## Working tree status at generation time

```
## main
 M docs/HISTORY.md
?? docs/memory/sessions/session-001-c6fb2963-32fa-4b81-a011-01a5622706d9.json
?? docs/memory/sessions/session-001-c6fb2963-32fa-4b81-a011-01a5622706d9.md
?? docs/scripts/test_guard.py
```
