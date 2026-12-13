#!/usr/bin/env bash
# The Android test app's APK [G-341]: bash apps/phone-test/build.sh [aarch64] [x86_64]
# (the phone; the emulator; one APK holds both). Debug, so that run.sh can read the logs.
#   env: ANDROID_HOME (platforms/android-36, build-tools/36.0.0 and 35.0.0, platform-tools, ndk/<version>), JAVA_HOME (17 or 21)
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); cd "$here"
(( $# )) || set -- aarch64
export ANDROID_HOME=${ANDROID_HOME:-${XDG_CACHE_HOME:-$HOME/.cache}/chorus/android-sdk}
export NDK_HOME=${NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | tail -1)}
export ANDROID_NDK_ROOT=$NDK_HOME CARGO_INCREMENTAL=0
[[ -f icons/128x128.png ]] || cargo tauri icon icons/icon.png -o icons > /dev/null
[[ -d gen/android ]] || CI=true cargo tauri android init --skip-targets-install
main=gen/android/app/src/main
cp android/*.kt "$main/java/org/chorus/phonetest/"
python3 android/manifest.py "$main/AndroidManifest.xml"
cargo tauri android build --debug --apk --target "$@"
find gen/android/app/build/outputs/apk -name '*.apk' -exec ls -lh {} +
