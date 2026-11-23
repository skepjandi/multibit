import QtQuick
import QtQuick.Templates as T
import OWStyle

T.ToolButton {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth, implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight, implicitContentHeight + topPadding + bottomPadding)
    padding: 8
    hoverEnabled: true
    font.family: Theme.mono
    font.pixelSize: 12
    contentItem: Text {
        text: control.text
        font: control.font
        color: control.enabled ? Theme.text : Theme.faint
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
    }
    background: Rectangle {
        implicitHeight: 28
        radius: Theme.radius
        color: control.down ? Theme.bg3 : control.hovered ? Theme.bg2 : "transparent"
    }
}
