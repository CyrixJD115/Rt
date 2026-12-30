import QtQuick
import Rt

Window {
    id: root
    width: 320; height: 200; visible: true
    property int rounds: 0
    property int swaps: 0
    property int pulses: 0
    property int progress: 0
    property var current
    property bool busy: false
    onFrameSwapped: ++swaps
    ListView {
        id: view
        anchors.fill: parent
        model: Rt.lists.rows
        delegate: Text {
            required property int key
            required property int stamp
            text: key + "   " + stamp
            height: 20
        }
        NumberAnimation on contentY {
            from: 0; to: 4800; duration: 4000; loops: Animation.Infinite
        }
    }

    function fail(e) {
        console.error("soak failed in round", rounds, String(e))
        Qt.exit(1)
    }
    Connections {
        target: Rt
        function onSaid(name, data) {
            if (name !== "pulse" || data !== ++root.pulses) root.fail("event order")
        }
        function onProgress(request, value) {
            if (request !== root.current || value !== ++root.progress) root.fail("stale progress")
        }
    }

    // One bounded burst per timer tick. Start a fresh chain each round.
    function step() {
        busy = true
        const n = ++rounds
        Rt.state.ack = n
        const stale = Rt.latest("work", -n).then(
            () => { throw new Error("stale result") },
            e => { if (e.message !== "cancelled") throw e })
        current = Rt.latest("work", n)
        Promise.all([Rt.call("step", n), current, stale]).then(values => {
            if (values[0][0] !== n || values[1] !== n || pulses !== n || progress !== n ||
                Rt.state.epoch !== n || Rt.state.watches !== n || Rt.state.odd !== (n % 2 === 1) ||
                view.count !== 256 || view.model.get(n % 256).stamp !== n)
                throw new Error("inconsistent delivery")
            watchdog.restart()
            if (values[0][1]) {
                Rt.call("done", [n, swaps]).then(() => Qt.exit(0), fail)
            } else if (n % 8) {
                Qt.callLater(root.step)
            } else {
                busy = false
            }
        }).catch(fail)
    }
    Timer {
        interval: 16; repeat: true; running: true
        onTriggered: if (!root.busy) root.step()
    }
    Timer {
        id: watchdog
        interval: 15000; running: true
        onTriggered: root.fail("stalled")
    }
}
