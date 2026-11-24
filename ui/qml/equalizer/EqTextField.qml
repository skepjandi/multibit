import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// A line of text with an optional caption, tooltip and a row of suggestion chips; a chip appends
// its word to the text. `edited(text)` fires on every keystroke.
ColumnLayout {
    id: field
    property string label
    property string value
    property string placeholder
    property string tip
    property var hints: []
    property string separator: " "
    signal edited(string text)
    spacing: 4

    RowLayout {
        Layout.fillWidth: true
        spacing: 8
        Text {
            visible: field.label !== ""
            text: field.label
            font.family: Theme.mono
            font.pixelSize: 10
            font.letterSpacing: 1
            font.capitalization: Font.AllUppercase
            color: Theme.faint
        }
        TextField {
            id: input
            Layout.fillWidth: true
            Layout.minimumWidth: 120
            font.pixelSize: 12
            topPadding: 4
            bottomPadding: 4
            placeholderText: field.placeholder
            Accessible.name: field.label !== "" ? field.label : field.placeholder
            Binding on text {
                when: !input.activeFocus
                value: field.value
                restoreMode: Binding.RestoreNone
            }
            background: Rectangle {
                implicitHeight: 28
                radius: Theme.radius
                color: Theme.bg0
                border.width: 1
                border.color: input.activeFocus ? Theme.accent : Theme.line2
            }
            onTextEdited: field.edited(text)
            ToolTip.visible: field.tip !== "" && hovered
            ToolTip.delay: 600
            ToolTip.text: field.tip
        }
    }
    Flow {
        visible: field.hints.length > 0
        Layout.fillWidth: true
        spacing: 4
        Repeater {
            model: field.hints
            delegate: Button {
                required property var modelData
                text: modelData
                flat: true
                topPadding: 2
                bottomPadding: 2
                leftPadding: 8
                rightPadding: 8
                font.capitalization: Font.MixedCase
                font.pixelSize: 10
                background: Rectangle {
                    implicitHeight: 20
                    radius: Theme.radius
                    color: "transparent"
                    border.width: 1
                    border.color: parent.hovered ? Theme.dim : Theme.line
                }
                Accessible.name: qsTr("Add %1").arg(modelData)
                onClicked: field.edited(field.separator === " " ? L.appendToken(field.value, modelData) : L.appendList(field.value, modelData, field.separator))
            }
        }
    }
}
