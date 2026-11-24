import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Full-width intentional empty/notice state: title, message, optional hint and action.
Rectangle {
    id: notice
    property string title
    property string message
    property string hint
    property string actionText
    property color tone: Theme.dim
    signal action()
    Layout.fillWidth: true
    implicitHeight: col.implicitHeight + 64
    color: Theme.bg1
    border.width: 1
    border.color: Theme.line
    radius: Theme.radius
    Accessible.role: Accessible.StaticText
    Accessible.name: title + ". " + message

    ColumnLayout {
        id: col
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 560)
        spacing: 10
        Rectangle { width: 28; height: 2; color: notice.tone; Layout.alignment: Qt.AlignHCenter }
        Text {
            text: notice.title
            font.family: Theme.mono
            font.pixelSize: 12
            font.weight: Font.Medium
            font.letterSpacing: 1.4
            font.capitalization: Font.AllUppercase
            color: notice.tone
            horizontalAlignment: Text.AlignHCenter
            Layout.fillWidth: true
            wrapMode: Text.Wrap
        }
        Text {
            visible: notice.message !== ""
            text: notice.message
            font.family: Theme.sans
            font.pixelSize: 14
            color: Theme.text
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        Text {
            visible: notice.hint !== ""
            text: notice.hint
            font.family: Theme.mono
            font.pixelSize: 12
            color: Theme.faint
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        Button {
            visible: notice.actionText !== ""
            text: notice.actionText
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: 6
            Accessible.name: notice.actionText
            onClicked: notice.action()
        }
    }
}
