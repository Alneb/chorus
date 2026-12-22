# chorus's icon

chorus has one icon: **a choir of five, and a bird that takes the solo**. Five round bars, in orange
`#ff9d3d` with the outer two in red `#e0561f`, are the bars of a waveform and five singers with
their mouths open; a cream bird (`#fff0dc`) stands on the middle one and sings. The tile is flat dark
brown, `#1d130b`. The drawing is as the owner chose it, with a wide margin inside every square.

## Files
| File | What | Where it shows |
|---|---|---|
| `apps/chorus/icons/master/chorus.svg` | **The master.** The drawing on its rounded tile | Desktop app (Tauri bundle), Android's legacy launcher icon, Windows/iOS sizes, a phone's home screen |
| `apps/chorus/icons/master/chorus-small.svg` | For 48 px and below: no mouths, less margin | The browser tab |
| `apps/chorus/icons/master/chorus-glyph.svg` | The same drawing without the tile, transparent, the mouths cut out | Android's adaptive foreground, the status bar |

Everything else is made by **`bash docs/scripts/icons.sh`** (needs `rsvg-convert`, ImageMagick's
`magick` and `cargo tauri`) and committed with the masters; no PNG is edited by hand:
- `apps/chorus/icons/*`: Tauri's sizes from a 1024 px render (`cargo tauri icon`), listed in
  `tauri.conf.json` → `bundle.icon`;
- `apps/chorus/icons/android/mipmap-*/ic_launcher_foreground.png`: the glyph shrunk to 50/108 of the
  108 dp layer, so it stays inside the 66 dp circle a launcher may mask to; the background is the
  flat colour `#1d130b` (`values/ic_launcher_background.xml`), the tile's;
- `apps/chorus/icons/android-web/`: the launcher icon of the web UI's Android app (`apps/chorus`), which
  stays beside the Kotlin one under the same name (owner, 2026-12-22: "maybe same name slightly
  different icon"): the same drawing with the grounds swapped, a dark bird on cream `#fff0dc`.
  `apps/chorus/build.sh` lays it over `icons/android`; the Kotlin app and the desktop keep the dark one;
- `web/public/`: `favicon.svg` (the small one), `favicon.ico` (16/32/48), `apple-touch-icon.png` (180)
  and `icon-192.png`/`icon-512.png` for `manifest.webmanifest` (a phone's "Add to home screen").
  Vite copies `public/` as is to the build's root and chorusd serves these names there
  (`ROOT_FILES` in `crates/chorus-server/src/web_ui.rs`). They first sat under `web/src/icons/`,
  hashed into `/assets/` by Vite; the owner saw no icon (2026-12-14), and a browser asks for
  `/favicon.ico` by that name whatever the page links, which chorusd answered with a 404. The page and the manifest link them with
  `?v=` and a hash of the masters: a browser keeps an icon under its address for weeks, and went on
  showing the waves after the logo had changed (2026-12-22).

Before this, `apps/chorus/.gitignore` kept only `icons/icon.png` and builds regenerated the rest
with `cargo tauri icon`, which would have overwritten the adaptive foreground with the whole tile on
Tauri's default white background. Now `icons/` is committed whole and builds don't touch it.

## How it was chosen
**2026-12-22, with the new look:** the owner no longer liked the waves. Five drawings of a C made of
bars or signs: "none convince me". Asked for something that actually evokes a chorus: singers, a
choir, birds; the owner liked the choir and the birds, and of six that join them chose **Soloist**,
with more margin in the square icons.

**The first icon (2026-12-14), three waves rising into one note:**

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
