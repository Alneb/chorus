#!/usr/bin/env python3
"""coupling.py: files that change together, and the hotspots, from git history [G-238].

The owner (2026-12-11, session 014) asked for scripts measuring cohesion, debt and gaps; this one
reads behaviour, not structure. Two analyses from Adam Tornhill's code-maat ("Your Code as a Crime
Scene", 2015), reimplemented from their description (code-maat is GPL-3 Clojure; no code copied):

  - **Change coupling**: for two files, degree = commits touching both / the average of their own
    commit counts. Kept when both have MIN_REVS+ commits, they share MIN_SHARED+, and the degree is
    MIN_DEGREE+. Commits touching more than MAX_CHANGESET source files are skipped (renames, formats,
    sweeping refactors couple everything with everything). The pairs that matter cross a boundary
    (two crates, or the server and a client): a change that always needs both is a missing
    abstraction, or a contract the type system doesn't hold.
  - **Hotspots**: commits × lines. A long file that also changes often is where debt costs most.

Only source files (crates/*/src, crates/*/tests, web/src); generated files skipped by header.

  python3 docs/scripts/coupling.py            # summary + the top pairs and hotspots
  python3 docs/scripts/coupling.py --write    # also regenerate docs/reports/COUPLING.md
"""

from __future__ import annotations

import subprocess
import sys
from dataclasses import dataclass
from itertools import combinations
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from duplicates import GENERATED  # noqa: E402
from rustscan import ROOT  # noqa: E402

OUT = ROOT / "docs/reports/COUPLING.md"
MIN_REVS = 5
MIN_SHARED = 5
MIN_DEGREE = 0.5
MAX_CHANGESET = 30  # code-maat's default
TOP = 40


def is_source(path: str) -> bool:
    if not (path.startswith("crates/") or path.startswith("web/src/")):
        return False
    if not path.endswith((".rs", ".ts", ".svelte")) or "/tests/data/" in path:
        return False
    p = ROOT / path
    if not p.is_file():  # deleted or renamed since: its history no longer matters here
        return False
    with p.open(errors="replace") as fh:
        head = "".join(next(fh, "") for _ in range(3))
    return not GENERATED.search(head)


def commits() -> list[list[str]]:
    out = subprocess.run(["git", "log", "--no-merges", "--name-only", "--format=@@%h"], cwd=ROOT,
                         capture_output=True, text=True, check=True).stdout
    sets: list[list[str]] = []
    for block in out.split("@@")[1:]:
        files = [l for l in block.splitlines()[1:] if l.strip()]
        sets.append(files)
    return sets


def area(path: str) -> str:
    """The boundary a file sits in: its crate, or `web`."""
    parts = path.split("/")
    return parts[1] if parts[0] == "crates" else "web"


@dataclass
class Pair:
    a: str
    b: str
    shared: int
    revs_a: int
    revs_b: int

    @property
    def degree(self) -> float:
        return self.shared / ((self.revs_a + self.revs_b) / 2)

    @property
    def cross(self) -> bool:
        return area(self.a) != area(self.b)


def measure() -> tuple[list[Pair], list[tuple[str, int, int]], dict]:
    src_cache: dict[str, bool] = {}

    def src(p: str) -> bool:
        if p not in src_cache:
            src_cache[p] = is_source(p)
        return src_cache[p]

    revs: dict[str, int] = {}
    shared: dict[tuple[str, str], int] = {}
    total = skipped = 0
    for files in commits():
        files = sorted({f for f in files if src(f)})
        if not files:
            continue
        total += 1
        for f in files:
            revs[f] = revs.get(f, 0) + 1
        if len(files) > MAX_CHANGESET:
            skipped += 1
            continue
        for a, b in combinations(files, 2):
            shared[(a, b)] = shared.get((a, b), 0) + 1
    pairs = [
        Pair(a, b, n, revs[a], revs[b])
        for (a, b), n in shared.items()
        if n >= MIN_SHARED and revs[a] >= MIN_REVS and revs[b] >= MIN_REVS
    ]
    pairs = [p for p in pairs if p.degree >= MIN_DEGREE]
    pairs.sort(key=lambda p: (-p.cross, -p.degree, -p.shared, p.a))
    hot = []
    for f, n in revs.items():
        lines = len((ROOT / f).read_text(errors="replace").splitlines())
        hot.append((f, n, lines))
    hot.sort(key=lambda h: -(h[1] * h[2]))
    stats = {"commits": total, "skipped": skipped, "files": len(revs), "pairs": len(pairs),
             "cross": sum(1 for p in pairs if p.cross)}
    return pairs, hot, stats


def summary(s: dict) -> list[str]:
    return [
        f"- {s['commits']} commits touching source files ({s['skipped']} skipped as over {MAX_CHANGESET} files), "
        f"{s['files']} files",
        f"- coupled pairs (≥ {MIN_SHARED} shared commits, degree ≥ {MIN_DEGREE:.0%}): **{s['pairs']}**, "
        f"of them across a crate or client boundary: **{s['cross']}**",
    ]


def pair_row(p: Pair) -> str:
    return f"| `{p.a}` | `{p.b}` | {p.shared} | {p.revs_a} / {p.revs_b} | {p.degree:.0%} |"


def render(pairs: list[Pair], hot: list[tuple[str, int, int]], s: dict) -> str:
    cross = [p for p in pairs if p.cross]
    inner = [p for p in pairs if not p.cross]
    return "\n".join(
        [
            "# Coupling: files that change together, and hotspots",
            "",
            "_Generated by `docs/scripts/coupling.py --write` from git history; do not edit by hand. Method:",
            "code-maat's change coupling and hotspots (Tornhill), described in the script._",
            "",
            "## Summary",
            *summary(s),
            "",
            "**Degree** = commits touching both / the average of each file's commits. A cross-boundary pair",
            "that always changes together is a missing abstraction or a contract the types don't hold",
            "(a route and its client call, a row type and its wire type). Within one crate it is often",
            "just a file split along the wrong line. Expected here: one feature's layers (store → services →",
            "api → wire) change together by design; a pair is a finding when no shared type links them.",
            "Not ratcheted (history only grows); read it before a refactor.",
            "",
            f"## Across a crate or client boundary ({len(cross)})",
            "| File | Changes with | Shared | Commits each | Degree |",
            "|---|---|---|---|---|",
            *[pair_row(p) for p in cross[:TOP]],
            "",
            f"## Within one crate (top {min(TOP, len(inner))} of {len(inner)})",
            "| File | Changes with | Shared | Commits each | Degree |",
            "|---|---|---|---|---|",
            *[pair_row(p) for p in inner[:TOP]],
            "",
            f"## Hotspots: commits × lines (top {TOP})",
            "| File | Commits | Lines | Score |",
            "|---|---|---|---|",
            *[f"| `{f}` | {n} | {l} | {n * l:,} |" for f, n, l in hot[:TOP]],
            "",
        ]
    )


def main() -> int:
    pairs, hot, s = measure()
    print("\n".join(summary(s)))
    for p in [p for p in pairs if p.cross][:15]:
        print(f"  {p.degree:4.0%} {p.shared:3}  {p.a}  ~  {p.b}")
    print("hotspots:")
    for f, n, l in hot[:10]:
        print(f"  {n:4} commits {l:5} lines  {f}")
    if "--write" in sys.argv:
        OUT.write_text(render(pairs, hot, s))
        print(f"wrote {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
