import QtQuick
import Rt

Window {
    id: root
    visible: true
    width: 240; height: 120
    readonly property var rows: Rt.lists.rows
    property int inserted: 0
    property int removed: 0
    property int resets: 0
    property int changes: 0
    Connections {
        target: root.rows
        function onRowsInserted(parent, first, last) { root.inserted += last - first + 1 }
        function onRowsRemoved(parent, first, last) { root.removed += last - first + 1 }
        function onDataChanged() { ++root.changes }
        function onModelReset() { ++root.resets }
    }

    function check(ok, message) {
        if (!ok) throw new Error(message)
    }

    function report(size, name, samples) {
        const first = samples[0]
        samples.sort((a, b) => a - b)
        const ms = p => (samples[Math.ceil(p * samples.length / 100) - 1] / 1e6).toFixed(5)
        console.log(size, name, samples.length, ms(50), ms(95), ms(99), (first / 1e6).toFixed(5))
    }

    function measure(size, delta) {
        const step = op => Rt.call("step", [delta, op, size])
        const model = delta ? "edits" : "snapshot"
        const edits = [], appends = [], removes = []
        let i = 0
        function next(ns) {
            // Call i reports the duration of the previous request.
            const sample = i - 1
            if (sample > 0) {
                if (sample <= 100) edits.push(ns)
                else if (sample % 2) appends.push(ns)
                else removes.push(ns)
            }
            if (i === 1) check(rows.get(size / 2).mark === true, "middle edit")
            if (i === 101) check(rows.get(size + 99).key === size + 100, "last appended key")
            if (i === 301) {
                check(rows.count === size && !resets && changes === 100, "edit count")
                check(inserted === 10000 && removed === 10000, "structural count")
                check(rows.get(size - 1).key === size && rows.get(size / 2).mark === false, "result")
                report(size, model + " edit", edits)
                report(size, model + " append", appends)
                report(size, model + " remove", removes)
                return
            }
            ++i
            const op = i === 301 ? "stop" : i <= 100 ? "edit" : i % 2 ? "append" : "remove"
            return step(op).then(next)
        }
        return step("seed").then(() => {
            resets = changes = inserted = removed = 0
            return next()
        })
    }
    Checks { id: checks }
    Timer {
        interval: 120000; running: true
        onTriggered: { console.error("model checks timed out"); Qt.exit(1) }
    }
    Component.onCompleted: {
        let chain = checks.run(check)
        if (Rt.state.benchmark) {
            console.log("rows mode operation samples p50_ms p95_ms p99_ms first_ms")
            for (const size of [5000, 50000]) {
                chain = chain.then(() => measure(size, false)).then(() => measure(size, true))
            }
        }
        chain.then(() => {
            console.log("model checks passed")
            return Rt.call("done")
        }).catch(e => { console.error(e, e.stack); Qt.exit(1) })
    }
}
