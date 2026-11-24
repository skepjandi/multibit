import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MouseLogic.js" as L

// Pointer acceleration and tracking speed. The speed spin box writes after a short pause.
Card {
    id: card
    property var page
    readonly property var pointer: page.settings.pointer || ({ acceleration: true, speed: 1 })
    property real pendingSpeed: 1

    title: qsTr("Pointer")
    Layout.fillWidth: true
    Layout.fillHeight: true
    Layout.preferredWidth: 2
    Layout.alignment: Qt.AlignTop

    Timer {
        id: debounce
        interval: 400
        onTriggered: {
            const v = card.pendingSpeed
            card.page.mutate(function (s) { s.pointer.speed = v; return s })
        }
    }

    MbRow {
        label: qsTr("Mouse acceleration")
        hint: qsTr("Off makes the pointer move a constant distance per movement of the mouse.")
        MbSwitch {
            source: card.pointer.acceleration !== false
            Accessible.name: qsTr("Mouse acceleration")
            onPicked: function (on) { card.page.mutate(function (s) { s.pointer.acceleration = on; return s }) }
        }
    }
    MbRow {
        label: qsTr("Tracking speed")
        hint: qsTr("1.0 is the system default. Applies to all mice.")
        last: true
        MbSlider {
            id: slider
            Layout.preferredWidth: 200
            from: 0.1; to: 10; stepSize: 0.1; decimals: 1
            unit: "\u00d7"
            source: debounce.running ? card.pendingSpeed : card.pointer.speed
            name: qsTr("Tracking speed")
            onPicked: function (v) {
                card.pendingSpeed = L.clampSpeed(v)
                debounce.restart()
            }
        }
    }
}
