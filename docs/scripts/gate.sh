#!/usr/bin/env bash
# gate.sh: chorus's quality gate. Run before every commit; a milestone is done only when it passes.
#
#   bash docs/scripts/gate.sh          # everything available
#   bash docs/scripts/gate.sh rust     # only the Rust stages; CI runs them side by side, each on a machine of its own:
#                                      # rust-lint, rust-sqlx, rust-tests-store, rust-tests-services, rust-tests-rest
#   bash docs/scripts/gate.sh docs     # only the docs checks (the gap registry)
#   GATE_ALL=1 bash …/gate.sh rust     # go on after a failing Rust stage, fail at the end (CI's work branches)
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
failed=()
# A stage's command. With GATE_ALL a failure is noted and the next stage still runs.
run() {
  "$@" && return
  [[ -n "${GATE_ALL:-}" ]] || exit 1
  failed+=("$*")
}

if [[ "$only" == all || "$only" == docs ]]; then
  # Each only reads the tree, so they run side by side; what they say comes in this order.
  [[ -x "$here/jscpd/node_modules/.bin/jscpd" ]] || npm --prefix "$here/jscpd" ci --no-audit --no-fund
  said="$(mktemp -d)"
  trap 'rm -rf -- "$said"' EXIT
  checks=()
  check() { # check TITLE 'COMMANDS'
    local n=${#checks[@]}
    checks+=("$1")
    (here="$here" bash -euo pipefail -c "$2" >"$said/$n" 2>&1 && echo 0 >"$said/$n.code" || echo 1 >"$said/$n.code") &
  }
  check "docs: every gap marker in the design docs has a registry id (docs/GAPS.md)" \
    'python3 "$here/gaps.py" --self-test; python3 "$here/gaps.py" --check'
  check "drift: the schema, the API, the web, the tests and the documents agree (docs/reports/STATUS.md)" \
    'python3 "$here/drift.py" --check'
  check "the Kotlin app beside the web: ANDROID.md §10 is whole and true (docs/reports/ANDROID-PARITY.md)" \
    'python3 "$here/android_parity.py" --check'
  check "the Kotlin app's themes are the web's (docs/design/STYLE.md §3)" \
    'python3 "$here/themes.py" --check'
  check "the stream helper's own tests (extract/, no network)" \
    'PYTHONPATH=extract/src python3 -m unittest discover -s extract/tests'
  check "normaliser: the Python ports agree with the Rust rules (METADATA.md §6.1)" \
    'python3 "$here/normal.py" --self-test; python3 "$here/normal.py" --check'
  check "metadata report: its numbers, its aggregates-only output, its policy mirror (MD1.9)" \
    'python3 "$here/test_metadata_report.py" -q'
  check "what GitHub leaves out as passed already: which files count for which check" \
    'python3 "$here/passed.py" --self-test'
  check "the map of music: its update, on made-up data" \
    'python3 -m unittest docs/scripts/test_music_map.py'
  check "debt ratchet: no debt number may rise above docs/reports/debt-baseline.json" \
    'python3 "$here/cohesion.py" --self-test; python3 "$here/debt.py" --check'
  check "queries: none reads a growing table whole or sorts it in memory, but those listed (docs/reports/query-plans.json)" \
    'python3 "$here/queryplan.py" --self-test; python3 "$here/queryplan.py" --check'
  wait
  bad=0
  for n in "${!checks[@]}"; do
    stage "${checks[n]}"
    cat "$said/$n"
    [[ "$(cat "$said/$n.code")" == 0 ]] || { bad=1; printf '== gate: this one FAILED\n'; }
  done
  ((bad)) && exit 1
fi

if [[ "$only" == all || "$only" == rust || "$only" == rust-lint ]]; then
  stage "rustfmt (formatting is not a matter of taste here)"
  run cargo fmt --all -- --check
  run cargo fmt --manifest-path apps/chorus/Cargo.toml -- --check
  run cargo fmt --manifest-path apps/android/Cargo.toml --all -- --check
  stage "clippy, all targets, pedantic, warnings are errors"
  run cargo clippy --workspace --all-targets ${GATE_ALL:+--keep-going} -- -D warnings
fi

# The two crates with the most tests, and all the others: whatever is new is among those. By itself a crate lacks the
# features the others ask of it, and the tests behind them: hence all of them.
case "$only" in
  all | rust) crates=(--workspace) ;;
  rust-tests-store) crates=(-p chorus-store --all-features) ;;
  rust-tests-services) crates=(-p chorus-services --all-features) ;;
  rust-tests-rest) crates=(--workspace --exclude chorus-store --exclude chorus-services) ;;
  *) crates=() ;;
esac
if ((${#crates[@]})); then
  stage "tests (unit + property tests)"
  run cargo test "${crates[@]}" ${GATE_ALL:+--no-fail-fast}   # includes chorus-api's openapi test: docs/api/openapi.json must match the code
fi

if [[ "$only" == all || "$only" == rust || "$only" == rust-sqlx ]]; then
  stage "sqlx offline data matches the queries and migrations (.sqlx/)"
  run bash "$here/sqlx-prepare.sh" --check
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

if ((${#failed[@]})); then
  printf '\n== gate: FAILED: %s\n' "${failed[@]}"
  exit 1
fi
printf '\n== gate: PASS\n'
