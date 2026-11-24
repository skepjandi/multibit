import QtQuick
import QtQuick.Controls
import OWStyle

SpinBox {
    id: spin
    property int source: 0
    signal picked(int v)
    editable: true
    Binding { target: spin; property: "value"; value: spin.source; restoreMode: Binding.RestoreNone }
    onValueModified: spin.picked(spin.value)
}
