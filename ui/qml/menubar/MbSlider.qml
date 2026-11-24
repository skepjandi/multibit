import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Templates as T
import OWStyle

// Slider with a mono value readout. Follows `source`; user changes go out through `picked`.
RowLayout {
    id: root
    property real from: 0
    property real to: 100
    property real stepSize: 1
    property real source: 0
    property int decimals: 0
    property string unit
    property string name
    property alias pressed: slider.pressed
    signal picked(real v)
    spacing: 10

    T.Slider {
        id: slider
        Layout.fillWidth: true
        implicitWidth: 100
        implicitHeight: 28
        from: root.from
        to: root.to
        stepSize: root.stepSize
        snapMode: T.Slider.SnapAlways
        hoverEnabled: true
        focusPolicy: Qt.StrongFocus
        Accessible.name: root.name
        Binding { target: slider; property: "value"; value: root.source; when: !slider.pressed; restoreMode: Binding.RestoreNone }
        onMoved: root.picked(slider.value)

        background: Rectangle {
            x: slider.leftPadding
            y: slider.topPadding + slider.availableHeight / 2 - height / 2
            width: slider.availableWidth
            height: 4
            radius: 1
            color: Theme.bg3
            Rectangle {
                width: slider.visualPosition * parent.width
                height: parent.height
                radius: 1
                color: slider.enabled ? Theme.accent : Theme.faint
            }
        }
        handle: Rectangle {
            x: slider.leftPadding + slider.visualPosition * (slider.availableWidth - width)
            y: slider.topPadding + slider.availableHeight / 2 - height / 2
            width: 10
            height: 18
            radius: Theme.radius
            color: !slider.enabled ? Theme.faint : slider.pressed ? Theme.accent : Theme.text
            border.width: slider.visualFocus ? 2 : 0
            border.color: Theme.accent
        }
    }
    Text {
        text: Number(slider.value).toFixed(root.decimals) + root.unit
        font.family: Theme.mono
        font.pixelSize: 12
        color: root.enabled ? Theme.text : Theme.faint
        horizontalAlignment: Text.AlignRight
        Layout.preferredWidth: 46
    }
}
