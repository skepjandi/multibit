import QtQuick
import QtQuick.Templates as T
import QtQuick.Controls.Basic
import OWStyle

T.Dialog {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            contentWidth + leftPadding + rightPadding,
                            implicitHeaderWidth, implicitFooterWidth)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             contentHeight + topPadding + bottomPadding
                             + (implicitHeaderHeight > 0 ? implicitHeaderHeight + spacing : 0)
                             + (implicitFooterHeight > 0 ? implicitFooterHeight + spacing : 0))
    padding: 20
    topPadding: 8
    modal: true
    dim: true
    anchors.centerIn: parent

    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.base; easing.type: Easing.OutCubic }
        NumberAnimation { property: "scale"; from: 0.98; to: 1; duration: Theme.base; easing.type: Easing.OutCubic }
    }
    exit: Transition {
        NumberAnimation { property: "opacity"; from: 1; to: 0; duration: Theme.fast }
    }

    background: Rectangle {
        color: Theme.bg1
        border.width: 1
        border.color: Theme.line2
        radius: Theme.radius
        Rectangle { width: parent.width; height: 2; color: Theme.accent }
    }
    header: Label {
        text: control.title
        visible: control.title !== ""
        leftPadding: 20
        rightPadding: 20
        topPadding: 18
        bottomPadding: 4
        font.family: Theme.mono
        font.pixelSize: 11
        font.weight: Font.Medium
        font.letterSpacing: 1.2
        font.capitalization: Font.AllUppercase
        color: Theme.accent
    }
    footer: DialogButtonBox {
        visible: count > 0
    }
    T.Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, 0.62) }
    T.Overlay.modeless: Rectangle { color: Qt.rgba(0, 0, 0, 0.2) }
}
