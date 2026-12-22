#!/usr/bin/env python3
"""themes.py: the Kotlin app's themes are the web's (docs/design/STYLE.md §3).

    python3 docs/scripts/themes.py --write   # write Themes.kt from web/src/styles/tokens.css
    python3 docs/scripts/themes.py --check   # the gate: it is what --write would write
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CSS = ROOT / "web/src/styles/tokens.css"
PAGE = ROOT / "apps/android/app/src/main/kotlin/org/chorus/android/ui/Themes.kt"
# In the order of the Kotlin class; the accent fills buttons unless a theme says otherwise.
NAMES = ("wall", "wall-ink", "wall-accent", "wall-on", "panel", "ink", "accent", "on-fill", "fill")
HEAD = """package org.chorus.android.ui

// Written by docs/scripts/themes.py from web/src/styles/tokens.css: change them there.

private fun colours(wall: Long, wallInk: Long, wallAccent: Long, wallOn: Long, panel: Long, ink: Long, accent: Long, onFill: Long, fill: Long) =
  Colours(solid(wall), solid(wallInk), solid(wallAccent), solid(wallOn), solid(panel), solid(ink), solid(accent), solid(onFill), solid(fill))

enum class Theme(val says: String, val day: Colours, val night: Colours) {
"""


def one(value: str, night: bool) -> str:
    both = re.fullmatch(r"light-dark\((#\w{6}), (#\w{6})\)", value)
    found = both[2 if night else 1] if both else value
    if not re.fullmatch(r"#[0-9a-f]{6}", found):
        raise SystemExit(f"themes.py: can't read {value}")
    return "0x" + found[1:].upper()


def page() -> str:
    out = []
    for name, block in re.findall(r"data-theme-name='(\w+)'\](?:,\n:root)? \{([^}]+)\}", CSS.read_text()):
        said = dict(re.findall(r"--([\w-]+):\s*([^;]+);", block))
        if said.get("fill", "var(--accent)") == "var(--accent)":
            said["fill"] = said["accent"]
        rows = "".join(f"    colours({', '.join(one(said[n], night) for n in NAMES)}),\n" for night in (False, True))
        out.append(f'  {name.upper()}(\n    "{name.capitalize()}",\n{rows}  ),\n')
    return HEAD + "".join(out) + "}\n"


def main() -> int:
    now = page()
    if "--write" in sys.argv:
        PAGE.write_text(now)
        return 0
    if not PAGE.exists() or PAGE.read_text() != now:
        print("Themes.kt isn't what the web's tokens.css says: python3 docs/scripts/themes.py --write")
        return 1
    print(f"themes: {now.count('    colours(') // 2}, the same in the Kotlin app and the web")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
