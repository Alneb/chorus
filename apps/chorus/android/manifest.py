"""Adds the playback service and its permissions to the manifest Tauri generated."""
import sys

path = sys.argv[1]
text = open(path, encoding="utf-8").read()
PERMISSIONS = ["FOREGROUND_SERVICE", "FOREGROUND_SERVICE_MEDIA_PLAYBACK", "POST_NOTIFICATIONS", "WAKE_LOCK", "ACCESS_NETWORK_STATE"]
SERVICE = '<service android:name=".PlaybackService" android:exported="false" android:foregroundServiceType="mediaPlayback" />'
if SERVICE not in text:
    lines = "".join(f'    <uses-permission android:name="android.permission.{p}" />\n' for p in PERMISSIONS)
    for mark, new in [("    <application", lines + "    <application"), ("    </application>", f"        {SERVICE}\n    </application>")]:
        if text.count(mark) != 1:
            sys.exit(f"{path}: expected one {mark.strip()}")
        text = text.replace(mark, new)
    open(path, "w", encoding="utf-8").write(text)
