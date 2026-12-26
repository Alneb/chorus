#!/usr/bin/env python3
"""duplicates.py: copied code, measured by jscpd [G-237].

The owner (2026-12-11, session 014) asked for scripts that measure debt; session 014 had found a
copied date function by hand. jscpd (MIT, pinned in docs/scripts/jscpd/, owner's choice in session
015 over a home-made finder) finds token-identical blocks across Rust, TypeScript, Svelte and the
scripts; this script runs it, sorts each clone into production or test code (rustscan.py knows the
`#[cfg(test)]` spans; `tests/` and `*.test.ts` are test files), and reports:
  - every clone in production code, largest first, with both places: each one is a shared helper
    waiting to be written;
  - test-code clones as a count per file (setup boilerplate is cheaper to tolerate there).
debt.py ratchets the number of production clones (`duplicate_blocks`).

  python3 docs/scripts/duplicates.py            # summary + production clones
  python3 docs/scripts/duplicates.py --write    # also write target/reports/DUPLICATES.md
  python3 docs/scripts/duplicates.py --count    # the production clone count

Needs `npm --prefix docs/scripts/jscpd ci` once (the gate and CI do it).
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from functools import cache
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rustscan import ROOT, scan_file, report_path  # noqa: E402

JSCPD = ROOT / "docs/scripts/jscpd/node_modules/.bin/jscpd"
OUT = report_path("DUPLICATES.md")
TREES = ["crates", "apps/chorus/src", "apps/android/core/src", "web/src", "docs/scripts"]
IGNORE = ["**/target/**", "**/node_modules/**", "**/tests/data/**", "**/*.json", "**/*.md", "**/*.lock",
          "**/migrations/**"]  # migrations are immutable history: a copy there is not fixable
# jscpd's default. Measured in session 015: the 50 extra clones between 50 and 69 tokens are real
# (store queries, journal, mirror, jspf/xspf), not signature-sized coincidences.
MIN_TOKENS = 50


@dataclass
class Place:
    file: str  # repo-relative
    start: int
    end: int

    def __str__(self) -> str:
        return f"{self.file}:{self.start}-{self.end}"


@dataclass
class Clone:
    a: Place
    b: Place
    lines: int
    tokens: int
    fmt: str
    test: bool  # either side is test code

    def lead(self) -> str:
        return f"{self.lines:4} lines {self.tokens:5} tokens  {self.a}  =  {self.b}"


@cache
def test_spans(path: str) -> tuple[bool, tuple[tuple[int, int], ...]]:
    """(whole file is test code, the line spans of test functions)."""
    p = ROOT / path
    if ("/tests/" in f"/{path}" or p.name in ("tests.rs", "test_util.rs") or p.name.endswith(("_tests.rs", ".test.ts", ".spec.ts"))
            or p.name.startswith("test_")):
        return True, ()
    if p.suffix != ".rs":
        return False, ()
    return False, tuple((f.start, f.end) for f in scan_file(p).fns if f.test)


def is_test(pl: Place) -> bool:
    whole, spans = test_spans(pl.file)
    return whole or any(s <= pl.start <= e for s, e in spans)


GENERATED = re.compile(r"\b(generated|@generated)\b.*\bdo not edit\b|\bauto-?generated\b", re.I)
SOURCE_EXT = (".rs", ".ts", ".svelte", ".js", ".mjs", ".py", ".sh")


def generated_files() -> list[str]:
    """Files whose first lines say they are generated (a shape, not a list): their repetition is
    the generator's, not ours."""
    out = []
    for t in TREES:
        for p in sorted((ROOT / t).rglob("*")):
            if p.suffix in SOURCE_EXT and p.is_file() and "node_modules" not in p.parts and "target" not in p.parts:
                with p.open(errors="replace") as fh:
                    head = "".join(next(fh, "") for _ in range(3))
                if GENERATED.search(head):
                    out.append(str(p.relative_to(ROOT)))
    return out


def run_jscpd() -> dict:
    if not JSCPD.exists():
        sys.exit("duplicates: jscpd missing; run: npm --prefix docs/scripts/jscpd ci")
    with tempfile.TemporaryDirectory() as out:
        cmd = [str(JSCPD), "--silent", "--reporters", "json", "--output", out,
               "--min-tokens", str(MIN_TOKENS), "--ignore", ",".join(IGNORE + generated_files()), *TREES]
        res = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)
        report = Path(out) / "jscpd-report.json"
        if res.returncode != 0 or not report.exists():
            sys.exit(f"duplicates: jscpd failed ({res.returncode}): {res.stderr.strip() or res.stdout.strip()}")
        return json.loads(report.read_text())


def place(side: dict) -> Place:
    name = side["name"]
    # jscpd names files relative to the tree it was given (`chorus-api/src/x.rs`): find the tree.
    rel = next((f"{t}/{name}" for t in TREES if (ROOT / t / name).exists()), name)
    return Place(rel, side["startLoc"]["line"], side["endLoc"]["line"])


def measure() -> tuple[list[Clone], dict]:
    data = run_jscpd()
    clones = []
    for d in data["duplicates"]:
        a, b = place(d["firstFile"]), place(d["secondFile"])
        clones.append(Clone(a, b, d["lines"], d["tokens"], d["format"], is_test(a) or is_test(b)))
    clones.sort(key=lambda c: (-c.lines, str(c.a)))
    return clones, data["statistics"]["total"]


def summary(clones: list[Clone], total: dict) -> list[str]:
    prod = [c for c in clones if not c.test]
    return [
        f"- jscpd: **{total['clones']} clones**, {total['duplicatedLines']:,} duplicated lines of "
        f"{total['lines']:,} ({total['percentage']:.1f} %), {total['sources']} files, min {MIN_TOKENS} tokens",
        f"- in production code: **{len(prod)} clones**, {sum(c.lines for c in prod):,} lines (ratcheted: `duplicate_blocks`)",
        f"- in test code: {len(clones) - len(prod)} clones, {sum(c.lines for c in clones if c.test):,} lines",
    ]


def render(clones: list[Clone], total: dict) -> str:
    prod = [c for c in clones if not c.test]
    rows = [f"| {c.lines} | {c.tokens} | {c.fmt} | `{c.a}` | `{c.b}` |" for c in prod]
    per_file: dict[str, int] = {}
    for c in clones:
        if c.test:
            for pl in (c.a, c.b):
                per_file[pl.file] = per_file.get(pl.file, 0) + 1
    test_rows = [f"| `{f}` | {n} |" for f, n in sorted(per_file.items(), key=lambda x: (-x[1], x[0]))]
    return "\n".join(
        [
            "# Duplicates: copied code",
            "",
            "_Generated by `docs/scripts/duplicates.py --write` (jscpd, pinned in `docs/scripts/jscpd/`); do",
            "not edit by hand. The ratchet: [DEBT.md](DEBT.md)._",
            "",
            "## Summary",
            *summary(clones, total),
            "",
            "A clone is a token-identical block (identifiers and literals included) found twice. Each",
            "production clone below is a shared helper waiting to be written; the count may only fall.",
            "",
            f"## Production code ({len(prod)})",
            "| Lines | Tokens | Format | First | Second |",
            "|---|---|---|---|---|",
            *rows,
            "",
            f"## Test code: clones per file ({len(clones) - len(prod)} clones)",
            "| File | Clones |",
            "|---|---|",
            *test_rows,
            "",
        ]
    )


def main() -> int:
    clones, total = measure()
    if "--count" in sys.argv:
        print(sum(1 for c in clones if not c.test))
        return 0
    print("\n".join(summary(clones, total)))
    for c in clones:
        if not c.test:
            print("  " + c.lead())
    if "--write" in sys.argv:
        OUT.write_text(render(clones, total))
        print(f"wrote {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
