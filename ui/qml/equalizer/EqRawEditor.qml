import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// The configuration as plain text with a line-number gutter; lines with a diagnostic are marked.
Rectangle {
    id: raw
    property var doc: null
    property var diagnostics: []
    readonly property var byLine: L.diagnosticsByLine(diagnostics, doc ? doc.file : "")
    readonly property int lineCount: Math.max(1, editor.lineCount)

    implicitHeight: 320
    color: Theme.bg0
    border.width: 1
    border.color: editor.activeFocus ? Theme.accent : Theme.line2

    ScrollView {
        id: scroll
        anchors.fill: parent
        anchors.margins: 1
        clip: true

        TextArea {
            id: editor
            leftPadding: gutter.width + 10
            wrapMode: TextEdit.NoWrap
            selectByMouse: true
            persistentSelection: true
            font.pixelSize: 12
            Accessible.name: qsTr("Configuration text")
            background: null
            Binding on text {
                value: raw.doc ? raw.doc.text : ""
                restoreMode: Binding.RestoreNone
            }
            onTextChanged: if (raw.doc && text !== raw.doc.text) raw.doc.setText(text)

            // Line numbers; markers colored by severity. The font and padding match the editor's,
            // so row n lines up with line n.
            Column {
                id: gutter
                x: 0
                y: editor.topPadding
                width: 44
                Repeater {
                    model: raw.lineCount
                    delegate: Text {
                        required property int index
                        readonly property var diag: raw.byLine[index + 1]
                        width: gutter.width
                        height: editor.contentHeight / raw.lineCount
                        horizontalAlignment: Text.AlignRight
                        rightPadding: 8
                        text: index + 1
                        font: editor.font
                        color: diag ? (diag.severity === "error" ? Theme.bad : Theme.warn) : Theme.faint
                    }
                }
            }
        }
    }
}
