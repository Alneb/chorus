#!/usr/bin/env bash
# The phone app's APK (docs/design/APP.md §6): bash apps/chorus/build.sh [--release] [aarch64] [x86_64]
# (the phone; the emulator; one APK holds both). Debug unless --release, which signs with the one
# release key (APP.md §6; Android updates an app only from the same key):
#   CHORUS_KEYSTORE (the .jks file), CHORUS_KEYSTORE_PASSWORD, CHORUS_KEY_ALIAS (default: chorus).
# The key's details go to gen/android/keystore.properties for the build and are removed after.
#   env: ANDROID_HOME (platforms/android-36, build-tools, platform-tools, ndk/<version>), JAVA_HOME (17 or 21)
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); cd "$here"
mode=(--debug); [[ ${1:-} == --release ]] && { mode=(); shift; }
(( $# )) || set -- aarch64
export ANDROID_HOME=${ANDROID_HOME:-${XDG_CACHE_HOME:-$HOME/.cache}/chorus/android-sdk}
export NDK_HOME=${NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | tail -1)}
export ANDROID_NDK_ROOT=$NDK_HOME CARGO_INCREMENTAL=0
# icons/ is committed, made from icons/master by docs/scripts/icons.sh (docs/design/ICON.md)
[[ -d gen/android ]] || CI=true cargo tauri android init --skip-targets-install
main=gen/android/app/src/main
# The icons, every build: `tauri android init` copies them only once (docs/design/ICON.md).
cp -r icons/android/. "$main/res/"
# Its own launcher icon: the Kotlin app has the same name.
cp -r icons/android-web/. "$main/res/"
cp android/*.kt "$main/java/org/chorus/app/"
cp android/chorus-rules.pro gen/android/app/
python3 android/manifest.py "$main/AndroidManifest.xml"
python3 android/signing.py gen/android/app/build.gradle.kts
python3 android/theme.py "$main"/res/values*/themes.xml
keys=gen/android/keystore.properties
if (( ${#mode[@]} == 0 )); then
  : "${CHORUS_KEYSTORE:?a release build needs CHORUS_KEYSTORE (the release key, the same every time)}"
  : "${CHORUS_KEYSTORE_PASSWORD:?and CHORUS_KEYSTORE_PASSWORD}"
  [[ -f $CHORUS_KEYSTORE ]] || { echo "no keystore at $CHORUS_KEYSTORE" >&2; exit 1; }
  trap 'rm -f "$here/$keys"' EXIT
  umask 077
  printf 'storeFile=%s\nkeyAlias=%s\npassword=%s\n' "$(realpath "$CHORUS_KEYSTORE")" "${CHORUS_KEY_ALIAS:-chorus}" "$CHORUS_KEYSTORE_PASSWORD" > "$keys"
fi
# The web build here, by absolute path: tauri runs `beforeBuildCommand` from another folder for
# Android, where tauri.conf.json's relative `../../web` points outside the repo.
npm --prefix "$here/../../web" run build
# The version is the workspace's, or CHORUS_APP_VERSION (release.yml: the tag's). Android installs an
# update only over a lower version code: it starts at 100000, above the 1000 of the builds that called
# themselves 0.1.0 before the first release.
version=${CHORUS_APP_VERSION:-$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p}' "$here/../../Cargo.toml")}
IFS=. read -r major minor patch <<< "${version%%-*}"
code=$((100000 + major * 1000000 + minor * 1000 + patch))
config='{"build":{"beforeBuildCommand":""},"version":"'"$version"'","bundle":{"android":{"versionCode":'"$code"'}}}'
cargo tauri android build "${mode[@]}" --apk --config "$config" --target "$@"
find gen/android/app/build/outputs/apk -name '*.apk' -exec ls -lh {} +
