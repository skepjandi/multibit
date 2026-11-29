import QtQuick
import QtQuick.Templates as T
import OWStyle

T.ItemDelegate {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             implicitContentHeight + topPadding + bottomPadding)
    padding: 12
    topPadding: 8
    bottomPadding: 8
    spacing: 10
    hoverEnabled: true
    font.family: Theme.sans
    font.pixelSize: 13

    contentItem: Text {
        text: control.text
        font: control.font
        color: control.enabled ? Theme.text : Theme.faint
        elide: Text.ElideRight
        verticalAlignment: Text.AlignVCenter
    }
    background: Rectangle {
        implicitHeight: 34
        color: control.down ? Theme.bg3 : control.highlighted ? Theme.brandSoft : control.hovered ? Theme.bg2 : "transparent"
        Rectangle {
            visible: control.highlighted
            width: 2
            height: parent.height
            color: Theme.accent
        }
    }
}
