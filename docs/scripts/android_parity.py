#!/usr/bin/env python3
"""android_parity.py: how far is the Kotlin app from the web? (docs/design/ANDROID.md §10)

    python3 docs/scripts/android_parity.py --check   # the gate: the table is whole and true, the report current
    python3 docs/scripts/android_parity.py --write   # write docs/reports/ANDROID-PARITY.md

The yardstick is the capability matrix (docs/design/CAPABILITIES.md): every feature with a Web cell has
one row in ANDROID.md §10, in the same words. Its Android cell is one of:

* names in backticks: functions that do it, each a Kotlin `fun` under apps/android/app/src/main or a
  Rust `fn` under apps/android/core/src (checked: a name that went away fails);
* `—`: missing, with a registered gap;
* `web only: <why>`: left to the web on purpose.

Names with a gap are partial. debt.py counts the missing and partial rows (`android_missing`), and that
number may only fall.
"""

from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PAGE = ROOT / "docs" / "reports" / "ANDROID-PARITY.md"
TABLE = "## 10. Parity with the web"


@dataclass
class Row:
    feature: str
    names: list[str]
    web_only: str
    gaps: list[str]
    left: str

    @property
    def state(self) -> str:
        if self.web_only:
            return "web only"
        if not self.names:
            return "missing"
        return "partial" if self.gaps else "done"


def web_features() -> list[str]:
    """The matrix's features that the web has, in its order."""
    matrix = (ROOT / "docs/design/CAPABILITIES.md").read_text().split("## The matrix", 1)[-1]
    out = []
    for line in matrix.splitlines():
        c = [x.strip() for x in line.split("|")]
        if len(c) == 9 and not line.startswith(("| Feature", "|---")):
            if c[6] not in ("", "—") and not c[6].startswith("n/a"):
                out.append(c[1])
    return out


def rows() -> list[Row]:
    text = (ROOT / "docs/design/ANDROID.md").read_text()
    if TABLE not in text:
        return []
    out = []
    for line in text.split(TABLE, 1)[1].split("\n## ", 1)[0].splitlines():
        c = [x.strip() for x in line.split("|")]
        if len(c) != 6 or line.startswith(("| Feature", "|---")):
            continue
        android = c[2]
        web_only = android.removeprefix("web only:").strip() if android.startswith("web only:") else ""
        names = [] if web_only else android.split("`")[1::2]
        out.append(Row(c[1], names, web_only, re.findall(r"G-\d+", c[3]), c[4]))
    return out


def defined() -> set[str]:
    """Every function the Kotlin app and its Rust core define."""
    names: set[str] = set()
    for f in (ROOT / "apps/android/app/src/main").rglob("*.kt"):
        names |= set(re.findall(r"\bfun\s+(?:[\w.<>]+\.)?(\w+)\s*\(", f.read_text()))
    for f in (ROOT / "apps/android/core/src").rglob("*.rs"):
        names |= set(re.findall(r"\bfn\s+(\w+)", f.read_text()))
    return names


def registered() -> set[str]:
    lines = (ROOT / "docs/GAPS.md").read_text().splitlines()
    return {m.group(1) for line in lines if (m := re.match(r"\|\s*(G-\d+)\s*\|", line))}


def problems(table: list[Row], features: list[str]) -> list[str]:
    out = []
    have = {r.feature for r in table}
    out += [f"no row for the web's feature: {f}" for f in features if f not in have]
    out += [f"a row the matrix doesn't have (renamed?): {r.feature}" for r in table if r.feature not in features]
    seen: set[str] = set()
    out += [f"two rows for: {r.feature}" for r in table if r.feature in seen or seen.add(r.feature)]
    there, gaps = defined(), registered()
    for r in table:
        out += [f"{r.feature}: `{n}` is not a function of the Kotlin app or its core" for n in r.names if n not in there]
        out += [f"{r.feature}: {g} is not in docs/GAPS.md" for g in r.gaps if g not in gaps]
        if r.state == "missing" and not r.gaps:
            out.append(f"{r.feature}: missing without a gap")
        if r.state == "partial" and not r.left:
            out.append(f"{r.feature}: partial, but what is left isn't said")
    return out


def page(table: list[Row]) -> str:
    count = {s: [r for r in table if r.state == s] for s in ("done", "partial", "missing", "web only")}
    meant = len(table) - len(count["web only"])
    score = (len(count["done"]) + len(count["partial"]) / 2) / meant * 100 if meant else 0
    lines = [
        "# The Kotlin app beside the web",
        "",
        "Written by `docs/scripts/android_parity.py --write` from [ANDROID.md §10](../design/ANDROID.md); do not edit by hand.",
        "The yardstick is every feature the web has in the [capability matrix](../design/CAPABILITIES.md).",
        "",
        f"**{score:.0f} %** of what the phone should do (a partial feature counts half): "
        f"{len(count['done'])} done, {len(count['partial'])} partial, {len(count['missing'])} missing, "
        f"of {meant}; and {len(count['web only'])} left to the web on purpose.",
        "",
    ]
    for state, title in (("missing", "Missing"), ("partial", "Partial"), ("done", "Done"), ("web only", "Left to the web")):
        lines += [f"## {title} ({len(count[state])})", ""]
        for r in count[state]:
            extra = f": {r.left}" if r.left else (f" ({r.web_only})" if r.web_only else "")
            names = f" — {', '.join(f'`{n}`' for n in r.names)}" if r.names else ""
            lines.append(f"- {r.feature}{names}{extra}")
        lines.append("")
    return "\n".join(lines)


def unfinished() -> list[str]:
    """For debt.py: the rows the phone still lacks, in full or in part."""
    return [f"{r.state}: {r.feature}" for r in rows() if r.state in ("missing", "partial")]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--write", action="store_true")
    a = ap.parse_args()
    table = rows()
    bad = problems(table, web_features())
    for b in bad:
        print(f"android parity: {b}", file=sys.stderr)
    text = page(table)
    if a.write:
        PAGE.write_text(text)
        print(f"android parity: wrote {PAGE.relative_to(ROOT)}")
    elif a.check and (not PAGE.exists() or PAGE.read_text() != text):
        print("android parity: the report is stale; run docs/scripts/android_parity.py --write", file=sys.stderr)
        return 1
    print("android parity: " + text.split("\n")[5].replace("**", ""))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
