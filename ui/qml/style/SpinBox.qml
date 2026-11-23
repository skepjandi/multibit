import QtQuick
import QtQuick.Templates as T
import OWStyle

T.SpinBox {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            contentItem.implicitWidth + 2 * 34 + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             implicitContentHeight + topPadding + bottomPadding)
    leftPadding: 34
    rightPadding: 34
    hoverEnabled: true
    font.family: Theme.mono
    font.pixelSize: 13

    validator: IntValidator {
        locale: control.locale.name
        bottom: Math.min(control.from, control.to)
        top: Math.max(control.from, control.to)
    }
    contentItem: TextInput {
        text: control.displayText
        font: control.font
        color: Theme.text
        selectionColor: Theme.accent
        selectedTextColor: Theme.accentText
        horizontalAlignment: Qt.AlignHCenter
        verticalAlignment: Qt.AlignVCenter
        readOnly: !control.editable
        validator: control.validator
        inputMethodHints: Qt.ImhFormattedNumbersOnly
    }
    up.indicator: Rectangle {
        x: control.mirrored ? 0 : parent.width - width
        height: parent.height
        width: 34
        color: control.up.pressed ? Theme.bg3 : control.up.hovered ? Theme.bg2 : "transparent"
        Text { anchors.centerIn: parent; text: "+"; color: control.enabled ? Theme.text : Theme.faint; font.pixelSize: 16 }
    }
    down.indicator: Rectangle {
        x: control.mirrored ? parent.width - width : 0
        height: parent.height
        width: 34
        color: control.down.pressed ? Theme.bg3 : control.down.hovered ? Theme.bg2 : "transparent"
        Text { anchors.centerIn: parent; text: "\u2212"; color: control.enabled ? Theme.text : Theme.faint; font.pixelSize: 16 }
    }
    background: Rectangle {
        implicitHeight: 32
        implicitWidth: 130
        radius: Theme.radius
        color: Theme.bg0
        border.width: 1
        border.color: control.activeFocus ? Theme.accent : Theme.line2
    }
}
