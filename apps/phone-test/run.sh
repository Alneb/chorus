#!/usr/bin/env bash
# The Android test [G-341]: an hour of music with the screen off.
#   bash apps/phone-test/run.sh start <server-url> <device.txt>   install, sign in, open the app
#   bash apps/phone-test/run.sh report                            what the phone measured
# <device.txt> is what `chorusd device add` printed. The phone must reach <server-url> by itself:
# unplug it for the test, because a charging phone never goes to deep sleep.
#   env: ANDROID_SERIAL (when several devices are connected), CHORUS_USER (owner)
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
app=org.chorus.phonetest
in_app() { adb shell run-as $app "$@"; }
case "${1:-}" in
start)
  url=$2 device=$3
  adb install -r "$(find "$here/gen/android/app/build/outputs/apk" -name '*.apk' -printf '%T@ %p\n' | sort -n | tail -1 | cut -d' ' -f2-)"
  adb shell am force-stop $app
  in_app mkdir -p files
  in_app rm -f files/samples.jsonl files/events.log files/core.log
  # Through stdin: the key is in no command line.
  awk -v url="$url" -v user="${CHORUS_USER:-owner}" '/^device /{id=$2} /API key:/{key=$3}
    END{if(id==""||key=="")exit 1; printf "{\"server\":\"%s\",\"user\":\"%s\",\"device_name\":\"phone test\",\"device_id\":\"%s\",\"api_key\":\"%s\"}", url, user, id, key}' "$device" \
    | adb shell "run-as $app sh -c 'cat > files/config.json'"
  adb shell am start -n $app/.MainActivity ;;
report)
  out=$(mktemp -d); for f in samples.jsonl events.log core.log; do in_app cat files/$f > "$out/$f" || true; done
  python3 "$here/report.py" "$out"; echo "logs: $out" ;;
*) sed -n '2,8p' "$0"; exit 2 ;;
esac
