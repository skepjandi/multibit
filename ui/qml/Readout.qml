import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// A big mono number with a caption above and a tick meter below.
Item {
    id: readout
    property string label
    property string value: "\u2013"
    property string unit
    property string detail
    property real fraction: -1          // 0..1 draws the meter; negative hides it
    property color tone: Theme.accent
    implicitHeight: 132
    implicitWidth: 200
    Accessible.role: Accessible.StaticText
    Accessible.name: label + " " + value + " " + unit

    Rectangle { anchors.fill: parent; color: Theme.bg1; border.width: 1; border.color: Theme.line }
    Rectangle { width: 2; height: 18; x: 0; y: 16; color: readout.tone }

    ColumnLayout {
        id: col
        anchors.fill: parent
        anchors.margins: 16
        spacing: 6
        // Keep the caption/number block pinned to the top so a row of readouts aligns
        // whether or not each has a meter.
        Text {
            text: readout.label
            font.family: Theme.mono
            font.pixelSize: 11
            font.weight: Font.Medium
            font.letterSpacing: 1.4
            font.capitalization: Font.AllUppercase
            color: Theme.dim
        }
        RowLayout {
            spacing: 6
            Text {
                text: readout.value
                font.family: Theme.mono
                font.pixelSize: 38
                font.weight: Font.DemiBold
                color: Theme.text
            }
            Text {
                visible: readout.unit !== ""
                text: readout.unit
                font.family: Theme.mono
                font.pixelSize: 14
                color: Theme.dim
                Layout.alignment: Qt.AlignBottom
                Layout.bottomMargin: 8
            }
        }
        ProgressBar {
            visible: readout.fraction >= 0
            Layout.fillWidth: true
            value: Math.max(0, Math.min(1, readout.fraction))
            tone: readout.tone
            Behavior on value { NumberAnimation { duration: 400; easing.type: Easing.OutCubic } }
        }
        Text {
            visible: readout.detail !== ""
            text: readout.detail
            font.family: Theme.mono
            font.pixelSize: 11
            color: Theme.faint
            elide: Text.ElideRight
            Layout.fillWidth: true
        }
    }
}
