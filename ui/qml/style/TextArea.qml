import QtQuick
import QtQuick.Templates as T
import OWStyle

T.TextArea {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            contentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             contentHeight + topPadding + bottomPadding)
    padding: 10
    color: Theme.text
    selectionColor: Theme.accent
    selectedTextColor: Theme.accentText
    placeholderTextColor: Theme.faint
    font.family: Theme.mono
    font.pixelSize: 12
    wrapMode: TextEdit.Wrap
    Text {
        x: control.leftPadding
        y: control.topPadding
        width: control.width - control.leftPadding - control.rightPadding
        text: control.placeholderText
        font: control.font
        color: control.placeholderTextColor
        wrapMode: Text.Wrap
        visible: !control.length && !control.preeditText
    }

    background: Rectangle {
        radius: Theme.radius
        color: Theme.bg0
        border.width: 1
        border.color: control.activeFocus ? Theme.accent : Theme.line2
    }
}
