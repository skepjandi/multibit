import QtQuick
import OWStyle

// Small mono capsule for state words: DOWNLOADING, FOCUSED, OK.
Rectangle {
    id: badge
    property string text
    property color tone: Theme.dim
    implicitWidth: label.implicitWidth + 14
    implicitHeight: 20
    radius: Theme.radius
    color: Qt.alpha(tone, 0.12)
    border.width: 1
    border.color: Qt.alpha(tone, 0.55)
    Text {
        id: label
        anchors.centerIn: parent
        text: badge.text
        font.family: Theme.mono
        font.pixelSize: 10
        font.weight: Font.Medium
        font.letterSpacing: 1
        font.capitalization: Font.AllUppercase
        color: badge.tone
    }
}
