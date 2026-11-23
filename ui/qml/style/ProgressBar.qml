import QtQuick
import QtQuick.Templates as T
import OWStyle

// Thin segmented bar: 40 ticks, lit ones take the accent (or `tone` when set).
T.ProgressBar {
    id: control
    implicitWidth: 160
    implicitHeight: 10
    property color tone: Theme.accent
    readonly property int segments: 40

    contentItem: Item {
        Row {
            anchors.fill: parent
            spacing: 2
            Repeater {
                model: control.segments
                delegate: Rectangle {
                    width: (control.width - (control.segments - 1) * 2) / control.segments
                    height: control.height
                    radius: 0.5
                    color: control.indeterminate ? Theme.line2
                        : (index + 0.5) / control.segments <= control.visualPosition ? control.tone : Theme.line
                }
            }
        }
    }
    background: Item {}
}
