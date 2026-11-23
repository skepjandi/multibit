import QtQuick
import QtQuick.Controls
import OWStyle

Label {
    property string message
    visible: message !== ""
    text: message
    color: Theme.bad
    font.family: Theme.mono
    font.pixelSize: 12
    wrapMode: Text.Wrap
    Accessible.role: Accessible.StaticText
    Accessible.name: message
}
