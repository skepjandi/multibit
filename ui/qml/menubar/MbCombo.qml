import QtQuick
import QtQuick.Controls
import OWStyle

// ComboBox over parallel `values` (protocol strings) and `labels` (translated text).
ComboBox {
    id: combo
    property var values: []
    property var labels: []
    property string source
    signal picked(string v)
    model: labels
    implicitWidth: 170
    Binding { target: combo; property: "currentIndex"; value: combo.values.indexOf(combo.source); restoreMode: Binding.RestoreNone }
    onActivated: function (index) { combo.picked(combo.values[index]) }
}
