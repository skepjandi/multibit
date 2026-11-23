import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Large title on the left, mono status line under it, free-form actions on the right.
Item {
    id: header
    property string title
    property string subtitle
    default property alias actions: actionRow.data
    implicitHeight: 92
    Layout.fillWidth: true

    ColumnLayout {
        anchors.left: parent.left
        anchors.verticalCenter: parent.verticalCenter
        spacing: 4
        Text {
            text: header.title
            font.family: Theme.sans
            font.pixelSize: 30
            font.weight: Font.DemiBold
            color: Theme.text
        }
        Text {
            visible: header.subtitle !== ""
            text: header.subtitle
            font.family: Theme.mono
            font.pixelSize: 12
            color: Theme.dim
        }
    }
    RowLayout {
        id: actionRow
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        spacing: 8
    }
    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.line }
}
