#!/usr/bin/env python3
"""Listet Tauri-Befehle, die die Oberfläche aufruft, die der Kern aber (noch) nicht hat."""
import glob, re

ui = set()
for f in glob.glob("ui/*.js"):
    ui |= set(re.findall(r'invoke\("([a-z_]+)"', open(f, encoding="utf-8").read()))
src = "".join(open(f, encoding="utf-8").read() for f in glob.glob("src-tauri/src/*.rs"))
kern = set(re.findall(r"#\[tauri::command\]\s*(?:pub )?(?:async )?fn ([a-z_0-9]+)", src))
fehlt = sorted(ui - kern)
print(f"{len(ui)} Befehle in der Oberfläche, {len(fehlt)} fehlen im Kern:")
print(" ".join(fehlt))
