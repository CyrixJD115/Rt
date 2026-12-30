import QtQuick
import Rt

Window {
    id: root
    title: "Line finder"
    width: 520; height: 560; minimumWidth: 320; minimumHeight: 240
    visible: true
    color: "#0b1322"
    property var pending: null
    property int scanned: 0
    property int total: 0
    property string problem: ""

    function search() {
        const request = Rt.latest("search", query.text)
        pending = request
        scanned = 0
        problem = ""
        request.then(result => {
            // A handler for an already settled promise can still be pending.
            if (request !== pending) return
            pending = null
            total = result[0]
            rows.model = result[1]
            rows.positionViewAtBeginning()
        }, error => {
            if (request !== pending) return
            pending = null
            problem = error.message
            rows.model = []
        })
    }
    Connections {
        target: Rt
        function onProgress(request, lines) {
            if (request === root.pending) root.scanned = lines
        }
    }
    Component.onCompleted: search()
    Shortcut { sequence: "Ctrl+F"; onActivated: { query.forceActiveFocus(); query.selectAll() } }

    Column {
        anchors { fill: parent; margins: 20 }
        spacing: 10
        Text {
            text: Rt.state.source; textFormat: Text.PlainText; elide: Text.ElideMiddle
            width: parent.width; color: "#9eb5d3"; font.pixelSize: 13
        }
        Rectangle {
            width: parent.width; height: 40
            color: "#111d33"; border.color: query.activeFocus ? "#7bf4db" : "#263a5c"
            TextInput {
                id: query
                objectName: "query"
                anchors { fill: parent; margins: 10 }
                color: "#edf4ff"; font.pixelSize: 15; clip: true; focus: true
                onTextEdited: root.search()
                Keys.onEscapePressed: { clear(); root.search() }
            }
            Text {
                anchors { left: parent.left; leftMargin: 11; verticalCenter: parent.verticalCenter }
                visible: !query.text; text: "Find in lines"; color: "#9eb5d3"; font.pixelSize: 15
            }
        }
        Text {
            id: status
            width: parent.width; font.pixelSize: 13; textFormat: Text.PlainText; elide: Text.ElideRight
            color: root.problem ? "#ff8192" : "#7bf4db"
            text: {
                if (root.problem) return root.problem
                if (root.pending) return root.scanned ? root.scanned + " lines scanned…" : "Searching…"
                if (!root.total) return "No matches"
                if (root.total === 1) return "1 match"
                return (rows.count < root.total ? rows.count + " of " : "") + root.total + " matches"
            }
        }
        ListView {
            id: rows
            width: parent.width; height: parent.height - y; clip: true; spacing: 2
            delegate: Rectangle {
                id: hit
                required property var modelData
                width: ListView.view.width; height: 32; color: "#0f1a2e"
                Text {
                    x: 10; width: 55; horizontalAlignment: Text.AlignRight; anchors.verticalCenter: parent.verticalCenter
                    text: hit.modelData[0]; color: "#9eb5d3"; font.pixelSize: 12
                }
                Text {
                    anchors { fill: parent; leftMargin: 80; rightMargin: 10 }
                    text: hit.modelData[1]; textFormat: Text.PlainText; elide: Text.ElideRight
                    verticalAlignment: Text.AlignVCenter; color: "#edf4ff"; font.pixelSize: 14
                }
            }
        }
    }
}
