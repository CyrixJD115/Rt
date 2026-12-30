#!/usr/bin/env python3
"""Run the Qt stress suite on a private virtual Wayland output with OpenGL."""
import argparse
import json
import os
from pathlib import Path
import re
import resource
import subprocess
import tempfile


def evidence(report, display, scene, hz, repeat):
    # Both Gamescope's advertised mode and Qt's vsync driver must agree.
    modes = re.findall(r"refresh: ([\d.]+) Hz,\s+flags: current", display)
    intervals = re.findall(r"Animation Driver: using vsync: ([\d.]+) ms", scene)
    if len(modes) != 1 or float(modes[0]) != hz or len(intervals) < repeat or any(
            abs(float(value) - 1000 / hz) > 0.01 for value in intervals):
        raise ValueError(f"Unverified {hz} Hz mode. Wayland {modes}, Qt intervals {intervals}")
    drivers = re.findall(r"OpenGL VENDOR: (.+?) RENDERER: (.+?) VERSION: (.+)", scene)
    if report["graphics_api"] != 3 or len(drivers) != repeat or len(set(drivers)) != 1:
        raise ValueError(f"Expected one consistent Qt OpenGL renderer per run. Found {drivers}")
    vendor, renderer, version = drivers[0]
    if re.search(r"llvmpipe|softpipe|swrast|swiftshader|software|lavapipe", renderer, re.I):
        raise ValueError(f"Software renderer detected: {renderer}")
    return dict(output="gamescope-headless", virtual_hz=hz, qt_vsync_ms=float(intervals[0]),
                vendor=vendor, renderer=renderer, version=version)


def run(args, tmp):
    # Private /tmp and network namespace also isolate Xwayland's sockets.
    (tmp / "runtime").mkdir(mode=0o700)
    (tmp / "home").mkdir()
    command = [
        "bwrap", "--die-with-parent", "--unshare-pid", "--unshare-net",
        "--ro-bind", "/", "/", "--dev-bind", "/dev", "/dev", "--proc", "/proc",
        "--tmpfs", "/run", "--tmpfs", "/tmp", "--bind", str(tmp), "/tmp/job",
        "--ro-bind", str(args.program.resolve()), "/tmp/rt-bench",
        "--ro-bind", str(Path(__file__).resolve().with_name("run.py")), "/tmp/run.py",
        "--chdir", "/tmp/job",
        "gamescope", "--backend", "headless", "--expose-wayland",
        "-W", "1024", "-H", "768", "-r", str(args.hz), "--",
        "sh", "-ec", """
            wayland-info > display
            export QT_QPA_PLATFORM=wayland QSG_RHI_BACKEND=opengl QSG_INFO=1
            export QT_LOGGING_RULES='qt.scenegraph.general=true;qt.rhi.general=true'
            python3 /tmp/run.py /tmp/rt-bench --display --stress "$@" > report 2> scene
            touch passed
        """, "bench", "--repeat", str(args.repeat),
    ]
    if args.scroll:
        command.extend(("--scroll", args.scroll))
    env = dict(PATH=os.environ.get("PATH", os.defpath), HOME="/tmp/job/home", XDG_RUNTIME_DIR="/tmp/job/runtime",
               LC_ALL="C", DBUS_SESSION_BUS_ADDRESS="unix:path=/tmp/job/no-bus",
               QT_FORCE_STDERR_LOGGING="1")
    result = subprocess.run(command, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, errors="replace", timeout=90 * args.repeat + 20)
    scene = (tmp / "scene").read_text() if (tmp / "scene").exists() else ""
    # Gamescope can exit successfully even after its child fails.
    if result.returncode or not (tmp / "passed").exists():
        report = (tmp / "report").read_text() if (tmp / "report").exists() else ""
        raise ValueError(f"GPU benchmark failed\n{result.stdout[-2000:]}\n{scene[-2000:]}\n{report}")
    report = json.loads((tmp / "report").read_text())
    report["graphics"] = evidence(report, (tmp / "display").read_text(), scene, args.hz, args.repeat)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("program", type=Path, help="release rt-bench executable")
    parser.add_argument("--hz", type=int, choices=(60, 120), required=True)
    parser.add_argument("--repeat", type=int, default=1)
    parser.add_argument("--scroll", choices=("snapshot", "edits"),
                        help="animate a 5,000-row view during the stress test")
    args = parser.parse_args()
    if args.repeat < 1 or not args.program.is_file():
        parser.error("provide a benchmark executable and a positive repeat count")
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    try:
        with tempfile.TemporaryDirectory(prefix="rt-gpu-") as folder:
            run(args, Path(folder).resolve())
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"{error}\n")
