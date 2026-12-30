#!/usr/bin/env python3
"""Run with python3 examples/dashboard/smoke.py target/debug/rt-dashboard."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

read = 'console.log("samples", root.running, cpu.history.length, memory.history.length, cpu.value, memory.value)'
script = "\n".join([read + '; hand.tap("toggle")', read + '; hand.key("Space")', read])
with tempfile.TemporaryDirectory() as directory:
    shot = Path(directory, "dashboard.png")
    env = os.environ | {
        "QT_QPA_PLATFORM": "offscreen", "QT_QUICK_BACKEND": "software",
        "XDG_RUNTIME_DIR": directory, "RT_SHOT": str(shot),
        "RT_WAIT": "3200", "RT_STEP": "1400", "RT_SCRIPT": script,
    }
    app = subprocess.run([sys.argv[1]], env=env, capture_output=True, text=True, timeout=20)
    log = app.stderr
    assert app.returncode == 0 and shot.is_file(), log
    rows = [line.split("samples ")[1].split() for line in log.splitlines() if "samples " in line]
    assert len(rows) == 3, log
    live, paused, resumed = rows
    assert [row[0] for row in rows] == ["true", "false", "true"], log
    assert live[1:] == paused[1:], log
    for index in (1, 2):
        assert 0 < int(live[index]) < int(resumed[index]), log
        assert 0 <= float(resumed[index + 2]) <= 100, log
    print("ok   CPU and memory both stopped on tap and resumed with Space")
