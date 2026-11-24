import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Read-only list of remaps with Edit and Delete per row.
ColumnLayout {
    id: list
    property var remaps: []
    property var labels
    property string emptyText: qsTr("No remaps.")
    signal editRequested(int index)
    signal removeRequested(int index)
    Layout.fillWidth: true
    spacing: 0

    Text {
        visible: list.remaps.length === 0
        text: list.emptyText
        font.family: Theme.mono
        font.pixelSize: 12
        color: Theme.faint
        Layout.bottomMargin: 6
    }
    Repeater {
        model: list.remaps
        delegate: Item {
            id: row
            required property var modelData
            required property int index
            Layout.fillWidth: true
            implicitHeight: line.implicitHeight + 6
            RowLayout {
                id: line
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6
                Text {
                    text: list.labels.remap(row.modelData)
                    font.family: Theme.sans
                    font.pixelSize: 13
                    color: Theme.text
                    elide: Text.ElideRight
                    Layout.fillWidth: true
                }
                ToolButton {
                    text: qsTr("Edit")
                    Accessible.name: qsTr("Edit remap: %1").arg(list.labels.remap(row.modelData))
                    onClicked: list.editRequested(row.index)
                }
                ToolButton {
                    text: qsTr("Delete")
                    Accessible.name: qsTr("Delete remap: %1").arg(list.labels.remap(row.modelData))
                    onClicked: list.removeRequested(row.index)
                }
            }
            Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.line }
        }
    }
}
