#!/usr/bin/env bash
# The desktop app as a single-file Flatpak bundle, from the .deb Tauri built (org.chorus.app.yml; docs/design/APP.md §8).
# release.yml's `flatpak` job runs it on the `desktop` job's .deb; on a desktop it runs on any chorus .deb.
#
#   bash apps/chorus/flatpak/bundle.sh <chorus .deb> <version> <out .flatpak> [flatpak-builder arguments…]
#
# CI adds `--install-deps-from=flathub --disable-rofiles-fuse` (the runtime from Flathub; no FUSE in a container).
# Work files go to target/flatpak/ (git-ignored). Install the result with `flatpak install --user <out .flatpak>`.
set -euo pipefail
[ $# -ge 3 ] || { sed -n '2,8p' "$0" >&2; exit 2; }
deb=$(realpath "$1"); version=$2; out=$(realpath -m "$3"); shift 3
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
work="$root/target/flatpak"
app=org.chorus.app
branch=stable
arch=$(uname -m)   # the .deb's must be this machine's: flatpak-builder runs programs of it

[ -s "$deb" ] || { echo "[flatpak] no .deb at $deb" >&2; exit 1; }
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+ ]] || { echo "[flatpak] '$version' is not a version (X.Y.Z)" >&2; exit 1; }
mkdir -p "$work"

echo "[flatpak] the .deb: $deb"
cp "$deb" "$work/chorus.deb"

echo "[flatpak] the metainfo for $version ($(date -u +%F))"
sed -e "s/@VERSION@/$version/" -e "s/@DATE@/$(date -u +%F)/" "$here/$app.metainfo.xml.in" > "$work/$app.metainfo.xml"

# The validators where this machine has them (CI's image does): a broken launcher or metainfo fails here, loudly,
# not later in a software centre that silently hides the app.
if command -v desktop-file-validate > /dev/null; then
  echo "[flatpak] desktop-file-validate"; desktop-file-validate "$here/$app.desktop"
else
  echo "[flatpak] desktop-file-validate is not installed: the .desktop file is not checked"
fi
if command -v appstreamcli > /dev/null; then
  echo "[flatpak] appstreamcli validate"; appstreamcli validate --no-net --explain "$work/$app.metainfo.xml"
else
  echo "[flatpak] appstreamcli is not installed: the metainfo is not checked"
fi

echo "[flatpak] flatpak-builder $app (branch $branch) $*"
flatpak-builder --force-clean --repo="$work/repo" --state-dir="$work/state" --default-branch="$branch" \
  --arch="$arch" "$@" "$work/build" "$here/$app.yml"

echo "[flatpak] the bundle: $out"
mkdir -p "$(dirname "$out")"
flatpak build-bundle --arch="$arch" --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  "$work/repo" "$out" "$app" "$branch"
ls -l "$out"
echo "[flatpak] done: flatpak install --user $out"
