#!/usr/bin/env bash
# Every icon file from the three masters in apps/chorus/icons/master/ (docs/design/ICON.md):
#   chorus.svg       → desktop app (Tauri bundle), Android legacy launcher, Windows/iOS sizes, the web
#                      app's apple-touch-icon and 192/512 px icons
#   chorus-small.svg → the browser tab (favicon.svg, favicon.ico): 48 px and below
#   chorus-glyph.svg → Android's adaptive foreground (on a flat background colour)
# Needs rsvg-convert, ImageMagick (`magick`) and tauri-cli (`cargo tauri`). Run after changing a
# master; commit the masters and the outputs together. No icon PNG is edited by hand.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
icons=$root/apps/chorus/icons; master=$icons/master
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
log() { echo "[icons] $*"; }

log "master → 1024 px"
rsvg-convert -w 1024 -h 1024 "$master/chorus.svg" -o "$tmp/chorus-1024.png"

log "Tauri's sizes (desktop, Android legacy, Windows, iOS) into apps/chorus/icons"
(cd "$root/apps/chorus" && cargo tauri icon "$tmp/chorus-1024.png" -o icons > "$tmp/tauri-icon.log")

# The web UI's own Android app stands beside the Kotlin one under the same name: the same drawing by day,
# on the bird's cream with a dark bird. apps/chorus/build.sh lays it over icons/android.
log "The web UI's Android icon: the drawing with its two grounds swapped"
day() { sed -e 's/#fff0dc/@@/g; s/#1d130b/#fff0dc/g; s/@@/#1d130b/g' "$1"; }
day "$master/chorus.svg" > "$tmp/day.svg"; day "$master/chorus-glyph.svg" > "$tmp/day-glyph.svg"
webview=$icons/android-web
for d in mdpi:48 hdpi:72 xhdpi:96 xxhdpi:144 xxxhdpi:192; do
  dpi=${d%%:*}; px=${d##*:}; layer=$(( px * 108 / 48 )); inner=$(( px * 50 / 48 ))
  mkdir -p "$webview/mipmap-$dpi"
  rsvg-convert -w "$px" -h "$px" "$tmp/day.svg" -o "$webview/mipmap-$dpi/ic_launcher.png"
  cp "$webview/mipmap-$dpi/ic_launcher.png" "$webview/mipmap-$dpi/ic_launcher_round.png"
  rsvg-convert -w "$inner" -h "$inner" "$tmp/day-glyph.svg" -o "$tmp/fg.png"
  magick -size "${layer}x${layer}" xc:none "$tmp/fg.png" -gravity center -composite \
    "$webview/mipmap-$dpi/ic_launcher_foreground.png"
done
mkdir -p "$webview/values"
cat > "$webview/values/ic_launcher_background.xml" <<'EOF'
<?xml version="1.0" encoding="utf-8"?>
<resources>
  <color name="ic_launcher_background">#fff0dc</color>
</resources>
EOF

# Android's adaptive icon: a 108 dp layer of which a launcher shows the middle 72 dp, and may mask it
# to a 66 dp circle. The glyph is shrunk into that circle; the background is the tile's colour
# (flat, as the tile: Tauri's template names @color/ic_launcher_background).
log "Android adaptive foreground from the glyph"
for d in mdpi:108 hdpi:162 xhdpi:216 xxhdpi:324 xxxhdpi:432; do
  dpi=${d%%:*}; px=${d##*:}; inner=$(( px * 50 / 108 ))
  rsvg-convert -w "$inner" -h "$inner" "$master/chorus-glyph.svg" -o "$tmp/fg.png"
  magick -size "${px}x${px}" xc:none "$tmp/fg.png" -gravity center -composite \
    "$icons/android/mipmap-$dpi/ic_launcher_foreground.png"
done
cat > "$icons/android/values/ic_launcher_background.xml" <<'EOF'
<?xml version="1.0" encoding="utf-8"?>
<resources>
  <color name="ic_launcher_background">#1d130b</color>
</resources>
EOF

# The status bar and the notification draw a small icon from its alpha alone: the glyph in white.
log "Android notification icon (white glyph, 24 dp)"
for d in mdpi:24 hdpi:36 xhdpi:48 xxhdpi:72 xxxhdpi:96; do
  dpi=${d%%:*}; px=${d##*:}
  mkdir -p "$icons/android/drawable-$dpi"
  rsvg-convert -w "$px" -h "$px" "$master/chorus-glyph.svg" -o "$tmp/stat.png"
  magick "$tmp/stat.png" -fill white -colorize 100 "$icons/android/drawable-$dpi/ic_stat_chorus.png"
done

# web/public is copied as is to the build's root, where chorusd serves these by their own names
# (crates/chorus-server/src/web_ui.rs ROOT_FILES): a browser asks for /favicon.ico whatever the page links.
log "web: favicon.svg, favicon.ico, apple-touch-icon.png, icon-192/512.png into web/public"
web=$root/web/public
cp "$master/chorus-small.svg" "$web/favicon.svg"
for s in 16 32 48; do rsvg-convert -w $s -h $s "$master/chorus-small.svg" -o "$tmp/ico-$s.png"; done
magick "$tmp"/ico-16.png "$tmp"/ico-32.png "$tmp"/ico-48.png "$web/favicon.ico"
rsvg-convert -w 180 -h 180 "$master/chorus.svg" -o "$web/apple-touch-icon.png"
for s in 192 512; do rsvg-convert -w $s -h $s "$master/chorus.svg" -o "$web/icon-$s.png"; done

# A browser keeps an icon for long under its address: another drawing gets another address.
v=$(cat "$master/chorus.svg" "$master/chorus-small.svg" | sha256sum | cut -c1-8)
sed -i -E "s#(/(favicon|apple-touch-icon|icon-192|icon-512|manifest)\.[a-z]+)(\?v=[0-9a-f]+)?\"#\1?v=$v\"#" "$root/web/index.html" "$web/manifest.webmanifest"

log "done: $(find "$icons" "$web" -newer "$tmp/chorus-1024.png" -type f | wc -l) files written"
