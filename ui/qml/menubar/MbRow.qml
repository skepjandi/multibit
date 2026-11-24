import QtQuick
import QtQuick.Layouts
import OWStyle

// One settings row: label and hint on the left, the control(s) on the right, hairline below.
Item {
    id: row
    property string label
    property string hint
    property bool last: false
    default property alias control: slot.data
    Layout.fillWidth: true
    implicitHeight: lay.implicitHeight + 18

    RowLayout {
        id: lay
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        spacing: 16
        ColumnLayout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            Layout.minimumWidth: 100
            spacing: 2
            Text {
                text: row.label
                font.family: Theme.sans
                font.pixelSize: 13
                color: Theme.text
                wrapMode: Text.Wrap
                Layout.fillWidth: true
            }
            Text {
                visible: row.hint !== ""
                text: row.hint
                font.family: Theme.mono
                font.pixelSize: 11
                color: Theme.faint
                wrapMode: Text.Wrap
                Layout.fillWidth: true
            }
        }
        RowLayout {
            id: slot
            spacing: 8
            Layout.alignment: Qt.AlignVCenter | Qt.AlignRight
        }
    }
    Rectangle {
        visible: !row.last
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }
}
