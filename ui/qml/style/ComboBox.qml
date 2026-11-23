import QtQuick
import QtQuick.Templates as T
import QtQuick.Controls.Basic
import OWStyle

T.ComboBox {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             implicitContentHeight + topPadding + bottomPadding)
    leftPadding: 10
    rightPadding: 30
    topPadding: 6
    bottomPadding: 6
    hoverEnabled: true
    font.family: Theme.mono
    font.pixelSize: 12

    delegate: ItemDelegate {
        required property var model
        required property int index
        width: control.width
        text: control.textRole ? (Array.isArray(control.model) ? model[control.textRole] : model[control.textRole]) : model.modelData
        highlighted: control.highlightedIndex === index
        font: control.font
    }
    indicator: Text {
        x: control.width - width - 10
        y: (control.height - height) / 2
        text: "\u25be"
        color: control.hovered ? Theme.text : Theme.dim
        font.pixelSize: 12
    }
    contentItem: Text {
        text: control.displayText
        font: control.font
        color: control.enabled ? Theme.text : Theme.faint
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }
    background: Rectangle {
        implicitHeight: 32
        implicitWidth: 140
        radius: Theme.radius
        color: Theme.bg0
        border.width: 1
        border.color: control.visualFocus || control.popup.visible ? Theme.accent
            : control.hovered ? Theme.dim : Theme.line2
    }
    popup: T.Popup {
        y: control.height + 2
        width: control.width
        implicitHeight: Math.min(contentItem.implicitHeight + 2, 300)
        padding: 1
        contentItem: ListView {
            clip: true
            implicitHeight: contentHeight
            model: control.popup.visible ? control.delegateModel : null
            currentIndex: control.highlightedIndex
            ScrollBar.vertical: ScrollBar {}
        }
        background: Rectangle {
            color: Theme.bg2
            border.width: 1
            border.color: Theme.line2
            radius: Theme.radius
        }
    }
}
