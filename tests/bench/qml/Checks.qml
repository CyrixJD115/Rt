import QtQuick
import Rt

// Separate model so that observing signals and creating delegates don't pollute timings.
Item {
    id: root
    readonly property var list: Rt.lists.checks
    property int resets: 0
    property int inserted: 0
    property int removed: 0
    property int moved: 0
    property var roles: []
    Connections {
        target: root.list
        function onModelReset() { ++root.resets }
        function onRowsInserted(parent, first, last) { root.inserted += last - first + 1 }
        function onRowsRemoved(parent, first, last) { root.removed += last - first + 1 }
        function onRowsMoved(parent, first, last) { root.moved += last - first + 1 }
        function onDataChanged(first, last, fields) { root.roles.push(Array.from(fields)) }
    }
    Repeater {
        id: delegates
        model: root.list
        delegate: Item { required property int key; required property var mark }
    }
    function run(check) {
        const a = { key: 1, mark: false }, b = { key: 2, mark: false }, c = { key: 3, mark: false }
        const first = delegates.itemAt(0)
        const all = Array.from({ length: 256 }, (_, i) => ({ key: i + 1, mark: false }))
        const odds = all.filter(row => row.key % 2)
        const replace = rows => Rt.call("replace", rows)
        return replace([a, b, c]).then(() => {
            check(inserted === 2 && list.count === 3, "insertion")
            return replace([c, a, b])
        }).then(() => {
            check(moved > 0 && delegates.itemAt(1) === first && first.key === 1, "delegate move")
            return replace([c, a])
        }).then(() => {
            check(removed === 1 && list.count === 2 && list.get(1).key === 1, "removal")
            return replace([c, { key: 1, mark: true }])
        }).then(() => {
            check(roles.length === 1 && roles[0].length === 1 && first.mark === true, "role change")
            return replace([c, { key: 1, mark: 1 }])
        }).then(() => {
            check(roles.length === 2 && first.mark === 1, "role type change")
            return replace([c, { key: 1 }])
        }).then(() => {
            check(roles.length === 3 && roles[2].length === 1 && roles[2][0] === roles[0][0]
                  && first.mark === undefined, "role removal")
            return replace([c, { key: 1, mark: { inner: [true] } }])
        }).then(() => replace([c, { key: 1, mark: { inner: [1] } }])).then(() => {
            check(first.mark.inner[0] === 1 && list.get(1).mark.inner[0] === 1, "nested role type change")
            check(resets === 0, "unexpected reset")
            delegates.model = null
            return replace([a, a])
        }).then(() => replace([a])).then(() => {
            check(list.count === 1 && list.get(0).key === 1, "duplicate key recovery")
            return replace([a, { mark: true }])
        }).then(() => replace([b, a])).then(() => {
            check(list.count === 2 && list.get(0).key === 2 && list.get(1).key === 1, "missing key recovery")
            return replace(all)
        }).then(() => {
            resets = inserted = removed = 0
            return replace(odds)
        }).then(() => {
            check(removed === 128 && list.count === 128 && odds.every((r, i) => list.get(i).key === r.key),
                  "alternating removals")
            return replace(all)
        }).then(() => {
            check(inserted === 128 && list.count === 256 && all.every((r, i) => list.get(i).key === r.key),
                  "alternating insertions")
            check(resets === 0, "alternating rows reset")
        })
    }
}
