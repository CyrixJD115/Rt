import QtQuick
import Rt

Window {
    id: root
    title: "System activity"
    width: 660; height: 430; minimumWidth: 460; minimumHeight: 380
    visible: true
    color: "#131e2c"
    property bool running: false
    property string problem: ""

    function start(meter, command) {
        const request = Rt.latest(command)
        meter.pending = request
        request.catch(error => {
            if (meter.pending !== request || error.message === "cancelled") return
            problem = meter.label + " · " + error.message
            pause()
        })
    }
    function pause() {
        running = false
        for (const meter of [cpu, memory]) {
            const request = meter.pending
            meter.pending = null
            if (request) Rt.cancel(request)
        }
    }
    function resume() {
        running = true
        problem = ""
        start(cpu, "cpu")
        start(memory, "memory")
    }
    Component.onCompleted: resume()
    Connections {
        target: Rt
        function onProgress(request, value) {
            if (request === cpu.pending) cpu.record(value)
            if (request === memory.pending) {
                const [used, total] = value
                memory.record(100 * used / total)
                memory.detail = used.toFixed(1) + " of " + total.toFixed(1) + " GiB"
            }
        }
    }

    Column {
        anchors { fill: parent; margins: 26 }
        Item {
            width: parent.width; height: 60
            Text {
                text: root.title; color: "#eff6ff"
                font { pixelSize: 26; weight: Font.DemiBold }
            }
            Rectangle {
                id: toggle
                objectName: "toggle"
                anchors.right: parent.right
                width: 104; height: 36; radius: 18
                color: tap.pressed ? "#45637e" : hover.hovered ? "#355371" : "#293e56"
                Accessible.role: Accessible.Button
                Accessible.name: caption.text
                Accessible.onPressAction: toggle.activate()
                function activate() { root.running ? root.pause() : root.resume() }
                Text {
                    id: caption
                    anchors.centerIn: parent; text: root.running ? "Pause" : "Resume"
                    color: "#eff6ff"; font { pixelSize: 15; weight: Font.DemiBold }
                }
                HoverHandler { id: hover; cursorShape: Qt.PointingHandCursor }
                TapHandler { id: tap; onTapped: toggle.activate() }
                Shortcut { sequence: "Space"; onActivated: toggle.activate() }
            }
        }
        Meter {
            id: cpu
            width: parent.width; height: (parent.height - 96) / 2
            label: "CPU"; detail: "All processors"; ink: "#72d8ec"
        }
        Meter {
            id: memory
            width: parent.width; height: cpu.height
            label: "Memory"; ink: "#ffad76"
        }
        Item {
            width: parent.width; height: 36
            Text {
                anchors.bottom: parent.bottom
                width: parent.width; elide: Text.ElideRight; textFormat: Text.PlainText
                text: root.problem || (root.running ? "Sampling every " + Rt.state.interval + " ms" : "Paused")
                color: root.problem ? "#ff9b9b" : "#abc1d8"; font.pixelSize: 13
            }
            Text {
                anchors { bottom: parent.bottom; right: parent.right }
                visible: !root.problem
                text: "Last " + cpu.capacity + " samples"; color: "#abc1d8"; font.pixelSize: 13
            }
        }
    }
}
