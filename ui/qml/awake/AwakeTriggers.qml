import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "AwakeLogic.js" as L

// Trigger list: enable switch, name and conditions, live state, error, edit and delete.
Card {
    id: card
    property var triggers: []
    property string error: ""
    property bool loaded: false
    property bool connected: false
    signal add()
    signal edit(var trigger)
    signal toggle(var trigger, bool enabled)
    signal remove(var trigger)

    title: qsTr("Triggers")
    meta: qsTr("%1 total").arg(triggers.length)

    ErrorNote { message: card.error; Layout.fillWidth: true }

    Text {
        visible: card.triggers.length === 0 && card.error === ""
        text: !card.connected ? qsTr("THE DAEMON IS NOT RUNNING") : !card.loaded ? qsTr("LOADING\u2026") : qsTr("NO TRIGGERS YET")
        font.family: Theme.mono; font.pixelSize: 13; font.letterSpacing: 1.5; color: Theme.dim
    }

    Repeater {
        model: card.triggers
        delegate: Rectangle {
            id: item
            readonly property var t: modelData
            Layout.fillWidth: true
            implicitHeight: rowLay.implicitHeight + 20
            color: Theme.bg2
            border.width: 1
            border.color: item.t.active ? Qt.alpha(Theme.ok, 0.55) : Theme.line

            RowLayout {
                id: rowLay
                anchors.fill: parent
                anchors.margins: 10
                spacing: 12
                Switch {
                    checked: item.t.enabled === true
                    Accessible.name: qsTr("Enable trigger %1").arg(item.t.name)
                    onToggled: card.toggle(item.t, checked)
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Text {
                        Layout.fillWidth: true
                        text: item.t.name
                        font.family: Theme.sans; font.pixelSize: 14; color: Theme.text; elide: Text.ElideRight
                    }
                    Text {
                        Layout.fillWidth: true
                        text: (item.t.conditions || []).map(L.conditionText).join(item.t.match === "any" ? "  OR  " : "  AND  ")
                        font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint; elide: Text.ElideRight
                    }
                    ErrorNote { message: item.t.error || ""; Layout.fillWidth: true; font.pixelSize: 11 }
                }
                Badge {
                    text: item.t.active ? qsTr("active") : qsTr("inactive")
                    tone: item.t.active ? Theme.ok : Theme.faint
                    Accessible.name: item.t.active ? qsTr("Trigger is active") : qsTr("Trigger is inactive")
                }
                Button { text: qsTr("Edit"); flat: true; Accessible.name: qsTr("Edit trigger %1").arg(item.t.name); onClicked: card.edit(item.t) }
                Button { text: qsTr("Delete"); flat: true; Accessible.name: qsTr("Delete trigger %1").arg(item.t.name); onClicked: card.remove(item.t) }
            }
        }
    }

    Button {
        text: qsTr("Add trigger")
        highlighted: true
        enabled: card.connected
        Accessible.name: qsTr("Add a trigger")
        onClicked: card.add()
    }
}
