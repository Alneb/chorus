# The README's pictures

`run.sh IMAGE OUT` starts a chorusd image with an invented library (`albums.json`, drawn by `covers.html`, a month of
plays) and photographs the web app, each page in a theme of its own. With an APK as the third argument it photographs the
Android app on the emulator that adb sees. It needs docker or podman (`ENGINE=podman`), ffmpeg and the web's `npm ci`.

A push to a `work/**` branch that changes this folder does the Android part on GitHub: the pictures are in the artifact
`android-walk-pictures`. They go into `docs/images` as WebP:

    for f in OUT/*.png; do cwebp -quiet -q 84 -resize 1440 0 "$f" -o "docs/images/$(basename "$f" .png).webp"; done   # phone: -resize 540 0
