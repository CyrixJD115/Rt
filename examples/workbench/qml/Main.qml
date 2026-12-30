import QtQuick
import Rt

Window {
    id: root
    title: "Logbook"
    width: 1120; height: 680
    minimumWidth: 830; minimumHeight: 490
    color: "#10151c"; visible: true
    readonly property color ink: "#ebf0f6"
    readonly property color muted: "#95a6ba"
    readonly property color accent: "#80e6c7"
    readonly property color divider: "#2a3442"
    readonly property var selected: rows.currentItem
    property string mode: "All"
    property int navigation: 0
    property var pending
    property string problem: ""

    function tone(level) {
        return ({ Info: "#80b7ff", Warn: "#fbc877", Error: "#ff8c91" })[level] || accent
    }
    function selectLine(index) {
        ++navigation
        rows.forceActiveFocus()
        rows.currentIndex = index
    }
    function view(action) {
        delay.stop()
        const args = { action, line: selected?.number ?? 0, filter: { mode, query: search.text } }
        const whenRequested = navigation
        const request = Rt.call("view", args)
        pending = request
        request.then(index => {
            if (pending !== request) return
            pending = null
            problem = ""
            // Respect navigation made since this command left QML.
            if (navigation === whenRequested && rows.count && rows.currentIndex !== index) {
                rows.currentIndex = index
                rows.positionViewAtIndex(index, ListView.Contain)
            }
        }, error => {
            if (pending !== request) return
            pending = null
            problem = error.message
        })
    }
    function copy() {
        if (selected) {
            Rt.copy(selected.message)
            copied.restart()
        }
    }
    Component.onCompleted: view("refresh")
    Connections {
        target: Rt
        function onSaid(name, data) { if (name === "reload") root.view("refresh") }
    }
    Timer { id: copied; interval: 1200 }
    Timer { id: delay; interval: 140; onTriggered: root.view("filter") }
    Shortcut { sequence: "Ctrl+F"; onActivated: { search.forceActiveFocus(); search.selectAll() } }
    Shortcut { sequence: "Ctrl+D"; enabled: !!root.selected; onActivated: root.view("bookmark") }
    Shortcut { sequence: "Ctrl+C"; enabled: !search.activeFocus; onActivated: root.copy() }

    component Label: Text {
        textFormat: Text.PlainText; color: root.ink; font.pixelSize: 14
    }
    component Button: Rectangle {
        id: button
        required property string label
        property bool active: false
        signal clicked
        width: caption.width + 28; height: 36; radius: 7
        color: active ? root.accent : hover.hovered || activeFocus ? "#354253" : "#222d3a"
        opacity: enabled ? (tap.pressed ? 0.7 : 1) : 0.42
        activeFocusOnTab: true
        Keys.onReturnPressed: clicked()
        Keys.onSpacePressed: clicked()
        Accessible.role: Accessible.Button
        Accessible.name: label
        Accessible.onPressAction: clicked()
        Label {
            id: caption
            anchors.centerIn: parent; text: button.label
            color: button.active ? "#0c2522" : root.ink
            font { pixelSize: 13; weight: Font.DemiBold }
        }
        TapHandler { id: tap; onTapped: button.clicked() }
        HoverHandler { id: hover; cursorShape: Qt.PointingHandCursor }
    }

    Rectangle {
        x: 24; y: 20; width: 36; height: 36; radius: 9; color: root.accent
        Column {
            x: 9; y: 10; spacing: 4
            Repeater {
                model: [18, 12, 16]
                Rectangle { required property int modelData; width: modelData; height: 3; radius: 1; color: "#173832" }
            }
        }
    }
    Label {
        id: brand
        x: 72; y: 23; text: root.title; font { pixelSize: 23; weight: Font.DemiBold }
    }
    Label {
        anchors { left: brand.right; leftMargin: 20; verticalCenter: brand.verticalCenter; right: refresh.left; rightMargin: 16 }
        color: root.muted; elide: Text.ElideMiddle
        text: Rt.state.file || "Sample transfer log"
    }
    Button {
        id: refresh
        objectName: "refresh"
        anchors { right: parent.right; rightMargin: 24; top: parent.top; topMargin: 20 }
        label: Rt.state.file ? "Reload" : "+ 100 lines"
        enabled: !!Rt.state.file || Rt.state.counts.All < Rt.state.limit
        onClicked: root.view(Rt.state.file ? "refresh" : "append")
    }
    Rectangle {
        x: 24; y: 78; width: tabs.x - x - 16; height: 40; radius: 7
        color: "#19222d"; border.color: search.activeFocus ? root.accent : root.divider
        TextInput {
            id: search
            objectName: "query"
            anchors { fill: parent; leftMargin: 13; rightMargin: 13; topMargin: 10; bottomMargin: 10 }
            color: root.ink; selectionColor: "#346c60"; clip: true; font.pixelSize: 14
            onTextEdited: delay.restart()
            onAccepted: { rows.forceActiveFocus(); root.view("filter") }
            Keys.onEscapePressed: { clear(); root.view("filter"); rows.forceActiveFocus() }
            Keys.onDownPressed: rows.forceActiveFocus()
        }
        Label {
            anchors { left: parent.left; leftMargin: 13; verticalCenter: parent.verticalCenter }
            text: "Find a message"; color: root.muted; visible: !search.text && !search.activeFocus
        }
        Label {
            anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter }
            text: "Ctrl F"; visible: !search.text && !search.activeFocus && parent.width > 200
            color: root.muted; font.pixelSize: 12
        }
    }
    Row {
        id: tabs
        y: 80; anchors { right: parent.right; rightMargin: 24 } spacing: 6
        Repeater {
            model: ["All", "Info", "Warn", "Error", "Saved"]
            Button {
                required property string modelData
                objectName: modelData
                active: modelData === root.mode
                label: modelData + "  " + Rt.state.counts[modelData]
                onClicked: { root.mode = modelData; root.view("filter"); rows.forceActiveFocus() }
            }
        }
    }

    Rectangle {
        id: panel
        anchors { left: parent.left; right: side.left; rightMargin: 14; top: parent.top; bottom: parent.bottom; topMargin: 138; bottomMargin: 44; leftMargin: 24 }
        color: "#151d27"; border.color: root.divider; radius: 10
        Row {
            x: 16; y: 14
            Repeater {
                model: ["LINE", "LEVEL", "MESSAGE"]
                Label {
                    required property string modelData
                    width: 78; text: modelData; color: root.muted; font { pixelSize: 11; letterSpacing: 1.3 }
                }
            }
        }
        ListView {
            id: rows
            anchors { fill: parent; margins: 2; topMargin: 42; bottomMargin: 8 }
            model: Rt.lists.lines
            focus: true; clip: true; reuseItems: true
            highlightMoveDuration: 0
            Keys.onPressed: event => {
                if ([Qt.Key_Up, Qt.Key_Down, Qt.Key_Home, Qt.Key_End].includes(event.key)) ++root.navigation
                if (event.key === Qt.Key_Home || event.key === Qt.Key_End) {
                    currentIndex = event.key === Qt.Key_Home ? 0 : count - 1
                    event.accepted = true
                }
            }
            delegate: Rectangle {
                id: entry
                required property int index
                required property int number
                required property string level
                required property string message
                required property bool saved
                readonly property bool chosen: ListView.isCurrentItem
                objectName: "line" + number
                width: ListView.view.width; height: 36
                color: chosen ? "#25443f" : over.hovered ? "#202c38" : "transparent"
                Rectangle { width: 3; height: parent.height; visible: entry.chosen; color: root.accent }
                Label {
                    x: 14; anchors.verticalCenter: parent.verticalCenter; font { family: "monospace"; pixelSize: 13 }
                    text: entry.number; color: entry.chosen ? root.accent : root.muted
                }
                Label {
                    x: 92; anchors.verticalCenter: parent.verticalCenter
                    text: entry.level; color: root.tone(entry.level); font { pixelSize: 13; weight: Font.DemiBold }
                }
                Label {
                    x: 170; width: parent.width - x - 32; anchors.verticalCenter: parent.verticalCenter
                    text: Rt.state.file ? entry.message : entry.message.replace(/  (INFO|WARN|ERROR) +/, "  ")
                    elide: Text.ElideRight; font { family: "monospace"; pixelSize: 13 }
                }
                Label { x: parent.width - 27; y: 8; text: "★"; visible: entry.saved; color: root.accent }
                HoverHandler { id: over; cursorShape: Qt.PointingHandCursor }
                TapHandler { onTapped: root.selectLine(entry.index) }
            }
            Label {
                anchors.centerIn: parent; visible: !rows.count; color: root.muted
                text: root.pending ? "Opening…" : "No matching lines"
            }
        }
        Rectangle {
            width: 4; radius: 2; x: parent.width - 7; color: "#596b7f"
            visible: rows.contentHeight > rows.height
            height: Math.max(22, rows.height * rows.visibleArea.heightRatio)
            y: rows.y + (rows.height - height) * rows.visibleArea.yPosition / Math.max(0.001, 1 - rows.visibleArea.heightRatio)
        }
    }
    Rectangle {
        id: side
        anchors { top: panel.top; bottom: panel.bottom; right: parent.right; rightMargin: 24 }
        width: Math.max(240, root.width * 0.28); radius: 10
        color: "#1a2430"; border.color: root.divider
        Label {
            x: 20; y: 15; font { pixelSize: 11; letterSpacing: 1.3 } color: root.muted; text: "INSPECTOR"
        }
        Label {
            x: 20; y: 46; font { pixelSize: 22; weight: Font.DemiBold }
            text: root.selected ? "Line " + root.selected.number : "No selection"
        }
        Label {
            x: 20; y: 83; font { pixelSize: 13; weight: Font.DemiBold }
            text: root.selected?.level || ""; color: root.tone(text)
        }
        Flickable {
            id: reader
            x: 20; y: 122; width: parent.width - 40
            height: (context.visible ? context.y : buttons.y) - y - 16
            contentHeight: detail.height; clip: true; boundsBehavior: Flickable.StopAtBounds
            Label {
                id: detail
                width: parent.width; text: root.selected?.message || ""
                font { family: "monospace"; pixelSize: 14 } wrapMode: Text.Wrap; lineHeight: 1.35
                onTextChanged: reader.contentY = 0
            }
        }
        Column {
            id: context
            anchors { bottom: buttons.top; bottomMargin: 20; left: buttons.left }
            width: parent.width - 40; spacing: 9
            visible: parent.height > 395 && rows.count > 1
            Label {
                text: "NEARBY MATCHES"; color: root.muted
                font { pixelSize: 11; letterSpacing: 1.3 }
            }
            Repeater {
                model: [-1, 1]
                Rectangle {
                    id: match
                    required property int modelData
                    readonly property int at: rows.currentIndex + modelData
                    readonly property var line: root.pending || at < 0 || at >= rows.count
                                                ? null : Rt.lists.lines.get(at)
                    width: context.width; height: 56; radius: 6
                    visible: !!line; color: highlight.hovered ? "#263643" : "#141d27"
                    Label {
                        x: 10; y: 8; font.pixelSize: 12; color: root.tone(match.line?.level)
                        text: "Line " + (match.line?.number ?? "") + "  ·  " + (match.line?.level ?? "")
                    }
                    Label {
                        x: 10; y: 29; width: parent.width - 20; elide: Text.ElideRight
                        text: match.line?.message || ""; font { family: "monospace"; pixelSize: 12 }
                    }
                    HoverHandler { id: highlight; cursorShape: Qt.PointingHandCursor }
                    TapHandler { onTapped: root.selectLine(match.at) }
                }
            }
        }
        Row {
            id: buttons
            anchors { bottom: parent.bottom; bottomMargin: 20; left: parent.left; leftMargin: 20 } spacing: 8
            Button {
                objectName: "save"; label: active ? "★ Saved" : "☆ Save"
                enabled: !!root.selected; active: root.selected?.saved || false
                onClicked: root.view("bookmark")
            }
            Button {
                objectName: "copy"; label: copied.running ? "Copied" : "Copy line"
                enabled: !!root.selected; onClicked: root.copy()
            }
        }
    }
    Label {
        x: 24; y: root.height - 32; width: root.width - 48; elide: Text.ElideRight
        text: root.problem || Rt.state.problem || (rows.count + " shown  ·  " + Rt.state.counts.All + " loaded")
        color: root.problem || Rt.state.problem ? "#ff8c91" : root.muted; font.pixelSize: 13
    }
    Label {
        anchors { right: parent.right; rightMargin: 24; bottom: parent.bottom; bottomMargin: 16 }
        text: "↑ ↓  Select     Ctrl D  Save     Ctrl C  Copy"; color: root.muted; font.pixelSize: 12
        visible: !root.problem && !Rt.state.problem
    }
}
