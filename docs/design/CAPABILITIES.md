# Capabilities: every feature through every layer [G-112]

The owner (2026-12-11): "expand the way we do tests so that features in the code propagate to all
clients, API etc, and gaps as well". **"Done" = server + native API + client-core + TUI; Subsonic
where the protocol has a call; the web from phase D (a registered gap until then).**

## The shape: a table the tests read
The matrix lives in this file, as one Markdown table: one row per user-visible feature, one column per
layer. The same pattern as CLIENT-CORE.md's offline plan, which `parity.rs` parses and checks
against the code. A test (`chorus-client-core/tests/it/capabilities.rs`, planned) parses the table
and fails when the table and the code disagree:

| Check | Fails when |
|---|---|
| every `operationId` in the API column exists in the OpenAPI document | a route was renamed or removed |
| every OpenAPI operation is in some row, or in the test's exemption list with a reason | a new route has no row yet: write it, so its client and TUI cells must be filled or gapped |
| every client-core cell names a `pub async fn` / `pub fn` that exists in `crates/chorus-client-core/src` | a client method is missing or renamed |
| every TUI cell names an `Action` variant in `crates/chorus-tui/src/action.rs` (or a view: `view:Settings`) | the TUI never got it |
| every Subsonic cell names a method the Subsonic dispatcher knows (`chorus-subsonic`'s method enum), or is `n/a` | a Subsonic method went missing |
| an empty layer (`—`) has a gap id `G-nnn` in the Gaps column, and that id is registered in GAPS.md | a layer is silently missing |
| the Web column is a gap id (until phase D) or a route under `web/src/routes` | — |

So a feature missing from a layer is either a failing check or a registered gap, never silent.

## Cell vocabulary
- `name`: the thing exists (an operationId, a client-core function, a TUI action).
- `n/a (why)`: the layer has no such concept (Subsonic has no playlist ownership transfer).
- `—`: missing; the row's Gaps cell must hold a registered gap for it.

## The matrix
Rows are added as features are touched; `debt.py` counts the API operations with no row yet
(`capability_gaps`), and that number may only fall.

| Feature | API | Subsonic | client-core | TUI | Web | Gaps |
|---|---|---|---|---|---|---|
| Love / hate a song | `put`, `delete`, `list` | `star`, `unstar`, `getStarred2` | `set_like`, `likes` | `Love`, `Hate` | — | G-131 |
| Rate a song, album or artist (a song's rating wins over love/hate) | `rate`, `unrate`, `ratings` | `setRating` | `set_rating`, `ratings` | — | — | G-157, G-131 |
| This device's stream quality | `device_stream_quality`, `set_device_stream_quality` | n/a (a Subsonic app is a device; its key's override applies) | `device_stream_quality`, `set_device_stream_quality` | `view:Settings` | — | G-131 |
| Alerts (an account needing credentials) | `alerts` | n/a | `alerts` | `view:Settings` | — | G-033 |
| Resumable listen imports | `import_start`, `import_list`, `import_get` | n/a | `start_import`, `imports`, `import` | — | — | G-158, G-131 |
| Hand a playlist over | `transfer_playlist` | n/a | `transfer_playlist` | — | — | G-133, G-131 |

## Why a table in a doc, not code
- The owner's third pain is docs vs reality. A table the tests read is a doc that can't drift.
- It is readable as the answer to "what is half-done?" without running anything.
- Prior art: the offline-plan table (CLIENT-CORE.md, `parity.rs`), the gap registry (`gaps.py`),
  and Rust's own `tests/ui` expectations. Kubernetes' API "feature gates" table and Firefox's
  `browser-compat-data` (MDN BCD, CC0) also keep a per-feature, per-platform support matrix as
  data checked in CI. That last one is the closest model: support is data, and tests compare it
  with reality.

_Written in session-013 — 2026-12-11 (design; the check is G-112's build)._
