import QtQuick
import QtQuick.Templates as T
import OWStyle

T.CheckBox {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             implicitContentHeight + topPadding + bottomPadding,
                             implicitIndicatorHeight + topPadding + bottomPadding)
    spacing: 10
    padding: 4
    hoverEnabled: true
    font.family: Theme.sans
    font.pixelSize: 13

    indicator: Rectangle {
        x: control.leftPadding
        y: control.topPadding + (control.availableHeight - height) / 2
        implicitWidth: 16
        implicitHeight: 16
        radius: Theme.radius
        color: control.checkState !== Qt.Unchecked ? Theme.accent : Theme.bg0
        border.width: 1
        border.color: control.checkState !== Qt.Unchecked ? Theme.accent
            : control.hovered ? Theme.dim : Theme.line2
        Text {
            anchors.centerIn: parent
            visible: control.checkState !== Qt.Unchecked
            text: control.checkState === Qt.PartiallyChecked ? "\u2013" : "\u2713"
            color: Theme.accentText
            font.pixelSize: 11
            font.bold: true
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
