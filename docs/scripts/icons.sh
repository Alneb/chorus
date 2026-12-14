#!/usr/bin/env bash
# Every icon file from the two masters in apps/chorus/icons/master/ (docs/design/ICON.md):
#   chorus.svg       → desktop app (Tauri bundle), Android legacy launcher, Windows/iOS sizes, the web
#                      app's favicon and apple-touch-icon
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

# Android's adaptive icon: a 108 dp layer of which a launcher shows the middle 72 dp, and may mask it
# to a 66 dp circle. The glyph is shrunk into that circle; the background is the tile's middle colour
# (a flat colour: Tauri's template names @color/ic_launcher_background).
log "Android adaptive foreground from the glyph"
for d in mdpi:108 hdpi:162 xhdpi:216 xxhdpi:324 xxxhdpi:432; do
  dpi=${d%%:*}; px=${d##*:}; inner=$(( px * 62 / 108 ))
  rsvg-convert -w "$inner" -h "$inner" "$master/chorus-glyph.svg" -o "$tmp/fg.png"
  magick -size "${px}x${px}" xc:none "$tmp/fg.png" -gravity center -composite \
    "$icons/android/mipmap-$dpi/ic_launcher_foreground.png"
done
cat > "$icons/android/values/ic_launcher_background.xml" <<'EOF'
<?xml version="1.0" encoding="utf-8"?>
<resources>
  <color name="ic_launcher_background">#2b1152</color>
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

log "web: favicon.svg, favicon.ico, apple-touch-icon.png into web/src/icons"
cp "$master/chorus.svg" "$root/web/src/icons/favicon.svg"
for s in 16 32 48; do rsvg-convert -w $s -h $s "$master/chorus.svg" -o "$tmp/ico-$s.png"; done
magick "$tmp"/ico-16.png "$tmp"/ico-32.png "$tmp"/ico-48.png "$root/web/src/icons/favicon.ico"
rsvg-convert -w 180 -h 180 "$master/chorus.svg" -o "$root/web/src/icons/apple-touch-icon.png"

log "done: $(find "$icons" "$root/web/src/icons" -newer "$tmp/chorus-1024.png" -type f | wc -l) files written"
