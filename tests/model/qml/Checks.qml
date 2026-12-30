import QtQuick
import Rt

Item {
    id: root
    readonly property var rows: Rt.lists.checks
    property var signalsSeen: []
    Connections {
        target: root.rows
        function onRowsInserted(parent, first, last) { root.signalsSeen.push(["insert", first, last]) }
        function onRowsRemoved(parent, first, last) { root.signalsSeen.push(["remove", first, last]) }
        function onRowsMoved(parent, first, last, destination, to) { root.signalsSeen.push(["move", first, last, to]) }
        function onCountChanged() { root.signalsSeen.push(["count", root.rows.count]) }
        function onDataChanged(first, last, roles) { root.signalsSeen.push(["data", first.row, last.row, ...roles]) }
        function onModelReset() { root.signalsSeen.push(["reset"]) }
    }
    Repeater {
        id: delegates
        model: root.rows
        delegate: Item { required property int key; required property var mark }
    }

    function run(check) {
        const first = delegates.itemAt(0)
        const second = delegates.itemAt(1)
        const edit = batch => {
            signalsSeen = []
            return Rt.call("edit", batch)
        }
        const expect = expected => {
            const actual = JSON.stringify(signalsSeen)
            check(actual === JSON.stringify(expected), "expected " + JSON.stringify(expected) + ", got " + actual)
        }
        let markRole
        return edit([{patch: ["1", {key: 777, mark: true}]}]).then(() => {
            check(first.key === 1 && first.mark === true && rows.get(0).key === 1, "patch changed key")
            markRole = signalsSeen[0][3]
            check(markRole > 0, "missing mark role")
            expect([["data", 0, 0, markRole]])
            return edit([{patch: [1, {mark: true}]}, {remove: 404}, {patch: [404, {mark: 1}]},
                         {before: [1, 404]}, {before: [1, 1]}, {before: [1, 2]}, {end: 3}])
        }).then(() => {
            expect([])
            return edit([{upsert: {key: 1, mark: 1}}])
        }).then(() => {
            expect([["data", 0, 0, markRole]])
            check(first.mark === 1, "JSON type change")
            return edit([{upsert: {key: 1}}])
        }).then(() => {
            expect([["data", 0, 0, markRole]])
            check(first.mark === undefined && rows.get(0).mark === undefined, "upsert kept a missing role")
            return edit([{before: [1, 3]}])
        }).then(() => {
            expect([["move", 0, 0, 2]])
            check(delegates.itemAt(1) === first && delegates.itemAt(0) === second, "forward move")
            return edit([{end: 2}, {before: [3, 1]}])
        }).then(() => {
            expect([["move", 0, 0, 3], ["move", 1, 1, 0]])
            check(delegates.itemAt(1) === first && delegates.itemAt(2) === second, "backward move")
            return edit([{upsert: {key: 4, mark: true}}, {upsert: {key: 5, mark: true}}])
        }).then(() => {
            expect([["insert", 3, 4], ["count", 5]])
            return edit([{remove: 5}, {remove: 4}])
        }).then(() => {
            expect([["remove", 3, 4], ["count", 3]])
            return edit([{remove: 3}, {upsert: {key: 3, mark: true}}, {patch: [3, {mark: false}]}])
        }).then(() => {
            expect([["remove", 0, 0], ["insert", 2, 2], ["data", 2, 2, markRole]])
            check(delegates.itemAt(0) === first && rows.get(2).mark === false, "ordered edits")
            return edit([{patch: [2, {note: "new role"}]}])
        }).then(() => {
            expect([["reset"]])
            check(rows.get(1).note === "new role", "new role missing")
            delegates.model = null
            const all = Array.from({length: 160}, (_, i) => ({key: i + 1, mark: false}))
            return Rt.call("snapshot", all)
        }).then(() => {
            // Over 32 disjoint ranges take the layout-change path. The index
            // must point at new positions for later edits in this same batch.
            const gone = Array.from({length: 80}, (_, i) => ({remove: 2 * (i + 1)}))
            return edit(gone.concat([{patch: [159, {mark: true}]}, {before: [159, 1]},
                                     {upsert: {key: 2, mark: false}}]))
        }).then(() => {
            expect([["remove", 80, 159], ["data", 79, 79, markRole], ["move", 79, 79, 0],
                    ["insert", 80, 80], ["count", 81]])
            for (let i = 0; i <= 80; ++i) {
                const key = i === 0 ? 159 : i === 80 ? 2 : 2 * i - 1
                check(rows.get(i).key === key && rows.get(i).mark === (i === 0), "fragmented removal")
            }
            return edit([{upsert: {key: 161, extra: true}}, {remove: 159}, {remove: 159},
                         {remove: 2}, {before: [161, 1]}, {patch: [161, {mark: true, extra: false}]}])
        }).then(() => {
            expect([["reset"], ["count", 80]])
            check(rows.get(0).key === 161 && rows.get(0).mark && !rows.get(0).extra, "edits during role reset")
            return Rt.call("snapshot", [])
        }).then(() => {
            // Rebuild from empty, reference pending inserts, and match keys as strings.
            return edit([{upsert: {key: "2", mark: {old: true}, note: "keep"}},
                         {upsert: {key: "job/α", mark: true}}, {patch: [2, {mark: {nested: [1]}}]},
                         {before: ["job/α", "2"]}])
        }).then(() => {
            expect([["insert", 0, 1], ["data", 0, 0, markRole], ["move", 1, 1, 0], ["count", 2]])
            const row = rows.get(1)
            check(row.key === "2" && row.note === "keep" && row.mark.old === undefined
                  && row.mark.nested[0] === 1, "partial nested edit")
            // Key equality uses string values. An ambiguous snapshot must
            // discard the old index and refuse edits until a valid snapshot.
            return Rt.call("snapshot", [{key: 2, mark: true}, {key: "2", mark: false}])
        }).then(() => edit([{remove: 2}, {upsert: {key: 3}}])).then(() => {
            expect([])
            check(rows.count === 2 && rows.get(0).mark && !rows.get(1).mark, "edited ambiguous keys")
            return Rt.call("snapshot", [{key: 2, mark: false}])
        }).then(() => edit([{upsert: {mark: true}}, {patch: ["2", {mark: true}]}])).then(() => {
            expect([["data", 0, 0, markRole]])
            check(rows.count === 1 && rows.get(0).mark, "failed to recover a valid index")
            return mixed(check)
        })
    }

    // Force a large layout change, then compare mixed batches against plain JS.
    function mixed(check) {
        const expected = Array.from({length: 160}, (_, i) => ({key: i + 1, mark: false}))
        let seed = 42
        function random(limit) {
            seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
            return seed % limit
        }
        function batch(turn) {
            const edits = []
            for (let i = 0; i < 8; ++i) {
                const key = 1 + random(220), at = expected.findIndex(r => r.key === key)
                const mark = random(7) < 3
                switch (random(5)) {
                case 0:
                    edits.push({upsert: {key, mark}})
                    expected[at < 0 ? expected.length : at] = {key, mark}
                    break
                case 1:
                    edits.push({remove: key})
                    if (at >= 0) expected.splice(at, 1)
                    break
                case 2:
                    edits.push({patch: [key, {mark}]})
                    if (at >= 0) expected[at].mark = mark
                    break
                case 3:
                    const other = expected[random(expected.length)].key
                    edits.push({before: [key, other]})
                    if (at >= 0 && key !== other) {
                        const item = expected.splice(at, 1)[0]
                        expected.splice(expected.findIndex(r => r.key === other), 0, item)
                    }
                    break
                case 4:
                    edits.push({end: key})
                    if (at >= 0) expected.push(expected.splice(at, 1)[0])
                }
            }
            return Rt.call("edit", edits).then(() => {
                check(rows.count === expected.length, "length after batch " + turn)
                for (let i = 0; i < expected.length; ++i) {
                    const got = rows.get(i)
                    check(got.key === expected[i].key && got.mark === expected[i].mark, "batch " + turn + " row " + i)
                }
                if (turn % 16 === 0) return Rt.call("snapshot", expected.reverse())
            })
        }
        let chain = Rt.call("snapshot", expected).then(() => Rt.call("snapshot", expected.reverse()))
        signalsSeen = []
        for (let round = 1; round <= 128; ++round) chain = chain.then(() => batch(round))
        return chain.then(() => {
            check(!signalsSeen.some(event => event[0] === "reset"), "mixed batches reset model")
        })
    }
}
