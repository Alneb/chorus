# The icon

chorus has one icon: five round bars and a bird that stands on the middle one and sings. This page describes the
drawing, its master files and how every icon file is made from them, for whoever changes it or packages chorus.

## The drawing

The five bars are the bars of a waveform and five singers with their mouths open. The tile is flat, and the drawing
keeps a wide margin inside it.

| Part | Colour |
|---|---|
| Inner three bars | `#ff9d3d` |
| Outer two bars | `#e0561f` |
| Bird | `#fff0dc` |
| Tile | `#1d130b` |

## Master files

The masters are in `apps/chorus/icons/master/`.

| File | Content | Used for |
|---|---|---|
| `chorus.svg` | the drawing on its rounded tile | the desktop app, Android's legacy launcher icon, a phone's home screen |
| `chorus-small.svg` | without mouths and with less margin, for 48 px and below | the browser tab |
| `chorus-glyph.svg` | the drawing without the tile, on a transparent ground | Android's adaptive icon and its status bar |

## Making the files

```sh
bash docs/scripts/icons.sh
```

It needs `rsvg-convert`, ImageMagick (`magick`) and `cargo tauri`. Run it after changing a master, and commit the
masters and the results together. Don't edit a PNG by hand; builds don't make icons either.

| Result | Content |
|---|---|
| `apps/chorus/icons/` | the sizes Tauri needs, listed in `tauri.conf.json` under `bundle.icon` |
| `apps/chorus/icons/android/` | launcher icons, the adaptive foreground and the notification icon (`ic_stat_chorus`) |
| `apps/chorus/icons/android-web/` | the launcher icon of the web interface's Android app |
| `web/public/` | `favicon.svg`, `favicon.ico` (16, 32 and 48 px), `apple-touch-icon.png` (180 px), `icon-192.png`, `icon-512.png` |

### Android

- **Adaptive icon.** The glyph is shrunk to 50/108 of the 108 dp layer, so it stays inside the 66 dp circle a launcher
  may mask to. The background is the tile's colour.
- **Two apps.** The app that shows the web interface has the same drawing with the grounds swapped: a dark bird on
  cream. This tells it from the Kotlin app, which has the same name. `apps/chorus/build.sh` puts these files in place.
- **Notification icon.** Android uses only its transparency, so it is the glyph in white.

### Web

`chorusd` serves the files of `web/public/` from the root of the site (`ROOT_FILES` in
`crates/chorus-server/src/web_ui.rs`). **Why the root:** a browser asks for `/favicon.ico` whatever the page links.

The page and the manifest link them with `?v=` and a hash of the masters. **Why:** a browser keeps an icon for weeks
under its address, so a changed drawing needs another address. The script writes the hash.
