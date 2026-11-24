import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// Caption, number box, unit. `edited(value)` fires while typing as soon as the text is a valid
// number (null for an emptied optional field); the box only rewrites itself when not focused.
RowLayout {
    id: field
    property string label
    property string unit
    property var value: null
    property bool optional: false
    property int fieldWidth: 74
    property bool invalid: false
    signal edited(var value)
    spacing: 6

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
        Layout.preferredWidth: field.fieldWidth
        font.pixelSize: 12
        topPadding: 4
        bottomPadding: 4
        inputMethodHints: Qt.ImhFormattedNumbersOnly
        Accessible.name: field.label
        Binding on text {
            when: !input.activeFocus
            value: L.fmt(field.value)
            restoreMode: Binding.RestoreNone
        }
        background: Rectangle {
            implicitHeight: 28
            radius: Theme.radius
            color: Theme.bg0
            border.width: 1
            border.color: field.invalid ? Theme.bad : input.activeFocus ? Theme.accent : Theme.line2
        }
        onTextEdited: {
            if (text.trim() === "" && field.optional) {
                field.invalid = false
                field.edited(null)
                return
            }
            const v = L.parseNum(text)
            field.invalid = v === null
            if (v !== null && v !== field.value)
                field.edited(v)
        }
        onEditingFinished: {
            field.invalid = false
            text = L.fmt(field.value)
        }
    }
    Text {
        visible: field.unit !== ""
        text: field.unit
        font.family: Theme.mono
        font.pixelSize: 11
        color: Theme.faint
    }
    // Keeps the box and unit packed left when a row stretches this field to its full width.
    Item { Layout.fillWidth: true; implicitWidth: 0 }
}
