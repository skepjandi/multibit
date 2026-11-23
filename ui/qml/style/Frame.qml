import QtQuick
import QtQuick.Templates as T
import OWStyle

T.Frame {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            contentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             contentHeight + topPadding + bottomPadding)
    padding: 14
    background: Rectangle {
        color: Theme.bg1
        border.width: 1
        border.color: Theme.line
        radius: Theme.radius
    }
}
