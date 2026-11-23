import QtQuick
import QtQuick.Templates as T
import OWStyle

T.Switch {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             implicitContentHeight + topPadding + bottomPadding,
                             implicitIndicatorHeight + topPadding + bottomPadding)
    spacing: 12
    padding: 4
    hoverEnabled: true
    font.family: Theme.sans
    font.pixelSize: 13

    indicator: Rectangle {
        x: control.leftPadding
        y: control.topPadding + (control.availableHeight - height) / 2
        implicitWidth: 38
        implicitHeight: 20
        radius: 2
        color: control.checked ? Qt.alpha(Theme.accent, 0.22) : Theme.bg0
        border.width: 1
        border.color: control.checked ? Theme.accent : control.hovered ? Theme.dim : Theme.line2
        Rectangle {
            width: 14
            height: 14
            radius: 1
            y: 3
            x: control.checked ? parent.width - width - 3 : 3
            color: control.checked ? Theme.accent : Theme.dim
            Behavior on x { NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }
        }
    }
    contentItem: Text {
        leftPadding: control.indicator.width + control.spacing
        text: control.text
        font: control.font
        color: control.enabled ? Theme.text : Theme.faint
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }
}
