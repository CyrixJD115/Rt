#!/usr/bin/env python3
"""Runs the example's real window, without a screen. usage: tests/window.py PROGRAM"""
import os, pathlib, subprocess, sys, tempfile, time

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

SAY = 'function say(w) { console.warn("SAID " + w) }; '
code, log, size = show()
check("shows a window", code == 0 and size > 2000, log)
check("says nothing on its own", not log.strip(), log)
code, log, _ = show(SAY + 'say(Rt.lists.notes.count + " " + Rt.state.found); Rt.call("change", ["add", 0, "Fox"]).then(n => say("now " + n + " " + Rt.lists.notes.count + " " + Rt.lists.notes.get(0).text))')
check("begins with what Rust gave", "SAID 2 2" in log, log)
check("a command answers, after what it changed", "SAID now 3 3 Fox" in log, log)
code, log, _ = show(SAY + 'Rt.call("change", ["add", 0, " "]).then(() => say("yes"), e => say("no: " + e.message))')
check("a mistake is a refused promise", "SAID no: write something first" in log, log)
code, log, _ = show(SAY + 'Rt.call("nope").catch(e => say(e.message)); Rt.call("change", 3).catch(e => say(e.message))')
check("no such command", "SAID there is no such command" in log, log)
check("wrong arguments", "SAID wrong arguments" in log, log)
code, log, _ = show(SAY + 'Rt.said.connect((n, d) => { if (n === "searched") Qt.callLater(() => Rt.call("change", ["find", 0, ""]).then(n => say("found " + n))) }); Rt.state.find = "readme"')
check("what QML writes reaches Rust, and events come back", "SAID found 1" in log, log)
code, log, _ = show(SAY + 'say(Rt.state.uptime > 0 ? "ticks" : "stands")', 4000)
check("a thread keeps the window up to date", "SAID ticks" in log, log)

code, log, _ = show(SAY + 'const l = Rt.lists.notes, c = w => Rt.call("change", w); let gone = 0; l.rowsRemoved.connect(() => gone++); l.modelReset.connect(() => say("reset")); c(["add", 0, "Fox"]).then(() => { Rt.state.find = "change"; return c(["find", 0, ""]) }).then(() => { Rt.state.find = ""; return c(["find", 0, ""]) }).then(() => say(gone + " " + [0, 1, 2].map(i => l.get(i).key).join("")))', 2500)
check("a list changes row by row and keeps its order", "SAID 2 312" in log and "reset" not in log, log)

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
    # Read back through its own script; the file changes while it runs.
    p = subprocess.Popen([program], env=plain | {"NOTES_BOARD": str(board), "RT_WAIT": "5000", "RT_STEP": "1000", "RT_SHOT": os.path.join(d, "shot.png"),
        "RT_SCRIPT": "\n".join([SAY + 'say("board " + Rt.state.board)'] * 2 + ['Rt.state.find = "tea"'])}, stderr=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    time.sleep(1.2); replace("milk"); time.sleep(1.9); replace("bread")
    out, log = p.communicate(timeout=30)
    check("a file that is made, then replaced, is followed", log.count("SAID") == 2 and "SAID board milk" in log and "SAID board bread" in log, log)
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

# While it is being written: another folder, changed as it runs.
if "debug" in program:
    main = pathlib.Path(__file__).parent.parent / "examples/notes/qml/Main.qml"
    text = main.read_text()
    p = subprocess.Popen([program], env=os.environ | {"QT_QPA_PLATFORM": "offscreen", "QT_QUICK_BACKEND": "software"}, stderr=subprocess.PIPE, text=True)
    try:
        time.sleep(1.5); main.write_text(text.replace('title: "Notes"', 'title: "Notes"; oops'))
        time.sleep(1); alive = p.poll() is None
        main.write_text(text.replace('title: "Notes"', 'title: "Notes"; Component.onCompleted: console.warn("SAID saved")'))
        time.sleep(1)
    finally:
        main.write_text(text); time.sleep(.6); p.terminate(); log = p.communicate()[1]
    check("a mistake while writing keeps the window", alive, log)
    check("a saved file is shown at once", "SAID saved" in log, log)
print("BAD:", bad)
sys.exit(bad > 0)
