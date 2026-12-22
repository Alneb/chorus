#!/usr/bin/env python3
"""perf_compare.py DIR: the reports `<build>-<round>.json` of chorus-perf side by side, the median of each build's rounds."""

import json
import pathlib
import statistics
import sys


def numbers(report: dict) -> dict[str, float]:
    """What is compared: the whole mix, the slowest kinds, the budgets."""
    ends = {e["kind"]: e for e in report["endpoints"]}
    found = {
        "p50 ms": ends["ALL"]["p50_ms"],
        "p95 ms": ends["ALL"]["p95_ms"],
        "p99 ms": ends["ALL"]["p99_ms"],
        "search p95 ms": ends["search"]["p95_ms"],
        "PSS MiB": report["memory"]["pss"],
        "anonymous MiB": report["memory"]["anon"],
    }
    for b in report["budgets"]:
        if b["measured"].endswith(" ms") and "latency" not in b["name"]:
            found[b["name"] + " ms"] = float(b["measured"].removesuffix(" ms"))
    return found


def main() -> None:
    builds: dict[str, list[dict[str, float]]] = {}
    for path in sorted(pathlib.Path(sys.argv[1]).glob("*.json")):
        builds.setdefault(path.stem.rsplit("-", 1)[0], []).append(numbers(json.loads(path.read_text())))
    if not builds:
        sys.exit("no reports")
    kinds = list(next(iter(builds.values()))[0])
    print("| build | rounds | " + " | ".join(kinds) + " |\n|---|---:|" + "---:|" * len(kinds))
    for name, rounds in builds.items():
        middle = [statistics.median(r[k] for r in rounds) for k in kinds]
        print(f"| {name} | {len(rounds)} | " + " | ".join(f"{m:.1f}" for m in middle) + " |")


if __name__ == "__main__":
    main()
