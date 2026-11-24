import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "AwakeLogic.js" as L

// Editor for the quick-start durations: removable chips and an "add" field (45m, 2h, 1d).
ColumnLayout {
    id: ed
    property var durations: []
    signal changed(var durations)
    spacing: 8

    function commit(list) {
        const sorted = Array.from(new Set(list)).sort((a, b) => a - b)
        ed.changed(sorted)
    }

    Flow {
        Layout.fillWidth: true
        spacing: 6
        Repeater {
            model: ed.durations
            delegate: Button {
                text: L.durationLabel(modelData) + "  \u00d7"
                flat: true
                Accessible.name: qsTr("Remove %1").arg(L.durationLabel(modelData))
                onClicked: ed.commit(ed.durations.filter(d => d !== modelData))
            }
        }
    }
    RowLayout {
        spacing: 8
        TextField {
            id: add
            Layout.fillWidth: true
            placeholderText: qsTr("Add: 45m, 2h, 1d")
            Accessible.name: qsTr("New quick duration")
            onAccepted: addButton.clicked()
        }
        Button {
            id: addButton
            text: qsTr("Add")
            enabled: L.parseDuration(add.text) > 0
            Accessible.name: qsTr("Add quick duration")
            onClicked: {
                ed.commit(ed.durations.concat([L.parseDuration(add.text)]))
                add.clear()
            }
        }
    }
}
