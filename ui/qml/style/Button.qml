import QtQuick
import QtQuick.Templates as T
import OWStyle

// Default: outlined. `highlighted`: solid accent (the one primary action). `flat`: text only.
T.Button {
    id: control
    implicitWidth: Math.max(implicitBackgroundWidth + leftInset + rightInset,
                            implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(implicitBackgroundHeight + topInset + bottomInset,
                             implicitContentHeight + topPadding + bottomPadding)
    leftPadding: 14
    rightPadding: 14
    topPadding: 7
    bottomPadding: 7
    spacing: 8
    font.family: Theme.mono
    font.pixelSize: 11
    font.weight: Font.Medium
    font.capitalization: Font.AllUppercase
    font.letterSpacing: 0.8
    hoverEnabled: true

    readonly property color tone: !enabled ? Theme.faint
        : highlighted ? Theme.accentText : Theme.text

    contentItem: Text {
        text: control.text
        font: control.font
        color: control.tone
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }
    background: Rectangle {
        implicitHeight: 30
        radius: Theme.radius
        color: !control.enabled ? "transparent"
            : control.highlighted ? (control.down ? Qt.darker(Theme.accent, 1.15)
                                    : control.hovered ? Qt.lighter(Theme.accent, 1.1) : Theme.accent)
            : control.down ? Theme.bg3
            : control.hovered ? Theme.bg2 : "transparent"
        border.width: control.flat || control.highlighted ? 0 : 1
        border.color: control.visualFocus ? Theme.accent
            : control.hovered ? Theme.dim : Theme.line2
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }
}
