#!/usr/bin/env bash
# gate.sh: chorus's quality gate. Run before every commit; a milestone is done only when it passes.
#
#   bash docs/scripts/gate.sh          # everything available
#   bash docs/scripts/gate.sh rust     # only the Rust stages
#   bash docs/scripts/gate.sh docs     # only the docs checks (the gap registry)
#
# Each stage is named and logged; the script stops at the first failing stage and says which.
# Stages for the web UI (strict TS, eslint, svelte-check) and Android (gradlew check) switch on
# automatically once web/package.json and android/gradlew exist (milestones M7 and M11).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(git -C "$here" rev-parse --show-toplevel)"
cd "$root"
only="${1:-all}"

stage() { printf '\n== gate: %s\n' "$1"; }

if [[ "$only" == all || "$only" == docs ]]; then
  stage "docs: every gap marker in the design docs has a registry id (docs/GAPS.md)"
  python3 "$here/gaps.py" --self-test
  python3 "$here/gaps.py" --check
  stage "normaliser: the Python ports agree with the Rust rules (METADATA.md §6.1)"
  python3 "$here/normal.py" --self-test
  python3 "$here/normal.py" --check
  stage "metadata report: its numbers, its aggregates-only output, its policy mirror (MD1.9)"
  python3 "$here/test_metadata_report.py" -q
  stage "debt ratchet: no debt number may rise above docs/debt-baseline.json (docs/DEBT.md)"
  python3 "$here/cohesion.py" --self-test
  [[ -x "$here/jscpd/node_modules/.bin/jscpd" ]] || npm --prefix "$here/jscpd" ci --no-audit --no-fund
  python3 "$here/debt.py" --check
fi

if [[ "$only" == all || "$only" == rust ]]; then
  stage "rustfmt (formatting is not a matter of taste here)"
  cargo fmt --all -- --check
  stage "clippy, all targets, pedantic, warnings are errors"
  cargo clippy --workspace --all-targets -- -D warnings
  stage "tests (unit + property tests)"
  cargo test --workspace   # includes chorus-api's openapi test: docs/api/openapi.json must match the code
  stage "sqlx offline data matches the queries and migrations (.sqlx/)"
  bash "$here/sqlx-prepare.sh" --check
fi

if [[ "$only" == all || "$only" == web ]] && [[ -f web/package.json ]]; then
  stage "web: the generated API client matches docs/api/openapi.json"
  (cd web && npm run --silent gen:api -- --check)
  stage "web: svelte-check (fail on warnings), eslint strict-type-checked"
  (cd web && npm run --silent check && npm run --silent lint)
  stage "web: the rules shared with the other clients give the same answers (view-examples.json)"
  (cd web && npm run --silent test)
  stage "web: every theme is readable, light and dark (docs/design/STYLE.md)"
  node web/scripts/check-contrast.mjs
fi

if [[ "$only" == all || "$only" == android ]] && [[ -x android/gradlew ]]; then
  stage "android: gradlew check"
  (cd android && ./gradlew check)
fi

printf '\n== gate: PASS\n'
