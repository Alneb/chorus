#!/usr/bin/env python3
"""phone_pictures.py SERVER_URL OUT APK: the Android app's pictures for the README, each in a theme of its own (run.sh starts it)."""

import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "apps/android/walk"))
from phone import APP, Phone  # noqa: E402
from walk import album, home, open_player, play_album  # noqa: E402

LOOKS = "<?xml version='1.0' encoding='utf-8' standalone='yes' ?><map><string name=\"theme\">{}</string><string name=\"hours\">{}</string><string name=\"frame\">{}</string><boolean name=\"coverColour\" value=\"true\" /></map>"


def wear(p: Phone, theme: str, hours: str, frame: str = "SHEET") -> None:
    """The app starts again in this theme: it reads its look once."""
    home(p)
    p.stop()
    prefs = f"/data/data/{APP}/shared_prefs"
    p.adb("shell", f"run-as {APP} sh -c 'mkdir -p {prefs}'")
    local = p.shots / "look.xml"
    local.write_text(LOOKS.format(theme, hours, frame))
    p.adb("push", str(local), "/data/local/tmp/look.xml")
    p.shell(f"run-as {APP} cp /data/local/tmp/look.xml {prefs}/look.xml")
    local.unlink()
    # The status bar's own icons follow the app; the clock and the battery stay as demo_bar set them.
    p.start()
    p.see("Shuffle everything", 30)
    time.sleep(2)


def sign_in(p: Phone, url: str) -> None:
    p.start()
    p.type("Server address", url)
    p.tap("Continue")
    p.tap("Name and password", 40)
    p.type("User name", "owner")
    p.type("Password", "demo-password", last=True)
    p.tap("Sign in", last=True)
    p.see("Shuffle everything", 60)


def demo_bar(p: Phone) -> None:
    """A clock at 9:41, a full battery and no notifications: the same bar in every picture."""
    p.shell("settings put global sysui_demo_allowed 1")
    for command in ("enter", "clock -e hhmm 0941", "battery -e level 100 -e plugged false", "network -e wifi show -e level 4 -e mobile hide", "notifications -e visible false"):
        p.shell(f"am broadcast -a com.android.systemui.demo -e command {command}")


def main() -> None:
    url, out, apk = sys.argv[1], Path(sys.argv[2]), sys.argv[3]
    p = Phone(out)
    for scale in ("window_animation_scale", "transition_animation_scale", "animator_duration_scale"):
        p.shell(f"settings put global {scale} 0")
    p.shell("settings put secure show_ime_with_hard_keyboard 0")
    p.adb("install", apk, wait=200)
    p.shell(f"pm grant {APP} android.permission.POST_NOTIFICATIONS")
    sign_in(p, url)
    time.sleep(15)  # the library comes over, and its covers
    demo_bar(p)

    def shot(name: str) -> None:
        time.sleep(3)
        p.shot(name)

    wear(p, "LAMPLIGHT", "DARK")
    play_album(p, "Copper Sun", "Honest Work")
    home(p)
    shot("phone-home")
    wear(p, "HARBOUR", "DARK")
    play_album(p, "Harbour Lights", "Broken Letters")
    time.sleep(10)
    open_player(p, "Broken Letters")
    shot("phone-player")
    p.tap("Lyrics")
    shot("phone-lyrics")
    p.back()
    p.back()
    wear(p, "CITRUS", "LIGHT")
    album(p, "Mar de Fondo")
    shot("phone-album")
    wear(p, "FERN", "LIGHT", "LINES")
    album(p, "Slow Weather")
    shot("phone-lines")


if __name__ == "__main__":
    main()
