import QtQuick
import QtQuick.Templates as T
import OWStyle

// Vertical gain slider with a centre line; follows `source` until dragged.
T.Slider {
    id: slider
    property real source: 0
    property string name
    orientation: Qt.Vertical
    implicitWidth: 24
    implicitHeight: 100
    stepSize: 0.5
    snapMode: T.Slider.SnapAlways
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    Accessible.name: name
    Binding { target: slider; property: "value"; value: slider.source; when: !slider.pressed; restoreMode: Binding.RestoreNone }

    background: Rectangle {
        x: slider.leftPadding + slider.availableWidth / 2 - width / 2
        y: slider.topPadding
        width: 4
        height: slider.availableHeight
        radius: 1
        color: Theme.bg3
        Rectangle {
            // Fill from the zero line to the handle.
            readonly property real zero: slider.availableHeight * (slider.to / (slider.to - slider.from))
            width: parent.width
            y: Math.min(zero, slider.visualPosition * parent.height)
            height: Math.abs(slider.visualPosition * parent.height - zero)
            color: slider.enabled ? Theme.accent : Theme.faint
        }
        Rectangle {
            x: -4
            y: slider.availableHeight * (slider.to / (slider.to - slider.from))
            width: parent.width + 8
            height: 1
            color: Theme.line2
        }
    }
    handle: Rectangle {
        x: slider.leftPadding + slider.availableWidth / 2 - width / 2
        y: slider.topPadding + slider.visualPosition * (slider.availableHeight - height)
        width: 18
        height: 8
        radius: Theme.radius
        color: slider.pressed ? Theme.accent : Theme.text
        border.width: slider.visualFocus ? 2 : 0
        border.color: Theme.accent
    }
}
