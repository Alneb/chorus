# chorus's icon

chorus has one icon: **three voices, each a wave, rising into one note**. Three strokes in yellow
`#ffc53d`, orange `#ff7a2e` and lilac `#b57bff` start apart, waver, and meet in a white note, the
whole drawing tilted 20° so it climbs across a deep-purple tile (`#3a1670` → `#1c0b33`). The name is
the drawing: a chorus is several voices that become one sound; here several sources (files, streams,
history) become one catalogue.

## Files
| File | What | Where it shows |
|---|---|---|
| `apps/chorus/icons/master/chorus.svg` | **The master.** The drawing on its rounded tile | Desktop app (Tauri bundle), Android's legacy launcher icon, Windows/iOS sizes, the browser tab, a phone's home screen |
| `apps/chorus/icons/master/chorus-glyph.svg` | The same drawing without the tile, transparent | Android's adaptive foreground |

Everything else is made by **`bash docs/scripts/icons.sh`** (needs `rsvg-convert`, ImageMagick's
`magick` and `cargo tauri`) and committed with the masters; no PNG is edited by hand:
- `apps/chorus/icons/*`: Tauri's sizes from a 1024 px render (`cargo tauri icon`), listed in
  `tauri.conf.json` → `bundle.icon`;
- `apps/chorus/icons/android/mipmap-*/ic_launcher_foreground.png`: the glyph shrunk to 62/108 of the
  108 dp layer, so it stays inside the 66 dp circle a launcher may mask to; the background is the
  flat colour `#2b1152` (`values/ic_launcher_background.xml`), the tile's middle;
- `web/public/`: `favicon.svg` (the master), `favicon.ico` (16/32/48), `apple-touch-icon.png` (180)
  and `icon-192.png`/`icon-512.png` for `manifest.webmanifest` (a phone's "Add to home screen").
  Vite copies `public/` as is to the build's root and chorusd serves these names there
  (`ROOT_FILES` in `crates/chorus-server/src/web_ui.rs`). They first sat under `web/src/icons/`,
  hashed into `/assets/` by Vite; the owner saw no icon (2026-12-14), and a browser asks for
  `/favicon.ico` by that name whatever the page links, which chorusd answered with a 404.

Before this, `apps/chorus/.gitignore` kept only `icons/icon.png` and builds regenerated the rest
with `cargo tauri icon`, which would have overwritten the adaptive foreground with the whole tile on
Tauri's default white background. Now `icons/` is committed whole and builds don't touch it.

## How it was chosen (session 020, 2026-12-14)
Seven rounds of local HTML mockups (each candidate at 512–16 px, in a browser tab, on a phone with
square and round masks, in a dock). Made after Atlas's icon (one master SVG, a script for every
size, chosen over rounds), in the owner's colours: orange, yellow, purple.
1. Twelve ideas; the owner liked **01** (three voices become one tone) and **03** (a "c" of
   record grooves).
2. 01 × 03: the owner preferred **C** (three grooves leaving a "c" and meeting in one note), "but
   too circular".
3. C less circular (wider, squircle, straight lanes): **"too rigid"**; back to 01 "with a bit
   more essence".
4. 01 as tapered ribbons on smooth curves: **"tentacles"**. Lesson: keep 01's even, round strokes.
5. 01 refined: "too simple, I want some spin".
6. Swirls round the note: "terrible". Asked: "spin" meant **movement**, not rotation.
7. 01's exact drawing tilted (0°, 20°, 32°, 45°): **M1, 20°**, chosen.

The candidates and their generator scripts are kept outside the repository (the owner's notes).

_Written in session-020 — 2026-12-14._

_Updated in [session-020](../memory/sessions/session-020-2026-12-14.md) — 2026-12-14 (the web icons in web/public, served at the root; the manifest)._
