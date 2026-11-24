import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// A setting that is either off (null) or a number: a switch plus a spin box.
RowLayout {
    id: opt
    property var value: null
    property int from: 1
    property int to: 99
    property int fallback: 10
    property string suffix
    property string name
    signal changed(var value)
    spacing: 10

    readonly property bool on: value !== null && value !== undefined

    Switch {
        checked: opt.on
        Accessible.name: opt.name
        onToggled: opt.changed(checked ? (spin.value > 0 ? spin.value : opt.fallback) : null)
    }
    SpinBox {
        id: spin
        from: opt.from
        to: opt.to
        editable: true
        enabled: opt.on
        Accessible.name: qsTr("%1 amount").arg(opt.name)
        Binding on value {
            when: !(spin.activeFocus || (spin.contentItem && spin.contentItem.activeFocus))
            value: opt.on ? opt.value : opt.fallback
            restoreMode: Binding.RestoreNone
        }
        onValueModified: opt.changed(value)
    }
    Text { text: opt.suffix; font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint }
}
