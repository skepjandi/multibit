import QtQuick
import QtQuick.Templates as T
import OWStyle

T.TextField {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            contentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             contentHeight + topPadding + bottomPadding)
    leftPadding: 10
    rightPadding: 10
    topPadding: 6
    bottomPadding: 6
    color: Theme.text
    selectionColor: Theme.accent
    selectedTextColor: Theme.accentText
    placeholderTextColor: Theme.faint
    font.family: Theme.mono
    font.pixelSize: 13
    verticalAlignment: TextInput.AlignVCenter
    hoverEnabled: true

    Text {
        x: control.leftPadding
        y: control.topPadding
        width: control.width - control.leftPadding - control.rightPadding
        height: control.height - control.topPadding - control.bottomPadding
        text: control.placeholderText
        font: control.font
        color: control.placeholderTextColor
        verticalAlignment: control.verticalAlignment
        elide: Text.ElideRight
        visible: !control.length && !control.preeditText
    }

    background: Rectangle {
        implicitHeight: 32
        implicitWidth: 180
        radius: Theme.radius
        color: Theme.bg0
        border.width: 1
        border.color: control.activeFocus ? Theme.accent : control.hovered ? Theme.dim : Theme.line2
        Behavior on border.color { ColorAnimation { duration: Theme.fast } }
    }
}
