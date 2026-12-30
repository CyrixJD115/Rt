import QtQuick

Item {
    id: meter
    required property string label
    required property color ink
    property string detail: ""
    property var pending: null
    property var history: []
    readonly property int capacity: 24
    readonly property real value: history.length ? history[history.length - 1] : 0

    function record(percent) {
        history = history.slice(1 - capacity).concat(percent)
    }
    Rectangle { width: parent.width; height: 1; color: "#314259" }
    Column {
        anchors.verticalCenter: parent.verticalCenter
        spacing: 1
        Text { text: meter.label; color: "#eff6ff"; font { pixelSize: 17; weight: Font.Medium } }
        Text {
            text: meter.history.length ? meter.value.toFixed(1) + "%" : "…"
            color: meter.ink; font { pixelSize: 34; weight: Font.DemiBold }
        }
        Text { text: meter.detail; color: "#abc1d8"; font.pixelSize: 13 }
    }
    Item {
        id: chart
        anchors { fill: parent; leftMargin: 170; topMargin: 22; bottomMargin: 22 }
        readonly property real step: width / meter.capacity
        Repeater {
            model: meter.capacity
            delegate: Rectangle {
                required property int index
                readonly property int sample: meter.history.length - meter.capacity + index
                anchors.bottom: parent.bottom
                x: index * chart.step
                width: chart.step - 3; radius: 2
                height: sample < 0 ? 2 : Math.max(2, chart.height * meter.history[sample] / 100)
                color: sample < 0 ? "#52657d" : meter.ink
                opacity: index === meter.capacity - 1 ? 1 : 0.6
                Behavior on height { NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }
            }
        }
    }
}
