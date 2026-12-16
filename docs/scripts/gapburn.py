#!/usr/bin/env python3
"""gapburn.py: the gap registry over time: burn-down, ages, and the commit that closed each gap [G-239].

The owner (2026-12-11, session 014) asked for scripts measuring gaps; the proposal they approved:
"first seen and closed dates from git, a chart in GAPS.md, and a requirement that a gap marked done
names its commit or test". This script reads every committed version of docs/GAPS.md (following
renames) and derives, per gap: the commit and date it first appeared, every status change, and the
commit that made it `done`. The chart and tables go to docs/reports/GAPS-BURNDOWN.md, not GAPS.md: a block
in GAPS.md generated from GAPS.md's own history would be stale again with every commit that wrote
it. gaps.py --check enforces the other half (a `done` row names its evidence).

  python3 docs/scripts/gapburn.py            # summary
  python3 docs/scripts/gapburn.py --write    # also regenerate docs/reports/GAPS-BURNDOWN.md
"""

from __future__ import annotations

import re
import subprocess
import sys
from dataclasses import dataclass, field
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REGISTRY = "docs/GAPS.md"
OUT = ROOT / "docs/reports/GAPS-BURNDOWN.md"
ROW = re.compile(r"^\|\s*(G-\d{3})\s*\|\s*(done|partial|missing)\s*\|", re.M)
OPEN = ("missing", "partial")


@dataclass
class Rev:
    sha: str
    day: date
    subject: str
    status: dict[str, str]  # id → status in this version


@dataclass
class Life:
    id: str
    first: Rev
    changes: list[tuple[Rev, str]] = field(default_factory=list)  # (rev, new status)
    status: str = ""

    @property
    def closed(self) -> Rev | None:
        """The commit that last moved it to done, if it is done now."""
        if self.status != "done":
            return None
        return next((r for r, s in reversed(self.changes) if s == "done"), None)


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout


def revisions() -> list[Rev]:
    log = git("log", "--follow", "--reverse", "--name-only", "--format=@@%H %cs %s", "--", REGISTRY)
    revs = []
    for block in log.split("@@")[1:]:
        lines = [l for l in block.splitlines() if l.strip()]
        sha, day, subject = (lines[0].split(" ", 2) + [""])[:3]
        path = lines[-1] if len(lines) > 1 else REGISTRY
        try:
            text = git("show", f"{sha}:{path}")
        except subprocess.CalledProcessError:
            continue  # deleted in this commit
        revs.append(Rev(sha[:7], date.fromisoformat(day), subject, dict(ROW.findall(text))))
    return revs


def lives(revs: list[Rev]) -> dict[str, Life]:
    out: dict[str, Life] = {}
    for r in revs:
        for gid, st in r.status.items():
            life = out.get(gid)
            if life is None:
                out[gid] = life = Life(gid, r)
                life.changes.append((r, st))
            elif st != life.status:
                life.changes.append((r, st))
            life.status = st
    if revs:
        for gid, life in out.items():  # a row removed since keeps its last status, marked
            if gid not in revs[-1].status:
                life.status = "removed"
    return out


def per_day(revs: list[Rev]) -> list[tuple[date, dict[str, int]]]:
    """Counts by status in the last version of each day."""
    last: dict[date, Rev] = {}
    for r in revs:
        last[r.day] = r
    out = []
    for d in sorted(last):
        st = last[d].status
        out.append((d, {s: sum(1 for v in st.values() if v == s) for s in ("done", "partial", "missing")}))
    return out


def chart(revs: list[Rev]) -> list[str]:
    """A Mermaid line chart, one point per version of GAPS.md (GitHub renders it; it stays
    Markdown). The registry is young, so days alone would give two points."""
    def n(r: Rev, *st: str) -> int:
        return sum(1 for v in r.status.values() if v in st)

    labels = ", ".join(f'"{r.day.strftime("%m-%d")} {r.sha[:4]}"' for r in revs)
    open_ = ", ".join(str(n(r, *OPEN)) for r in revs)
    done = ", ".join(str(n(r, "done")) for r in revs)
    top = max((n(r, *OPEN) for r in revs), default=1)
    return [
        "```mermaid",
        "xychart-beta",
        '    title "Gaps: open (missing + partial) and done, per version of GAPS.md"',
        f"    x-axis [{labels}]",
        f'    y-axis "gaps" 0 --> {top + 10}',
        f"    line [{open_}]",
        f"    line [{done}]",
        "```",
        "_Upper line: open; lower line: done._",
    ]


def render(revs: list[Rev], life: dict[str, Life]) -> str:
    days = per_day(revs)
    today = revs[-1].day if revs else date.today()
    done = sorted((l for l in life.values() if l.closed), key=lambda l: (l.closed.day, l.id))
    open_ = sorted((l for l in life.values() if l.status in OPEN), key=lambda l: (l.first.day, l.id))
    return "\n".join(
        [
            "# Gap burn-down",
            "",
            "_Generated by `docs/scripts/gapburn.py --write` from the git history of [GAPS.md](../GAPS.md); do",
            "not edit by hand._",
            "",
            *chart(revs),
            "",
            "## Per day (the last version of GAPS.md that day)",
            "| Day | done | partial | missing | registered |",
            "|---|---:|---:|---:|---:|",
            *[f"| {d} | {c['done']} | {c['partial']} | {c['missing']} | {sum(c.values())} |" for d, c in days],
            "",
            f"## Closed ({len(done)}): the commit that set `done`",
            "Registered `done` from the start means the gap was written down already closed (a decision,",
            "or found and fixed in the same commit).",
            "",
            "| Id | First seen | Closed | Commit | Days open |",
            "|---|---|---|---|---:|",
            *[
                f"| {l.id} | {l.first.day} `{l.first.sha}` | {l.closed.day} | `{l.closed.sha}` {l.closed.subject[:70]} | "
                f"{(l.closed.day - l.first.day).days} |"
                for l in done
            ],
            "",
            f"## Open ({len(open_)}), oldest first",
            "| Id | Status | First seen | Age (days) |",
            "|---|---|---|---:|",
            *[f"| {l.id} | {l.status} | {l.first.day} `{l.first.sha}` | {(today - l.first.day).days} |" for l in open_],
            "",
        ]
    )


def main() -> int:
    revs = revisions()
    life = lives(revs)
    days = per_day(revs)
    for d, c in days:
        print(f"{d}: done {c['done']:3}  partial {c['partial']:3}  missing {c['missing']:3}")
    closed = [l for l in life.values() if l.closed]
    born_done = sum(1 for l in closed if l.closed is l.first)
    print(f"{len(revs)} versions of GAPS.md; {len(life)} gaps; {len(closed)} done "
          f"({born_done} registered already done)")
    if "--write" in sys.argv:
        OUT.write_text(render(revs, life))
        print(f"wrote {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
