#!/usr/bin/env python3
"""Builds the look-and-feel mockups (../<style>.html) from the shared app and one stylesheet each."""
from pathlib import Path

here = Path(__file__).parent
LOOKS = {
    "sleeve": ("Chorus record sleeve", "Hanken+Grotesk:wght@400;600;700;800&family=Newsreader:wght@400;600", "white card stock, heavy type and one flat field in the record's colour"),
    "hifi": ("Chorus hi-fi equipment", "Barlow:wght@400;500;600&family=DM+Mono:wght@400;500", "a machined faceplate with push buttons, level meters and a fluorescent display"),
    "term": ("Chorus grown-up terminal", "JetBrains+Mono:wght@400;600;700", "a strict monospaced grid, keyboard hints and the cover's accent colour"),
    "poster": ("Chorus gig poster", "Anton&family=Archivo:wght@400;600;700", "huge condensed titles on flat blocks of colour cut from the covers"),
    "blend": ("Chorus soft sleeve", "Familjen+Grotesk:wght@500;600;700&family=Figtree:wght@400;500;600;700&family=JetBrains+Mono:wght@400;500", "a record sliding out of its sleeve, a waveform position bar and soft panels, with switches for six palettes, corners and density"),
    "crate": ("Chorus record crate", "Familjen+Grotesk:wght@500;600;700&family=Figtree:wght@400;500;600;700", "the library as record spines on a shelf, albums as an open gatefold, home as a page of sentences, and the queue as one moving tape of waveforms; in ink or citrus"),
    "room": ("Chorus listening room", "Hanken+Grotesk:wght@700;800&family=Newsreader:opsz,wght@6..72,400;6..72,500&family=Figtree:wght@400;500;600;700", "a dark, warm three-pane player lit by the cover and a lamp, with a separate phone design, play counts, listening charts and song details, in five themes"),
}
button = lambda k, v, t: f'<button data-k="{k}" data-v="{v}">{t}</button>'
# Switches only the blend has: what the owner is still choosing.
pal = "".join(button("pal", v.lower(), v) for v in ("Ink", "Cover", "Tomato", "Plum", "Forest", "Citrus"))
extra = f'<span>{pal}</span><span>{button("rad", "square", "Square")}{button("rad", "soft", "Soft")}{button("rad", "round", "Round")}</span><span>{button("den", "airy", "Airy")}{button("den", "dense", "Dense")}</span>'
extras = {"blend": extra, "crate": f'<span>{button("pal", "ink", "Ink")}{button("pal", "citrus", "Citrus")}</span>'}
themes = "".join(button("pal", v.lower(), v) for v in ("Lamplight", "Rosewood", "Moss", "Citrus", "Ink"))
extras["room"] = f'<span>{themes}</span><span>{button("art", "off", "No drawing")}{button("art", "on", "Drawing")}</span><span>{button("ty", "plain", "Plain titles")}{button("ty", "book", "Book titles")}</span><span>{button("glow", "off", "Solid")}{button("glow", "on", "Glow")}</span>'
layouts = f'<span>{button("lay", "panes", "Three panes")}{button("lay", "wide", "Wide")}</span>'
for name, (title, fonts, look) in LOOKS.items():
    (here.parent / f"{name}.html").write_text(f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>{title}</title>
<meta name="claude:search" content="A clickable mock-up of a music player called chorus, with invented records. Four screens: home shelves, an album, now playing with lyrics, and a long playlist. Light and dark, two layouts, desktop and phone. The look: {look}.">
<meta name="viewport" content="width=device-width,initial-scale=1">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family={fonts}&display=swap">
<style>
{(here / "base.css").read_text()}{(here / f"{name}.css").read_text()}</style></head><body>
<div class="strip"><b>{title[7:].capitalize()}</b>{extras.get(name, "")}{"" if name == "crate" else layouts}<span>{button("dev", "desk", "Desktop")}{button("dev", "phone", "Phone")}</span><span>{button("th", "light", "Light")}{button("th", "dark", "Dark")}</span></div>
<div id="app"><nav class="side" aria-label="Main"></nav><main class="view"></main><aside class="right" aria-label="Playing and next"></aside><footer class="bar"></footer><nav class="tabs" aria-label="Screens"></nav></div>
<script>
{(here / f"{name}.js").read_text() if name in ("crate", "room") else ""}{(here / "app.js").read_text().replace("pal:'ink'", "pal:'lamplight'" if name == "room" else "pal:'ink'").replace("matchMedia('(prefers-color-scheme:dark)').matches", "true" if name == "room" else "matchMedia('(prefers-color-scheme:dark)').matches")}</script></body></html>
""")
    print("built", name)
