import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

ColumnLayout {
    id: pad
    property string title
    signal picked(string direction)
    spacing: 8
    Accessible.role: Accessible.Grouping
    Accessible.name: pad.title

    Text {
        text: pad.title
        font.family: Theme.mono
        font.pixelSize: 11
        font.weight: Font.Medium
        font.letterSpacing: 1.2
        font.capitalization: Font.AllUppercase
        color: Theme.dim
        Layout.alignment: Qt.AlignHCenter
    }
    GridLayout {
        columns: 3
        rowSpacing: 3
        columnSpacing: 3
        Layout.alignment: Qt.AlignHCenter
        Item { width: 1; height: 1 }
        Button { text: "\u2191"; Accessible.name: qsTr("%1 up").arg(pad.title); onClicked: pad.picked("up"); implicitWidth: 40 }
        Item { width: 1; height: 1 }
        Button { text: "\u2190"; Accessible.name: qsTr("%1 left").arg(pad.title); onClicked: pad.picked("left"); implicitWidth: 40 }
        Rectangle { implicitWidth: 40; implicitHeight: 30; color: "transparent"; border.width: 1; border.color: Theme.line
            Rectangle { anchors.centerIn: parent; width: 4; height: 4; color: Theme.accent } }
        Button { text: "\u2192"; Accessible.name: qsTr("%1 right").arg(pad.title); onClicked: pad.picked("right"); implicitWidth: 40 }
        Item { width: 1; height: 1 }
        Button { text: "\u2193"; Accessible.name: qsTr("%1 down").arg(pad.title); onClicked: pad.picked("down"); implicitWidth: 40 }
        Item { width: 1; height: 1 }
    }
}
