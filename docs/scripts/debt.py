#!/usr/bin/env python3
"""debt.py: measure chorus's technical debt and ratchet it (no number may rise).

The owner (2026-12-11): "pay the debt before new features; measure it first". This script is the
measuring half [G-110]. It is static (reads sources, never builds), fast enough for every gate run.
Slow measurements (coverage, cargo-deny, cargo-machete, npm audit) are a separate --full pass that
records numbers in DEBT.md without ratcheting them yet, because they need tools and network.

  python3 docs/scripts/debt.py --write   # regenerate docs/reports/DEBT.md and lower the baseline where it fell
  python3 docs/scripts/debt.py --check   # gate: fail if any metric rose above docs/reports/debt-baseline.json
  python3 docs/scripts/debt.py --accept            # add a baseline for new metrics only
  python3 docs/scripts/debt.py --accept KEY [KEY …] # raise those metrics to today's numbers (a reason in the commit)
  A bare --accept never raises an existing metric: it once hid a new copied block behind a new metric.
  python3 docs/scripts/debt.py --full    # also run the slow tools (when installed) into DEBT.md

Every metric is a named Metric with a mandatory `why` (the explanation is part of the type, so a metric
can't be added without saying what it measures) and a list of locations, so DEBT.md shows where the
debt is, not only how much.
"""
from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rustscan import code_only  # noqa: E402 (a sibling script)

ROOT = Path(__file__).resolve().parents[2]
BASELINE = ROOT / "docs" / "reports" / "debt-baseline.json"
REPORT = ROOT / "docs" / "reports" / "DEBT.md"

# Thresholds: a function longer than this many lines, or a file longer than this, is debt.
LONG_FN = 80
LONG_FILE = 1000


@dataclass
class Metric:
    key: str          # stable id used in the baseline
    title: str
    why: str          # what it measures and why it is debt (mandatory)
    where: list[str] = field(default_factory=list)  # "path:line detail"

    @property
    def value(self) -> int:
        return len(self.where)


# Where our Rust is: the workspace, and the two apps, each a workspace of its own [G-453].
RUST_ROOTS = (ROOT / "crates", ROOT / "apps" / "chorus", ROOT / "apps" / "android")


def rust_sources() -> list[Path]:
    """Every Rust file we wrote: nothing built, nothing generated."""
    skip = {"target", "gen", "build", "node_modules"}
    return sorted(p for root in RUST_ROOTS for p in root.rglob("*.rs") if not skip & set(p.relative_to(ROOT).parts))


TEST_CFG = re.compile(r'#\[cfg\((test\)|any\(test\b|.*feature\s*=\s*"test)')


def out_of_line_test_modules() -> set[Path]:
    """Files of modules declared as `#[cfg(test…)] mod name;` (unit tests kept in their own file)."""
    found: set[Path] = set()
    for p in rust_sources():
        lines = p.read_text(errors="replace").splitlines()
        for i, line in enumerate(lines):
            if TEST_CFG.match(line.strip()):
                for nxt in lines[i + 1:i + 4]:
                    mt = re.match(r"\s*(pub(\([^)]*\))?\s+)?mod\s+(\w+)\s*;", nxt)
                    if mt:
                        base = p.parent if p.name in ("lib.rs", "main.rs", "mod.rs") else p.parent / p.stem
                        found |= {base / f"{mt.group(3)}.rs", base / mt.group(3) / "mod.rs"}
                        break
    return found


def rust_files(kind: str) -> list[Path]:
    """kind = 'src' (production code) or 'tests' (integration tests and benches)."""
    out, test_mods = [], out_of_line_test_modules()
    for p in rust_sources():
        rel = p.relative_to(ROOT).parts
        # Unit-test modules kept in their own file under src/ (`tests.rs`, `links_tests.rs`, `testing.rs`)
        # are test code too.
        in_tests = ("tests" in rel or "benches" in rel
                    or re.search(r"(^|_)tests?\.rs$|^testing\.rs$", rel[-1]) is not None
                    or p in test_mods)
        if (kind == "tests") == in_tests:
            out.append(p)
    return out


def rel(p: Path) -> str:
    return str(p.relative_to(ROOT))


def strip_cfg_test(lines: list[str]) -> list[tuple[int, str]]:
    """Lines of a src file outside `#[cfg(test)] mod … { … }` blocks (unit tests are test code)."""
    out, skip_depth, depth, pending = [], None, 0, False
    for n, line in enumerate(lines, 1):
        s = line.strip()
        # Test-only modules: `#[cfg(test)]`, `#[cfg(any(test, …))]`, `#[cfg(feature = "test…")]` helpers.
        if TEST_CFG.match(s):
            pending = True
        opens, closes = line.count("{"), line.count("}")
        if pending and re.match(r"(pub(\(crate\))?\s+)?mod\s+\w+\s*\{", s):
            skip_depth, pending = depth, False
        elif pending and s and not s.startswith(("#", "//")):
            pending = False
        if skip_depth is None:
            out.append((n, line))
        depth += opens - closes
        if skip_depth is not None and depth <= skip_depth:
            skip_depth = None
    return out


def measure() -> list[Metric]:
    src, tests = rust_files("src"), rust_files("tests")
    m_allow = Metric("clippy_allows", "Clippy/rustc allows in code",
                     "each `#[allow(...)]` / `#![allow(...)]` silences a lint the workspace turned on; "
                     "most hide a smell (too many lines, casts, unwraps). Test files count too.")
    m_todo = Metric("todos", "TODO / FIXME / XXX / HACK markers",
                    "unfinished work hidden in code instead of registered in docs/GAPS.md")
    m_ignored = Metric("ignored_tests", "Ignored tests", "`#[ignore]` tests never run in the gate")
    m_unwrap = Metric("unwraps_in_src", "unwrap()/expect() in production code",
                      "a panic path outside tests (the workspace warns on both; each one is allowed somewhere)")
    m_longfn = Metric("long_functions", f"Functions over {LONG_FN} lines (production code)",
                      "long functions mix responsibilities and are hard to test (owner: no spaghetti)")
    m_longfile = Metric("long_files", f"Files over {LONG_FILE} lines",
                        "big files collect unrelated code; split by responsibility")
    m_layers = Metric("layer_exemptions", "Layer exemptions (operations excused from a layer or a 2xx test)",
                      "entries of the `&[(op, why)]` exemption lists in the layering/parity tests: an API "
                      "operation client-core has no method for, or no test answers with 2xx [G-112]")
    m_testfiles = Metric("test_binaries", "Integration-test binaries (one per tests/*.rs)",
                         "each is a separate crate: 16–28 s to compile and ~140 MB on disk each "
                         "(REFACTOR-build-setup.md); the target is one binary per crate")

    allow_re = re.compile(r"#!?\[allow\(([^)]*)\)\]")
    todo_re = re.compile(r"//.*\b(TODO|FIXME|XXX|HACK)\b")
    fn_re = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?(const\s+)?(async\s+)?(unsafe\s+)?fn\s+(\w+)")

    for p in src + tests:
        text = p.read_text(errors="replace")
        lines = text.splitlines()
        for n, line in enumerate(lines, 1):
            for a in allow_re.finditer(line):
                m_allow.where.append(f"{rel(p)}:{n} {a.group(1).strip()}")
            if todo_re.search(line):
                m_todo.where.append(f"{rel(p)}:{n} {line.strip()[:90]}")
            if re.search(r"#\[ignore\b", line):
                m_ignored.where.append(f"{rel(p)}:{n}")
        if len(lines) > LONG_FILE:
            m_longfile.where.append(f"{rel(p)} {len(lines)} lines")

    for p in src:
        lines = p.read_text(errors="replace").splitlines()
        prod = strip_cfg_test(lines)
        for n, line in prod:
            if ".unwrap()" in line or re.search(r"\.expect\(\s*(\"|&format!)", line):
                if not line.strip().startswith("//"):  # also skips `///` doc examples
                    m_unwrap.where.append(f"{rel(p)}:{n}")
        # Function length: from the `fn` line to the line where braces balance again.
        # Braces inside strings and comments don't count (`b"}\n"` made a 9-line function 164 long).
        prod_lines, state = dict(prod), {}
        code = [code_only(line, state) for line in lines]
        i = 0
        while i < len(lines):
            mt = fn_re.match(lines[i])
            if mt and (i + 1) in prod_lines and not lines[i].rstrip().endswith(";"):
                depth, started, j = 0, False, i
                while j < len(lines):
                    depth += code[j].count("{") - code[j].count("}")
                    started = started or "{" in code[j]
                    if started and depth <= 0:
                        break
                    if not started and lines[j].rstrip().endswith(";"):
                        break  # a trait method declaration
                    j += 1
                length = j - i + 1
                if started and length > LONG_FN:
                    m_longfn.where.append(f"{rel(p)}:{i + 1} {mt.group(6)} ({length} lines)")
                i = j + 1 if started else i + 1
            else:
                i += 1

    # Exemption lists in the layering/parity tests: `const NAME: &[(&str, &str)] = &[ ("op", "why"), … ];`
    # Each entry is an operation a layer is excused from (client-core has no method for it, or no test
    # answers it with 2xx): feature-propagation debt [G-112] until a reason is a decision, not a gap.
    for t in sorted((ROOT / "crates").glob("*/tests/**/*.rs")):
        lines = t.read_text(errors="replace").splitlines()
        in_list = None
        for n, line in enumerate(lines, 1):
            mt = re.match(r"\s*(pub\s+)?(const|static)\s+(\w+)\s*:\s*&\[\(&str,\s*&str\)\]\s*=\s*&\[", line)
            if mt:
                # Only excuse lists are debt (EXEMPT, NO_2XX_…); ONLINE_ONLY and the like record
                # decisions (an operation that is online by design), not gaps.
                in_list = mt.group(3) if re.search(r"EXEMPT|NO_2XX", mt.group(3)) else None
                continue
            if in_list and line.strip().startswith("];"):
                in_list = None
            elif in_list and re.match(r'\s*\("', line):
                m_layers.where.append(f"{rel(t)}:{n} {in_list} {line.strip()[:80]}")

    for crate in sorted((ROOT / "crates").iterdir()):
        t = crate / "tests"
        if t.is_dir():
            bins = [p for p in t.glob("*.rs")] + [p / "main.rs" for p in t.iterdir() if (p / "main.rs").is_file()]
            for b in sorted(bins):
                m_testfiles.where.append(rel(b))

    # The feature-propagation matrix [G-112]: API operations with no row in CAPABILITIES.md yet.
    m_caps = Metric("capability_gaps", "API operations with no row in the capability matrix",
                    "a route nobody traced through Subsonic, client-core, the TUI and the web "
                    "(docs/design/CAPABILITIES.md; the test checks the rows that exist)")
    spec = json.loads((ROOT / "docs" / "api" / "openapi.json").read_text())
    ops = sorted({o["operationId"] for item in spec["paths"].values() for o in item.values()
                  if isinstance(o, dict) and "operationId" in o})
    caps = (ROOT / "docs" / "design" / "CAPABILITIES.md").read_text().split("## The matrix", 1)[-1]
    covered = set()
    for line in caps.splitlines():
        cells = [c.strip() for c in line.split("|")]
        if len(cells) == 9 and line.startswith("| ") and not line.startswith("| Feature"):
            covered |= set(cells[2].split("`")[1::2])
    m_caps.where = [op for op in ops if op not in covered]

    # The Kotlin app beside the web [G-448]: features the web has that the phone lacks, in full or in part.
    m_android = Metric("android_missing", "Web features the Kotlin app lacks (in full or in part)",
                       "docs/design/ANDROID.md §10, measured by docs/scripts/android_parity.py (docs/reports/ANDROID-PARITY.md)")
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import android_parity  # noqa: E402 (a sibling script)

    m_android.where = android_parity.unfinished()

    # Cohesion [G-236]: files whose functions fall into well-separated groups (docs/reports/COHESION.md).
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import cohesion  # noqa: E402 (a sibling script)

    m_split = Metric("split_candidates", "Files doing several unrelated jobs (cohesion split candidates)",
                     "functions that fall into groups sharing almost no calls, fields, types or tables, "
                     "far more than chance gives: each group is a module waiting to be cut out "
                     "(docs/scripts/cohesion.py; the groups are in docs/reports/COHESION.md)")
    for r in sorted((r for r in cohesion.measure() if r.split), key=lambda r: -r.lines):
        m_split.where.append(f"{r.file} {r.lines} lines, {len(r.big())} big groups, z = {r.z:.1f}")

    # Copied code [G-237]: jscpd clones in production code (docs/reports/DUPLICATES.md).
    import duplicates  # noqa: E402 (a sibling script)

    m_dupes = Metric("duplicate_blocks", "Copied blocks in production code (jscpd clones)",
                     "the same 50+ tokens written twice: a fix made in one copy misses the other; each is a "
                     "shared helper waiting to be written (docs/scripts/duplicates.py; both places in "
                     "docs/reports/DUPLICATES.md; generated files and migrations are skipped, test code is counted apart)")
    clones, _ = duplicates.measure()
    m_dupes.where = [f"{c.a} = {c.b} ({c.lines} lines)" for c in clones if not c.test]

    # Unused public functions: rustc's dead_code stops at `pub` (docs/reports/UNUSED.md).
    import unused  # noqa: E402 (a sibling script)

    dead, test_only = unused.measure()
    m_unused = Metric("unused_pub_fns", "Public functions nothing in the workspace names",
                      "dead code rustc cannot see because it is `pub`: delete it or narrow its visibility "
                      "(docs/scripts/unused.py, by name, so it can miss some but should not flag live code)")
    m_unused.where = [f"{f.key} {f.file}:{f.start}" for f in dead]
    m_testonly = Metric("test_only_pub_fns", "Public functions only tests call",
                        "production API that exists for tests, or a feature built below the UI and never "
                        "wired up (in client-core: a TUI screen not written yet)")
    m_testonly.where = [f"{f.key} {f.file}:{f.start}" for f in test_only]

    # Cyclomatic complexity [G-241] (docs/reports/COMPLEXITY.md).
    import complexity  # noqa: E402 (a sibling script)

    m_ccn = Metric("complex_functions", f"Functions with cyclomatic complexity over {complexity.LIMIT}",
                   "more independent paths than tests usually cover; decisions that belong in separate "
                   "functions (docs/scripts/complexity.py, lizard's counting rules)")
    m_ccn.where = [f"{f.key} {f.file}:{f.start} (CCN {c})" for c, f in complexity.measure() if c > complexity.LIMIT]

    # What exists and nothing uses or tries (docs/reports/STATUS.md).
    import drift  # noqa: E402 (a sibling script)

    m_idle = Metric("idle_schema", "Tables and columns the code doesn't use",
                    "kept ready for a later feature (each with its gap); they can be wrong without anybody noticing "
                    "(docs/scripts/drift.py)")
    m_idle.where = sorted(drift.RESERVED_TABLES.keys() | drift.RESERVED_COLUMNS.keys())
    m_untried = Metric("untested_operations", "API operations no test reaches with a good answer",
                       "a route that can break without a test failing (docs/scripts/drift.py)")
    m_untried.where = drift.untested(drift.operations())

    return [m_allow, m_todo, m_ignored, m_unwrap, m_longfn, m_longfile, m_layers, m_testfiles, m_caps, m_android, m_split, m_dupes,
            m_unused, m_testonly, m_ccn, m_idle, m_untried]


def full_measurements() -> list[str]:
    """Slow tools: recorded in DEBT.md, not ratcheted. Each says plainly when it could not run."""
    out = []

    def run(name: str, cmd: list[str], cwd: Path = ROOT) -> None:
        if not shutil.which(cmd[0]) and not (cmd[0] == "cargo" and shutil.which(f"cargo-{cmd[1]}")):
            out.append(f"- **{name}:** not run ({cmd[0] if cmd[0] != 'cargo' else 'cargo-' + cmd[1]} not installed)")
            return
        print(f"debt: running {name}: {' '.join(cmd)}", file=sys.stderr)
        r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
        tail = (r.stdout + r.stderr).strip().splitlines()[-15:]
        out.append(f"- **{name}** (exit {r.returncode}):\n  ```\n  " + "\n  ".join(tail) + "\n  ```")

    run("cargo-deny (advisories, licences, bans, sources)", ["cargo", "deny", "check"])
    run("cargo-machete (unused dependencies)", ["cargo", "machete"])
    if (ROOT / "web" / "package.json").exists():
        run("npm audit (web)", ["npm", "audit", "--omit=dev"], ROOT / "web")
    return out


def render(metrics: list[Metric], base: dict[str, int], full: list[str] | None) -> str:
    lines = [
        "# Technical debt (generated)",
        "",
        "Generated by `docs/scripts/debt.py --write`; do not edit by hand. The gate runs `debt.py --check`:",
        "**no number may rise** above `docs/reports/debt-baseline.json` (owner, 2026-12-11: measure the debt, ratchet",
        "it, pay it before new features). When a number falls, `--write` lowers the baseline with it.",
        "",
        "| Metric | Now | Baseline | Why it is debt |",
        "|---|---:|---:|---|",
    ]
    for m in metrics:
        lines.append(f"| {m.title} | {m.value} | {base.get(m.key, '—')} | {m.why} |")
    lines += ["", "Not measured here (yet): test coverage (cargo-llvm-cov),",
              "operations missing from the Subsonic parity list, fmt",
              "drift (the gate's rustfmt stage already fails on any).", ""]
    if full is not None:
        lines += ["## Slow tools (`--full`, not ratcheted)", ""] + full + [""]
    lines += ["## Where", ""]
    for m in metrics:
        lines += [f"### {m.title} ({m.value})", ""]
        if not m.where:
            lines += ["None.", ""]
            continue
        # Summaries for the big lists: per file counts first, then every location.
        per_file: dict[str, int] = {}
        for w in m.where:
            per_file[w.split(":")[0].split(" ")[0]] = per_file.get(w.split(":")[0].split(" ")[0], 0) + 1
        if len(m.where) > 15:
            lines += ["| File | Count |", "|---|---:|"]
            lines += [f"| `{f}` | {c} |" for f, c in sorted(per_file.items(), key=lambda kv: -kv[1])]
            lines += ["", "<details><summary>every location</summary>", ""]
        lines += [f"- `{w}`" for w in m.where]
        if len(m.where) > 15:
            lines += ["", "</details>"]
        lines.append("")
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--check", action="store_true")
    g.add_argument("--write", action="store_true")
    g.add_argument("--accept", nargs="*", metavar="KEY", help="metrics to raise; none: only add new metrics")
    ap.add_argument("--full", action="store_true", help="with --write: also run the slow tools")
    a = ap.parse_args()

    metrics = measure()
    now = {m.key: m.value for m in metrics}
    base = json.loads(BASELINE.read_text()) if BASELINE.exists() else {}

    if a.check:
        rose = [(k, base[k], v) for k, v in now.items() if k in base and v > base[k]]
        missing = [k for k in now if k not in base]
        for m in metrics:
            print(f"debt: {m.key:22} {m.value:5}  (baseline {base.get(m.key, '—')})")
        if missing:
            print(f"debt: FAIL: metrics without a baseline: {missing} (run --accept)")
            return 1
        if rose:
            for k, b, v in rose:
                print(f"debt: FAIL: {k} rose {b} → {v}; pay it back, or --accept {k} with a reason in the commit")
            return 1
        print("debt: ok (nothing rose)")
        return 0

    raise_ = set(a.accept or [])
    if unknown := raise_ - now.keys():
        print(f"debt: unknown metric(s) {sorted(unknown)}; known: {sorted(now)}", file=sys.stderr)
        return 2
    # Lower where it fell; a new metric takes today's number; only a named metric may rise.
    new_base = {k: v if k not in base or k in raise_ else min(v, base[k]) for k, v in now.items()}
    for k, v in now.items():
        if k in base and v > new_base[k]:
            print(f"debt: {k} rose {base[k]} → {v}: baseline kept; the gate will fail", file=sys.stderr)
    BASELINE.write_text(json.dumps(new_base, indent=2, sort_keys=True) + "\n")
    full = full_measurements() if a.full else None
    REPORT.write_text(render(metrics, new_base, full))
    print(f"debt: wrote {rel(REPORT)} and {rel(BASELINE)}: " + ", ".join(f"{k}={v}" for k, v in now.items()))
    return 0


if __name__ == "__main__":
    sys.exit(main())
