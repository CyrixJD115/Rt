import QtQuick
import Rt

Window {
    width: 360; height: 280
    minimumWidth: 240; minimumHeight: 200
    visible: true
    title: "Counter"
    color: "#0b1322"

    Column {
        anchors.centerIn: parent
        spacing: 24
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: Rt.state.count
            color: "#edf4ff"
            font.pixelSize: 64
        }
        Rectangle {
            objectName: "add"
            width: 160; height: 44; radius: 8
            color: tap.pressed ? "#4dcdb4" : "#7bf4db"
            Text {
                anchors.centerIn: parent
                text: "Add one"
                color: "#0b1322"
                font { pixelSize: 16; bold: true }
            }
            TapHandler { id: tap; onTapped: Rt.call("add", 1) }
        }
    }
    Shortcut { sequence: "Space"; onActivated: Rt.call("add", 1) }
}
