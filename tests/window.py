#!/usr/bin/env python3
"""Runs the example's real window, without a screen. usage: tests/window.py PROGRAM"""
import os, pathlib, shutil, subprocess, sys, tempfile, time

program = os.path.abspath(sys.argv[1])
bad = 0
def check(what, good, more=""):
    global bad
    bad += not good
    print("ok  " if good else "BAD ", what, "" if good else more)

def show(script="", wait=1500, program=program, **env):
    with tempfile.TemporaryDirectory() as d:
        shot = os.path.join(d, "shot.png")
        p = subprocess.run([program], env=os.environ | {"QT_QPA_PLATFORM": "offscreen", "QT_QUICK_BACKEND": "software", "RT_SHOT": shot, "RT_WAIT": str(wait), "RT_SCRIPT": script} | env, capture_output=True, text=True, timeout=60)
        return p.returncode, p.stderr, os.path.getsize(shot) if os.path.exists(shot) else 0

def wait_for(process, report, marker):
    end = time.monotonic() + 10
    while process.poll() is None and time.monotonic() < end and marker not in report.read_text():
        time.sleep(.02)

SAY = 'function say(w) { console.warn("SAID " + w) }; '
cli = pathlib.Path(program).with_name("cargo-rt")
if cli.is_file():
    with tempfile.TemporaryDirectory() as d:
        counter = pathlib.Path(d, "new-counter")
        checkout = pathlib.Path(__file__).resolve().parent.parent
        run = subprocess.run([cli, "rt", "new", counter, "--local", checkout], capture_output=True, text=True, timeout=10)
        check("cargo rt new creates the Rust and QML starter", run.returncode == 0 and all(
            (counter / name).is_file() for name in ("Cargo.toml", "build.rs", "src/main.rs", "qml/Main.qml")), run.stderr)
        if run.returncode == 0:
            manifest = (counter / "Cargo.toml").read_bytes()
            package = subprocess.run([cli, "rt", "package", counter, "--bin", "new-counter",
                "--id", "org.example.new_counter", "--name", "Counter"], cwd=counter,
                capture_output=True, text=True, timeout=10)
            check("cargo rt package protects the project directory", package.returncode != 0
                and "already exists" in package.stderr and (counter / "Cargo.toml").read_bytes() == manifest,
                package.stderr)
code, log, size = show()
check("shows a window", code == 0 and size > 2000, log)
check("says nothing on its own", not log.strip(), log)
code, log, _ = show(SAY + 'say(Rt.lists.notes.count + " " + Rt.state.found); Rt.call("change", ["add", 0, "Fox"]).then(n => say("now " + n + " " + Rt.lists.notes.count + " " + Rt.lists.notes.get(0).text))')
check("begins with what Rust gave", "SAID 2 2" in log, log)
check("a command answers, after what it changed", "SAID now 3 3 Fox" in log, log)
code, log, _ = show(SAY + 'Rt.call("change", ["done", 1, ""]).then(() => say(Rt.state.found + " " + Rt.state.remaining))')
check("a batch skips unchanged fields and publishes the rest before the reply", "SAID 2 1" in log, log)
# The first field triggers a synchronous edit to the second. The rest of
# that batch predates the edit. A later Rust command can change it again.
code, log, _ = show(SAY + 'root.answer = Qt.binding(() => { if (Rt.state.found === 3) Rt.state.remaining = 42; return "" }); '
    'Rt.call("change", ["add", 0, "Fox"]).then(() => { say("edit " + Rt.state.remaining); return Rt.call("change", ["find", 0, ""]) }).then(() => say("next " + Rt.state.remaining))')
check("a QML edit supersedes a queued update to the same field", "SAID edit 42" in log and "SAID next 3" in log, log)
code, log, _ = show(SAY + 'Rt.call("change", ["add", 0, " "]).then(() => say("yes"), e => say("no: " + e.message))')
check("a mistake is a refused promise", "SAID no: write something first" in log, log)
code, log, _ = show(SAY + 'Rt.call("nope").catch(e => say(e.message)); Rt.call("change", 3).catch(e => say(e.message))')
check("no such command", "SAID there is no such command" in log, log)
check("wrong arguments", "SAID wrong arguments" in log, log)
code, log, _ = show(SAY + 'const a = { get nested() { Rt.call("change", ["find", 0, ""]).then(n => say("inner " + n)); return 1 } }; '
    'Rt.call("nope", a).catch(e => say("outer " + e.message))')
check("a nested call during argument encoding has its own promise", "SAID inner 2" in log and "SAID outer there is no such command" in log, log)
code, log, _ = show(SAY + 'const a = { get broken() { throw new Error("getter broke") } }; '
    'Rt.call("change", a).catch(e => say(e.message)); Rt.call("change", ["find", 0, ""]).then(n => say("next " + n))')
check("a throwing getter rejects the promise without calling Rust", "SAID getter broke" in log
      and "SAID next 2" in log and "wrong arguments" not in log, log)
code, log, _ = show(SAY + 'Rt.state.find = { get nested() { Rt.state.find = "readme"; return 1 } }; '
    'Rt.call("change", ["find", 0, ""]).then(n => say(Rt.state.find + " " + n))')
check("a nested write during encoding wins", "SAID readme 1" in log and "invalid type" not in log, log)
code, log, _ = show(SAY + 'let changes = 0; Rt.said.connect(name => { if (name === "searched") ++changes }); '
    'Rt.state.find = "readme"; try { Rt.state.find = { get broken() { throw new Error("edit failed") } } } '
    'catch (e) { say(e.message) }; Rt.call("change", ["find", 0, ""]).then(n => say(Rt.state.find + " " + n + " " + changes))')
check("a failed edit restores both sides without calling the watcher", "SAID edit failed" in log
      and "SAID readme 1 1" in log and "invalid type" not in log, log)
code, log, _ = show(SAY + 'const p = Rt.call("change", ["find", 0, ""]); say(Rt.cancel(p)); p.then(n => say("ordered " + n))')
check("ordered commands cannot be cancelled", "SAID false" in log and "SAID ordered 2" in log, log)
code, log, _ = show(SAY + 'Rt.latest("change", ["add", 0, "Fox"]).catch(e => say(e.message)); '
    'Rt.call("change", ["find", 0, ""]).then(n => say("still " + n))')
check("latest refuses ordered mutations", "SAID latest requires a background command" in log and "SAID still 2" in log, log)
search = pathlib.Path(program).with_name("rt-search")
if search.is_file():
    code, log, _ = show(SAY + 'const p = Rt.call("search", "timeout"); p.catch(e => say(e.message)); '
        'say(Rt.cancel(p) + " " + Rt.cancel(p)); Rt.call("search", "retry").then(result => say("hits " + result[0]))', program=search)
    check("a background call cancels once and the next search answers", code == 0 and "SAID true false" in log and "SAID cancelled" in log and "SAID hits 10000" in log, log)
    code, log, _ = show(SAY + 'let lines = 0; const old = Rt.latest("search", "timeout", "box"); '
        'old.catch(e => say(e.message)); const p = Rt.latest("search", "retry", "box"); '
        'Rt.progress.connect((request, n) => { if (request === p) lines = n; if (request === old) say("stale") }); '
        'p.then(result => say("scanned " + lines + " hits " + result[0]))', program=search)
    check("latest drops superseded work and progress precedes the result", code == 0 and "SAID cancelled" in log
          and "SAID scanned 98304 hits 10000" in log and "SAID stale" not in log, log)
code, log, _ = show(SAY + 'Rt.said.connect((n, d) => { if (n === "searched") Qt.callLater(() => Rt.call("change", ["find", 0, ""]).then(n => say("found " + n))) }); Rt.state.find = "readme"')
check("what QML writes reaches Rust, and events come back", "SAID found 1" in log, log)
code, log, _ = show(SAY + 'say(Rt.state.uptime > 0 ? "ticks" : "stands")', 4000)
check("a thread keeps the window up to date", "SAID ticks" in log, log)

code, log, _ = show(SAY + 'const l = Rt.lists.notes, c = w => Rt.call("change", w); let gone = 0; l.rowsRemoved.connect((parent, first, last) => gone += last - first + 1); l.modelReset.connect(() => say("reset")); c(["add", 0, "Fox"]).then(() => { Rt.state.find = "change"; return c(["find", 0, ""]) }).then(() => { Rt.state.find = ""; return c(["find", 0, ""]) }).then(() => say(gone + " " + [0, 1, 2].map(i => l.get(i).key).join("")))', 2500)
check("a list reports removed rows and keeps its order without a reset", "SAID 2 312" in log and "reset" not in log, log)
code, log, _ = show(SAY + 'const list = Rt.lists.notes, first = hand.find("note1"); '
    'let changes = 0, removed = 0; list.modelReset.connect(() => say("reset")); '
    'list.dataChanged.connect(() => ++changes); '
    'list.rowsRemoved.connect((parent, start, end) => removed += end - start + 1); '
    'Rt.call("change", ["done", 1, ""]).then(() => Rt.call("change", ["drop", 2, ""])).then(() => { '
    'say([changes, removed, list.count, first === hand.find("note1"), first.done, list.get(0).done].join(" ")) })')
check("a keyed patch and removal preserve the surviving delegate", code == 0
      and "SAID 1 1 1 true true true" in log and "SAID reset" not in log, log)

# What a person does.
code, log, _ = show("\n".join(['hand.tap("new")', 'hand.type("fox")', 'hand.key("Return")', SAY + 'say(Rt.lists.notes.get(0).text)', 'hand.tap("note1", undefined, undefined, "right")', 'hand.key("Ctrl+F")', 'hand.type("change")', SAY + 'say(Rt.lists.notes.count + " " + find.input.activeFocus + " " + root.answer)']))
check("keys and buttons work as for a person", "SAID fox" in log and "SAID 1 true 1 here" in log, log)
code, log, _ = show('hand.tap("nobody")')
check("a hand says what it cannot find", 'nothing here is called "nobody"' in log, log)
code, log, _ = show(SAY + "const r = new XMLHttpRequest(); r.onreadystatechange = () => { if (r.readyState === 4) say(r.responseText.slice(0, 4)) }; r.open('GET', 'qrc:/about/README.md'); r.send()", QML_XHR_ALLOW_FILE_READ="1")
check("a file from elsewhere is in the program", "SAID # Rt" in log, log)
code, log, _ = show(SAY + "const r = new XMLHttpRequest(); r.onreadystatechange = () => { if (r.readyState === 4) say(r.response.byteLength > 500) }; r.responseType = 'arraybuffer'; r.open('GET', 'qrc:/qml/wave.frag.qsb'); r.send()", QML_XHR_ALLOW_FILE_READ="1")
check("a shader is compiled into the program", "SAID true" in log, log)

with tempfile.TemporaryDirectory() as d:
    plain = os.environ | {"QT_QPA_PLATFORM": "offscreen", "QT_QUICK_BACKEND": "software", "XDG_RUNTIME_DIR": d}
    board = pathlib.Path(d, "board")
    def replace(words):
        pathlib.Path(d, "new").write_text(words); os.replace(pathlib.Path(d, "new"), board)
    # Let the actual binding acknowledge each change, even on a busy runner.
    report = pathlib.Path(d, "board.log")
    script = SAY + 'Rt.state.find = "tea"; root.title = Qt.binding(() => { const v = Rt.state.board; say("board " + (v || "ready")); return "Notes " + v })'
    with report.open("w") as output:
        p = subprocess.Popen([program], env=plain | {"NOTES_BOARD": str(board), "RT_WAIT": "5000",
            "RT_SHOT": os.path.join(d, "shot.png"), "RT_SCRIPT": script}, stderr=output, stdout=subprocess.PIPE, text=True)
        try:
            wait_for(p, report, "SAID board ready")
            replace("milk")
            wait_for(p, report, "SAID board milk")
            replace("bread")
            out, _ = p.communicate(timeout=30)
        finally:
            if p.poll() is None:
                p.kill(); p.wait()
    log = report.read_text()
    check("a file that is made, then replaced, is followed", p.returncode == 0
        and 0 <= log.find("SAID board milk") < log.find("SAID board bread"), log)
    check("it finishes after the window closed", "was looking for tea" in out, out + log)

    first = subprocess.Popen([program], env=plain, stderr=subprocess.PIPE, text=True)
    time.sleep(1.5)
    second = subprocess.run([program, "buy", " "], env=plain, capture_output=True, text=True, timeout=20)
    empty = subprocess.run([program, " "], env=plain, capture_output=True, text=True, timeout=20) # refused by the first, in its own log
    other = subprocess.Popen([program], env=plain | {"XDG_RUNTIME_DIR": ""}, stderr=subprocess.PIPE, text=True)
    time.sleep(1)
    check("a second start hands its words over and ends", second.returncode == 0 and not second.stderr and first.poll() is None, second.stderr)
    check("without a runtime folder it runs alone", other.poll() is None)
    other.kill(); other.communicate(); first.kill(); log = first.communicate()[1]
    check("the words arrive in the first window", "change: write something first" in log, log)
    again = subprocess.Popen([program], env=plain, stderr=subprocess.PIPE, text=True)
    time.sleep(1); alive = again.poll() is None; again.kill(); log = again.communicate()[1]
    check("one that was killed leaves no trace", alive and not log.strip(), log)

# Save broken QML, repair it and continue the same script on the new window.
if pathlib.Path(program).parent.name == "debug":
    script = "\n".join([
        SAY + 'root.width = 600; say("ready")',
        SAY + 'say("kept " + root.title + " " + root.width)',
        SAY + 'say("still " + root.title + " " + root.width)',
        'root.close(); hand.tap("new"); hand.type("saved"); hand.key("Return")',
        SAY + 'say(root.title + " " + root.width + " " + Rt.lists.notes.get(0).text)',
        SAY + 'say("import " + root.title + " " + root.width)',
    ])
    with tempfile.TemporaryDirectory() as d:
        shot, report = pathlib.Path(d, "shot.png"), pathlib.Path(d, "log")
        # Only watch the private tree, not the script's own log and screenshots.
        tree = pathlib.Path(d, "app")
        main = shutil.copytree(pathlib.Path(__file__).parent.parent / "examples/notes/qml", tree / "qml") / "Main.qml"
        text = main.read_text()
        caption = main.with_name("Caption.qml")
        caption.write_text('import QtQuick\nQtObject { property string label: "New" }\n')
        def save(source, destination=main):
            new = tree / "new"
            new.write_text(source)
            new.replace(destination)
        env = os.environ | {"QT_QPA_PLATFORM": "offscreen", "QT_QUICK_BACKEND": "software", "RT_SHOT": str(shot),
                            "RT_WAIT": "1500", "RT_STEP": "1000", "RT_SCRIPT": script, "RT_TEST_ROOT": str(tree)}
        with report.open("w") as output:
            p = subprocess.Popen([program], env=env, stderr=output)
            try:
                wait_for(p, report, "SAID ready")
                save(text.replace('title: "Notes"', 'title: "Notes"; oops'))
                wait_for(p, report, "SAID kept")
                save("import QtQuick\nItem {}\n")
                wait_for(p, report, "SAID still")
                save(text.replace('title: "Notes"', 'Caption { id: caption }\n    title: caption.label; onClosing: event => event.accepted = false'))
                wait_for(p, report, "SAID New 600 saved")
                save('import QtQuick\nQtObject { property string label: "Updated" }\n', caption)
                p.wait(timeout=15)
            finally:
                if p.poll() is None:
                    p.kill(); p.wait()
        log = report.read_text()
        check("a mistake while writing keeps the window", 0 <= log.find("Main.qml:") < log.find("SAID kept Notes 600"), log)
        check("an accidental non-window root keeps the window", 0 <= log.find("expected a Window") < log.find("SAID still Notes 600"), log)
        check("a saved file is shown at once and takes input", "SAID New 600 saved" in log, log)
        check("editing only an imported component reloads its current contents", "SAID import Updated 600" in log, log)
        check("a canceled close keeps running and reload exits cleanly", p.returncode == 0 and shot.is_file(), log)
else:
    code, log, _ = show(SAY + 'say(root.title)', RT_TEST_ROOT="/missing-rt-test-root")
    check("release ignores the debug test tree", code == 0 and "SAID Notes" in log, log)
print("BAD:", bad)
sys.exit(bad > 0)
