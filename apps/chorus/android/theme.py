"""The wall behind the page in the generated themes: the window was white until the page drew itself."""
import sys

# The web's dark `--wall` (web/src/styles/tokens.css), as MainActivity's WALL.
WALL = '<item name="android:windowBackground">#0c0704</item>'
for path in sys.argv[1:]:
    text = open(path, encoding="utf-8").read()
    if WALL in text:
        continue
    if text.count("</style>") != 1:
        sys.exit(f"{path}: expected one style")
    open(path, "w", encoding="utf-8").write(text.replace("</style>", f"    {WALL}\n    </style>"))
