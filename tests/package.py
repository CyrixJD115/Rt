#!/usr/bin/env python3
"""Run a relocated Rt starter with system Qt, offscreen and offline."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def check(cli, root):
    app = root / "counter-demo"
    stage = root / "stage"
    env = os.environ.copy()
    env["CARGO_NET_OFFLINE"] = "true"
    # Reuse an explicit build cache, including when Cargo changes directory.
    env["CARGO_TARGET_DIR"] = str(Path(env.get("CARGO_TARGET_DIR", root / "target")).resolve())
    checkout = Path(__file__).resolve().parents[1]
    subprocess.run([cli, "rt", "new", app, "--local", checkout], env=env, check=True)
    subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=app, env=env, check=True)
    icon = app / "counter.svg"
    icon.write_text('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8">'
                    '<circle cx="4" cy="4" r="3"/></svg>\n')
    app_id = "org.example.counter_demo"
    subprocess.run([cli, "rt", "package", stage, "--bin", app.name, "--name", "Counter",
                    "--id", app_id, "--icon", icon], cwd=app, env=env, check=True)
    prefix = stage.rename(root / "moved prefix")
    launcher = prefix / "share/applications" / f"{app_id}.desktop"
    if shutil.which("desktop-file-validate"):
        subprocess.run(["desktop-file-validate", launcher], check=True)
    fields = dict(line.split("=", 1) for line in launcher.read_text().splitlines() if "=" in line)
    installed_icon = prefix / "share/icons/hicolor/scalable/apps" / f"{app_id}.svg"
    if (fields["Name"], fields["Exec"], fields["Icon"]) != ("Counter", app.name, app_id):
        raise RuntimeError(f"Wrong desktop entry {fields}")
    if installed_icon.read_bytes() != icon.read_bytes():
        raise RuntimeError("Staged SVG differs from the source")

    shutil.rmtree(app)
    # Only search this prefix for Exec. Even an existing system installation
    # cannot mask a missing or non-executable binary.
    shot = root / "counter.png"
    runtime = root / "run"
    runtime.mkdir(mode=0o700)
    env.update(PATH=str(prefix / "bin"), HOME=str(root), XDG_RUNTIME_DIR=str(runtime),
               XDG_DATA_HOME=str(prefix / "share"), XDG_CONFIG_HOME=str(root / "config"),
               XDG_CACHE_HOME=str(root / "cache"), QT_QPA_PLATFORM="offscreen",
               QT_QUICK_BACKEND="software", RT_SHOT=str(shot), RT_WAIT="1500", RT_STEP="300",
               RT_TEST_ROOT=str(app),
               RT_SCRIPT='hand.tap("add")\nhand.key("Space")\nconsole.warn("COUNT " + Rt.state.count)')
    result = subprocess.run([fields["Exec"]], cwd=root, env=env, capture_output=True,
                            text=True, timeout=30)
    if result.returncode or "COUNT 2" not in result.stderr or not shot.is_file() or not shot.stat().st_size:
        raise RuntimeError(f"Staged counter failed ({result.returncode})\n{result.stderr}")
    print("ok   moved Linux prefix runs the generated counter without its source tree")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory).resolve())
