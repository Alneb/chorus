"""Signs release builds with the one release key, and gives debug builds their own app id.

Edits the app/build.gradle.kts that `cargo tauri android init` generated (docs/design/APP.md §6):
the release build type reads gen/android/keystore.properties, which build.sh writes from the
environment and never keeps. A debug build is `org.chorus.app.debug`, so both install side by side.
"""
import sys

path = sys.argv[1]
text = open(path, encoding="utf-8").read()
if "keystore.properties" in text:
    sys.exit(0)

SIGNING = '''    signingConfigs {
        create("release") {
            val keys = java.util.Properties()
            val file = rootProject.file("keystore.properties")
            if (file.exists()) {
                keys.load(java.io.FileInputStream(file))
                keyAlias = keys["keyAlias"] as String
                keyPassword = keys["password"] as String
                storeFile = file(keys["storeFile"] as String)
                storePassword = keys["password"] as String
            }
        }
    }
'''
EDITS = [
    ("    buildTypes {", SIGNING + "    buildTypes {"),
    ('getByName("release") {', 'getByName("release") {\n            signingConfig = signingConfigs.getByName("release")'),
    ('getByName("debug") {', 'getByName("debug") {\n            applicationIdSuffix = ".debug"'),
]
for mark, new in EDITS:
    if text.count(mark) != 1:
        sys.exit(f"{path}: expected one {mark.strip()!r}; Tauri's template changed")
    text = text.replace(mark, new)
open(path, "w", encoding="utf-8").write(text)
