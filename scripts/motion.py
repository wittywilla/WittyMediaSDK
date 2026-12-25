#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Writes the catalogue's motion table (theme.json, "motion") from the design tokens of the server's repository, so
that every app moves as the web does.

  python3 scripts/motion.py <server>/web/src/tokens.json           write
  python3 scripts/motion.py <server>/web/src/tokens.json --check   fail if the table is out of date
"""
import json, pathlib, re, sys

THEME = pathlib.Path(__file__).parent.parent / "schemas/sdui/9/catalogue/theme.json"
# Each way something moves: the token its time is, and what the tokens have no word for.
WAYS = {
    "press": ("press", {"stillMs": "same"}),
    "focus": ("hoverFocus", {"scale": 1.0}),
    "reveal": ("appear", {}),
    "page": ("screen", {"slide": 12, "stillMs": 80}),
    "layer": ("appear", {"slide": 24, "stillMs": 80}),
    "toast": ("appear", {"slide": 16, "stillMs": 80}),
    "backdrop": ("backdrop", {}),
    "hero": ("hero", {}),
}


def table(tokens):
    motion = tokens["motion"]
    out = {}
    for name, (token, more) in WAYS.items():
        ms = motion["duration"].get(token, motion.get(token))
        way = {"ms": ms, "curve": motion["easing"]["out"], **more}
        if way.get("stillMs") == "same":
            way["stillMs"] = ms
        out[name] = way
    # A value runs evenly, as a counter does.
    out["value"] = {"ms": 300, "curve": [0, 0, 1, 1]}
    return out


text = THEME.read_text()
theme = json.loads(text)
theme["motion"] = table(json.loads(pathlib.Path(sys.argv[1]).read_text()))
new = json.dumps(theme, indent=2, ensure_ascii=False) + "\n"
if "--check" in sys.argv:
    sys.exit(f"{THEME}: out of date, run scripts/motion.py" if new != text else 0)
THEME.write_text(new)
