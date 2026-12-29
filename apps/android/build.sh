#!/usr/bin/env bash
# The Kotlin app's APK (docs/design/ANDROID.md): bash apps/android/build.sh [--release] [--check] [aarch64] [armv7] [x86_64]
# (phones; televisions, whose apps are often 32-bit; the emulator; one APK holds them all). Debug unless --release, which signs with the one release
# key (docs/design/APP.md §6): CHORUS_KEYSTORE, CHORUS_KEYSTORE_PASSWORD, CHORUS_KEY_ALIAS (default: chorus).
# --rust makes only the Rust part (gen/), --kotlin only the app around it: CI makes the first for each phone at once.
# --check also runs Kotlin's tests and lint.
#   env: ANDROID_HOME (platforms/android-36, build-tools, ndk/<version>), JAVA_HOME (17 or 21)
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); cd "$here"
mode=debug check=() rust=1 kotlin=1
while [[ ${1:-} == --* ]]; do
  case $1 in
    --release) mode=release ;;
    --rust) kotlin= ;;
    --kotlin) rust= ;;
    --check) check=(testDebugUnitTest lintDebug) ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
  shift
done
(( $# )) || set -- aarch64
export ANDROID_HOME=${ANDROID_HOME:-${XDG_CACHE_HOME:-$HOME/.cache}/chorus/android-sdk}
ndk=${NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | tail -1)}
export ANDROID_NDK_ROOT=$ndk ANDROID_NDK_HOME=$ndk
tools=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
target=${CARGO_TARGET_DIR:-$here/target}
min=26

# 1. The Rust library, for each phone. Optimised in debug builds too: it must keep up with the music.
if [[ $rust ]]; then
rm -rf gen/jniLibs gen/kotlin
profile=(); folder=debug
if [[ $mode == release ]]; then profile=(--release); folder=release; fi
for arch in "$@"; do
  case $arch in
    aarch64) abi=arm64-v8a ;;
    armv7) abi=armeabi-v7a ;;
    x86_64) abi=x86_64 ;;
    *) echo "unknown phone $arch" >&2; exit 2 ;;
  esac
  triple=$arch-linux-android clang=$arch-linux-android
  if [[ $arch == armv7 ]]; then triple=armv7-linux-androideabi clang=armv7a-linux-androideabi; fi
  under=${triple//-/_}
  export "CC_$under=$tools/$clang$min-clang" "CXX_$under=$tools/$clang$min-clang++" "AR_$under=$tools/llvm-ar" "RANLIB_$under=$tools/llvm-ranlib"
  export "CARGO_TARGET_$(tr '[:lower:]' '[:upper:]' <<< "$under")_LINKER=$tools/$clang$min-clang"
  cargo build --locked -p chorus-android --lib --target "$triple" "${profile[@]}"
  built=$target/$triple/$folder/libchorus_android.so
  mkdir -p "gen/jniLibs/$abi"
  cp "$built" "gen/jniLibs/$abi/"
done

# 2. Its interface in Kotlin, read from the library itself: the two can't disagree.
cargo run --locked -p uniffi-bindgen -- generate "$built" --language kotlin --no-format --out-dir gen/kotlin
fi
[[ $kotlin ]] || exit 0

# 3. The app. The version is the workspace's, or CHORUS_APP_VERSION (a tag's), and its code as in apps/chorus/build.sh.
version=${CHORUS_APP_VERSION:-$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p}' ../../Cargo.toml)}
IFS=. read -r major minor patch <<< "${version%%-*}"
code=$((100000 + major * 1000000 + minor * 1000 + patch))
if [[ $mode == release ]]; then
  : "${CHORUS_KEYSTORE:?a release build needs CHORUS_KEYSTORE (the release key, the same every time)}"
  : "${CHORUS_KEYSTORE_PASSWORD:?and CHORUS_KEYSTORE_PASSWORD}"
  [[ -f $CHORUS_KEYSTORE ]] || { echo "no keystore at $CHORUS_KEYSTORE" >&2; exit 1; }
  trap 'rm -f "$here/keystore.properties"' EXIT
  (umask 077; printf 'storeFile=%s\nkeyAlias=%s\npassword=%s\n' "$(realpath "$CHORUS_KEYSTORE")" "${CHORUS_KEY_ALIAS:-chorus}" "$CHORUS_KEYSTORE_PASSWORD" > keystore.properties)
fi
./gradlew --no-daemon "${check[@]}" "assemble${mode^}" -Pchorus.version="$version" -Pchorus.code="$code" -Pchorus.ndk="$(basename "$ndk")"
find app/build/outputs/apk -name '*.apk' -exec ls -lh {} +
