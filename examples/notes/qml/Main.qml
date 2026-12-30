import QtQuick
import Rt

Window {
    id: root
    width: 460; height: 560
    visible: true
    title: "Notes"
    color: "#0b1322"
    property string problem: ""
    property string answer: ""

    function change(what, id, text) {
        return Rt.call("change", [what, id ?? 0, text ?? ""]).then(n => { problem = ""; answer = n + " here" }, e => problem = e.message);
    }
    Connections {
        target: Rt
        function onSaid(name, data) {
            if (name === "searched") root.change("find")
            if (name === "words") root.change("add", 0, data)
        }
    }

    Shortcut { sequence: "Ctrl+F"; onActivated: find.input.forceActiveFocus() }
    // `wave.frag` in this folder, compiled into the program. Drawn without a
    // graphics card there is only the plain colour.
    ShaderEffect {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: 60
        property color tone: "#7bf4db"
        fragmentShader: "qrc:/qml/wave.frag.qsb"
    }

    component Field: Rectangle {
        property alias input: input
        property string hint
        width: parent.width; height: 38
        color: "#111d33"; border { width: 1; color: input.activeFocus ? "#7bf4db" : "#263a5c" }
        TextInput { id: input; anchors { fill: parent; margins: 10 } color: "#edf4ff"; font.pixelSize: 14; clip: true }
        Text { anchors { fill: parent; margins: 10 } visible: !input.text; text: parent.hint; color: "#5f77a0"; font.pixelSize: 14 }
    }

    Column {
        anchors { fill: parent; margins: 20 }
        spacing: 10
        Field { objectName: "new"; hint: "A new note"; input.focus: true; input.onAccepted: { root.change("add", 0, input.text); input.clear() } }
        Field { id: find; objectName: "find"; hint: "Find"; input.onTextEdited: Rt.state.find = input.text }
        ListView {
            width: parent.width; height: 380; spacing: 6; clip: true
            model: Rt.lists.notes
            add: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 200 } }
            displaced: Transition { NumberAnimation { property: "y"; duration: 200 } }
            delegate: Rectangle {
                id: note
                objectName: "note" + key
                required property int key
                required property string text
                required property bool done
                width: ListView.view.width; height: 40
                color: "#0f1a2e"
                Text { anchors { left: parent.left; leftMargin: 12; verticalCenter: parent.verticalCenter } text: note.text; color: note.done ? "#5f77a0" : "#edf4ff"; font { pixelSize: 14; strikeout: note.done } }
                TapHandler { acceptedButtons: Qt.LeftButton; onTapped: root.change("done", note.key) }
                TapHandler { acceptedButtons: Qt.RightButton; onTapped: root.change("drop", note.key) }
            }
        }
        Text { width: parent.width; color: root.problem ? "#ff8192" : "#9eb5d3"; font.pixelSize: 12; text: root.problem || Rt.state.found + " notes · " + Rt.state.remaining + " left · open for " + Rt.state.uptime + " s" + (Rt.state.board ? " · " + Rt.state.board : "") }
    }
}
