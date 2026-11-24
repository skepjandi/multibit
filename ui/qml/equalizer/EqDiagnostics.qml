import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// Problems the daemon found, one per line: "line 12  error  message".
ColumnLayout {
    id: panel
    property var diagnostics: []
    property string file
    property int limit: 8
    property string heading
    spacing: 2
    visible: diagnostics.length > 0

    Text {
        text: (panel.heading !== "" ? panel.heading + ": " : "")
            + qsTr("%n error(s)", "", L.countSeverity(panel.diagnostics, "error"))
            + ", " + qsTr("%n warning(s)", "", L.countSeverity(panel.diagnostics, "warning"))
        font.family: Theme.mono
        font.pixelSize: 11
        font.letterSpacing: 1
        font.capitalization: Font.AllUppercase
        color: L.countSeverity(panel.diagnostics, "error") > 0 ? Theme.bad : Theme.warn
    }
    Repeater {
        model: panel.diagnostics.slice(0, panel.limit)
        delegate: RowLayout {
            required property var modelData
            Layout.fillWidth: true
            spacing: 10
            Text {
                Layout.preferredWidth: 90
                text: (modelData.file && modelData.file !== panel.file ? modelData.file + ":" : "")
                    + (modelData.line > 0 ? qsTr("line %1").arg(modelData.line) : "")
                font.family: Theme.mono
                font.pixelSize: 11
                color: Theme.dim
                elide: Text.ElideRight
            }
            Text {
                Layout.preferredWidth: 56
                text: modelData.severity
                font.family: Theme.mono
                font.pixelSize: 11
                color: modelData.severity === "error" ? Theme.bad : Theme.warn
            }
            Text {
                Layout.fillWidth: true
                text: modelData.message
                font.family: Theme.mono
                font.pixelSize: 11
                color: Theme.text
                wrapMode: Text.Wrap
            }
        }
    }
    Text {
        visible: panel.diagnostics.length > panel.limit
        text: qsTr("and %1 more").arg(panel.diagnostics.length - panel.limit)
        font.family: Theme.mono
        font.pixelSize: 11
        color: Theme.faint
    }
}
