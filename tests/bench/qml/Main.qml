import QtQuick
import Rt

Window {
    id: root
    width: 320; height: 180; visible: true
    Text { id: label; text: Rt.state.tick; anchors.centerIn: parent }
    property var report: ({ samples: {}, resets: {}, failures: [], swaps: {} })
    property int resets: 0
    property int events: 0
    property int observed: 0
    readonly property int tick: Rt.state.tick
    onTickChanged: ++observed
    readonly property var pulse: Rt.state.pulse
    onPulseChanged: if (pulse) Rt.state.ack = pulse
    property var drained
    property var frames: []
    property var tapStamp
    property var feed: null
    property int edits: 0
    property int swaps: 0
    onFrameSwapped: if (anim.running) ++swaps
    ListView {
        id: view
        anchors.fill: parent
        interactive: false
        visible: root.feed !== null
        model: root.feed
        delegate: Rectangle {
            required property int key
            required property bool mark
            width: ListView.view.width; height: 20
            color: mark ? "#66e5b8" : (key % 2 ? "#f1f5fc" : "#ffffff")
            Text {
                x: 8
                text: "Job " + parent.key + (parent.mark ? "   Complete" : "   Pending")
            }
        }
    }
    NumberAnimation {
        id: scroll
        target: view; property: "contentY"
        from: 0; to: 1600; duration: 2000
    }
    Connections {
        target: root.feed
        function onDataChanged() { ++root.edits }
        function onModelReset() { root.check(!anim.running, "scroll reset") }
    }
    MouseArea {
        objectName: "button"
        anchors.fill: parent
        onClicked: if (root.tapStamp) Rt.state.ack = [4294967295, root.tapStamp]
    }
    Rectangle {
        width: 20; height: 20
        NumberAnimation on x { from: 0; to: 300; duration: 1000; loops: Animation.Infinite; running: anim.running }
    }
    FrameAnimation {
        id: anim
        running: false
        onTriggered: if (currentFrame > 1) root.frames.push(Math.round(frameTime * 1e9))
    }
    Connections {
        target: Rt
        function onSaid(name, data) {
            if (name === "tick") root.check(++root.events === data, "event order")
            if (name === "pulse") Rt.state.ack = data
            if (name === "tap") {
                root.tapStamp = data
                hand.tap("button")
                root.tapStamp = 0
            }
            if (name === "drain") Rt.state.ack = [0, 0]
            if (name === "drained") root.drained(data)
        }
    }
    Connections {
        target: Rt.lists.rows
        function onModelReset() { ++root.resets }
    }

    function check(ok, message) {
        if (!ok && !report.failures.includes(message)) report.failures.push(message)
    }
    function step(kind, n) { return Rt.call("step", [kind, n]) }
    function measure(kind, size, count) {
        const key = size ? kind + "_" + size : kind
        let i = 0, samples = []
        function next(ns) {
            // Ignore setup. One last call collects the final duration.
            if (i > 1) samples.push(ns)
            if (i > count) {
                report.samples[key] = samples
                report.resets[key] = resets
                check(!resets, key + " reset")
                if (kind === "state") check(observed === count && tick === count, "state delivery")
                if (kind === "event") check(events === count, "event count")
                const rows = Rt.lists.rows
                check(rows.count === size, key + " count")
                for (let j = 0; j < size; ++j) {
                    const value = rows.get(j)
                    const expected = kind === "reverse" && count % 2 ? size - j : j + 1
                    check(value.key === expected, key + " order")
                    check(value.mark === (kind === "edit" && !!(count % 2) && j === 0), key + " field")
                }
                return
            }
            ++i
            return step(i > count ? "stop" : kind, i).then(next)
        }
        return step("seed", size).then(() => { resets = 0; return next() })
    }
    function load(rate) {
        frames = []
        swaps = edits = 0
        if (Rt.state.scroll) {
            feed = Rt.lists.feed
            scroll.restart()
        }
        anim.start()
        return new Promise((resolve, reject) => {
            drained = samples => {
                anim.stop()
                report.swaps[rate] = swaps
                if (feed) {
                    scroll.stop()
                    check(view.count === 5000 && view.contentY > 1200 && view.itemAtIndex(view.indexAt(2, view.contentY + 10)),
                          rate + " visible scrolling delegate")
                    check(edits === 40, rate + " scroll edits")
                    for (let i = 0; i < 40; ++i)
                        check(feed.get(4 + i * 2).mark, rate + " scroll marks")
                }
                report.samples["state_" + rate] = samples[0]
                report.samples["event_" + rate] = samples[1]
                report.samples["tap_" + rate] = samples[2]
                report.samples["animation_" + rate] = frames
                const total = rate * 2, states = Math.ceil(total / 3)
                check(samples[0].length === states, rate + " state acknowledgements")
                check(samples[1].length === total - states, rate + " event acknowledgements")
                check(samples[2].length === 40, rate + " synthetic taps")
                check(frames.length > 0, rate + " animation")
                resolve()
            }
            Rt.call("stress", rate).catch(reject)
        })
    }

    Checks { id: checks }
    Component.onCompleted: {
        let chain = Rt.call("ready").then(ns => { report.samples.ready = [ns] })
        for (const test of [["command",0,1000], ["state",0,1000], ["event",0,1000],
                            ["splice",1000,100], ["edit",5000,31], ["edit",5001,31],
                            ["reverse",1000,11], ["reverse",5000,5], ["reverse",5001,11]]) {
            chain = chain.then(() => measure(test[0], test[1], test[2]))
        }
        chain = chain.then(() => checks.run(check))
        if (Rt.state.stress) {
            for (const rate of [100, 1000, 10000]) {
                if (Rt.state.scroll) chain = chain.then(() => Rt.call("resetFeed"))
                chain = chain.then(() => load(rate))
            }
        }
        chain.then(() => {
            report.graphicsApi = label.GraphicsInfo.api
            report.scroll = Rt.state.scroll
            return Rt.call("finish", report)
        }).catch(error => { console.error(error, error.stack); Qt.exit(1) })
    }
}
