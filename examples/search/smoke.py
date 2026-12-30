#!/usr/bin/env python3
"""Exercise the real window with python3 examples/search/smoke.py PROGRAM."""
import os
import pathlib
import subprocess
import sys
import tempfile

with tempfile.TemporaryDirectory() as folder:
    shot = pathlib.Path(folder, "search.png")
    # Rapid edits in the same event loop turn queue several competing searches.
    script = [
        'hand.tap("query"); hand.type("TIMEOUT")',
        'console.warn("filtered", status.text, rows.model[0][0])',
        'hand.key("Ctrl+F"); hand.type("100000")',
        'console.warn("last", status.text, rows.model[0][1])',
        'hand.key("Escape")',
        'console.warn("all", status.text)',
    ]
    env = os.environ | {
        "QT_QPA_PLATFORM": "offscreen", "QT_QUICK_BACKEND": "software",
        "RT_SCRIPT": "\n".join(script), "RT_STEP": "500", "RT_WAIT": "1600", "RT_SHOT": str(shot),
    }
    run = subprocess.run([sys.argv[1]], env=env, capture_output=True, text=True, timeout=20)
    expected = ["filtered 100 of 10000 matches 10", "last 1 match Job 100000   Upload timeout",
                "all 100 of 100000 matches"]
    if run.returncode or not shot.is_file() or not all(line in run.stderr for line in expected):
        sys.exit(f"search failed ({run.returncode})\n{run.stderr}")
    print("ok   search, replace query and clear")
