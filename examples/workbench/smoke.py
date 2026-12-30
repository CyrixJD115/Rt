#!/usr/bin/env python3
"""Exercise the real model with python3 examples/workbench/smoke.py PROGRAM."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def run(folder, script, changed=None):
    path = folder / "sample.log"
    args = [sys.argv[1]]
    if changed:
        path.write_text("INFO Ready\nWARN Waiting\n")
        args.append(path)
    shot = folder / "window.png"
    log = folder / "messages"
    env = {k: v for k, v in os.environ.items() if not k.startswith("RT_")}
    env.update(QT_QPA_PLATFORM="offscreen", QT_QUICK_BACKEND="software",
               XDG_RUNTIME_DIR=str(folder), RT_SHOT=str(shot), RT_SCRIPT="\n".join(script),
               RT_WAIT="1600", RT_STEP="900" if changed else "650")
    with log.open("w") as output, subprocess.Popen(args, env=env, stderr=output) as app:
        try:
            if changed:
                for marker, change in changed:
                    deadline = time.monotonic() + 10
                    while marker not in log.read_text():
                        if app.poll() is not None or time.monotonic() > deadline:
                            raise RuntimeError(f"Did not see {marker}\n{log.read_text()}")
                        time.sleep(0.02)
                    change(path)
            app.wait(timeout=20)
        finally:
            if app.poll() is None:
                app.kill()
    text = log.read_text()
    if app.returncode or not shot.exists() or "RESET" in text or "Error:" in text:
        raise RuntimeError(text)
    return text


with tempfile.TemporaryDirectory() as private:
    trace = run(Path(private), [
        'Rt.lists.lines.modelReset.connect(() => console.log("RESET")); '
        'console.log("initial", rows.count); hand.key("Down"); hand.key("Ctrl+D"); hand.tap("line3")',
        'console.log("saved", Rt.state.counts.Saved, root.selected.number); hand.tap("Saved")',
        'console.log("only", rows.count, root.selected.number, root.selected.saved); hand.tap("save")',
        'console.log("empty", rows.count); hand.tap("Error")',
        'console.log("errors", rows.count); hand.key("Ctrl+F"); hand.type("JOB-00011")',
        'console.log("single", rows.count, root.selected.number); hand.key("Escape")',
        'hand.tap("All")',
        'hand.key("End"); hand.tap("refresh")',
        'console.log("append", rows.count, root.selected.number, Rt.lists.lines.get(12099).number)',
    ])
    expected = ["initial 12000", "saved 1 3", "only 1 2 true", "empty 0", "errors 1000",
                "single 1 132", "append 12100 12000 12100"]
    if not all(item in trace for item in expected):
        raise RuntimeError(trace)
    print("ok   search, filter, navigate, save, remove and append without resetting")


def append(path):
    with path.open("a") as file:
        file.write("ERROR Timeout\n")


def rotate(path):
    other = path.with_suffix(".new")
    other.write_text("INFO Replaced\n")
    other.replace(path)


with tempfile.TemporaryDirectory() as private:
    trace = run(Path(private), [
        'console.log("ready", rows.count); hand.key("Ctrl+D")',
        'console.log("appended", rows.count, Rt.state.counts.Saved, Rt.lists.lines.get(2).level)',
        'console.log("rotated", rows.count, Rt.state.counts.Saved, root.selected.message)',
    ], [("ready 2", append), ("appended 3 1 Error", rotate)])
    if "rotated 1 0 INFO Replaced" not in trace:
        raise RuntimeError(trace)
    print("ok   live append preserves a bookmark and log rotation clears it")
