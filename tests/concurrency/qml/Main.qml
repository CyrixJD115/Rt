import QtQuick
import Rt

Window {
    width: 240; height: 120; visible: true

    function check(ok, message) {
        if (!ok) throw new Error(message)
    }

    function rejected(promise, reason) {
        return promise.then(() => { throw new Error("expected " + reason) },
                            e => check(e.message === reason, "unexpected error: " + e.message))
    }

    // Measure from one Rust reply through QML to the next Rust completions.
    // The timings are diagnostics, never scheduler-dependent pass thresholds.
    function measure(name) {
        return Rt.call("ping").then(start => {
            const calls = [Rt.call(name), Rt.call(name), Rt.call("ping")]
            return Promise.all(calls).then(values => {
                const end = Math.max(values[0], values[1])
                console.log(name, "two 200 ms waits:", (end - start) / 1000,
                            "ms, ping:", (values[2] - start) / 1000, "ms")
            })
        })
    }

    // Progress proves the worker is occupied before we fill the queue.
    function hold(n, key) {
        const request = Rt.latest("hold", n, key)
        const started = new Promise((resolve, reject) => {
            function ready(p, value) {
                if (p !== request) return
                Rt.progress.disconnect(ready)
                if (value === n) resolve()
                else reject(new Error("progress delivered to wrong request"))
            }
            Rt.progress.connect(ready)
            request.catch(reject)
        })
        return { request, started }
    }

    function stream(key) {
        const p = Rt.latest("burst", 4096, key)
        let count = 0, last = -1, id = 0, ordered = true
        function progress(request, data) {
            if (request !== p) return
            ordered = ordered && (!id || id === data[0]) && last < data[1]
            id = data[0]
            last = data[1]
            ++count
        }
        Rt.progress.connect(progress)
        return p.then(actual => {
            Rt.progress.disconnect(progress)
            check(ordered && id === actual && last === 4095, "missing or stale progress")
            check(count < 4096, "no coalescing")
            console.log("burst", key, count, "signals for 4096 snapshots")
            return id
        })
    }

    // An argument getter runs during serialization. The superseded outer
    // call must never reach Rust or overwrite the inner request's key.
    function nested() {
        let inner
        const args = { get n() { inner = Rt.latest("burst", 1, "nested"); return 0 } }
        const outer = Rt.latest("burst", args, "nested")
        check(inner, "getter did not run")
        return Promise.all([rejected(outer, "cancelled"), inner])
    }

    // A progress signal arrives before this command's reply. If cancel
    // returns false, Rust has finished but QML still holds the old promise.
    function supersede(attempt) {
        const old = Rt.latest("burst", 1)
        let replacement
        function progress(p, data) {
            if (p !== old) return
            Rt.progress.disconnect(progress)
            if (!Rt.cancel(old)) replacement = Rt.latest("burst", 0)
        }
        Rt.progress.connect(progress)
        return rejected(old, "cancelled").then(() => {
            if (replacement) return replacement
            check(attempt < 20, "could not exercise a pending reply")
            return supersede(attempt + 1)
        })
    }

    function ordered() {
        let replies = [], next = 0
        for (let i = 0; i < 16; ++i) {
            const p = Rt.call("sequence", i)
            check(!Rt.cancel(p), "serial command cancelled")
            replies.push(p.then(n => check(n === next++, "serial reply order")))
        }
        return Promise.all(replies)
    }

    function cancel(p) {
        check(Rt.cancel(p), "cancel failed")
        check(!Rt.cancel(p), "cancel succeeded twice")
    }

    function saturate() {
        const a = hold(0, "a"), b = hold(1, "b")
        let replies = [rejected(a.request, "cancelled"), rejected(b.request, "cancelled")]
        return Promise.all([a.started, b.started]).then(() => {
            replies.push(rejected(Rt.latest("echo", 32, "a"), "cancelled"))
            const queued = Rt.latest("echo", 0, "a")
            replies.push(rejected(queued, "cancelled"))
            for (let i = 1; i < 32; ++i) {
                replies.push(Rt.call("echo", i).then(n => check(n === i, "wrong reply")))
            }
            return rejected(Rt.call("echo", 33), "command queue full")
                .then(ordered).then(() => {
                    cancel(queued)
                    const c = hold(2, "a")
                    replies.push(rejected(c.request, "cancelled"))
                    return c.started.then(() => {
                        cancel(c.request)
                        cancel(b.request)
                        return Promise.all(replies)
                    })
                })
        })
    }

    function shutdown() {
        const a = hold(3, "a"), b = hold(4, "b")
        return Promise.all([a.started, b.started]).then(() => {
            // Rust checks both running jobs observed cancellation, this
            // queued job never ran, and the finish hook ran exactly once.
            Rt.call("echo", 34)
            Qt.exit(0)
        })
    }

    Timer {
        interval: 10000; running: true
        onTriggered: { console.error("concurrency checks timed out"); Qt.exit(1) }
    }
    Component.onCompleted: {
        measure("serial")
            .then(() => measure("parallel"))
            .then(() => rejected(Rt.latest("ping"), "latest requires a background command"))
            .then(() => Promise.all([stream("a"), stream("b")]))
            .then(ids => check(ids[0] !== ids[1], "duplicate task ID"))
            .then(() => supersede(0))
            .then(nested)
            .then(saturate)
            .then(() => rejected(Rt.call("fail"), "it stopped halfway"))
            .then(shutdown)
            .catch(e => { console.error(e, e.stack); Qt.exit(1) })
    }
}
