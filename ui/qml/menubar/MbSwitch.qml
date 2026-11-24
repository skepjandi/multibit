import QtQuick
import QtQuick.Controls
import OWStyle

// A Switch that follows `source` (so an optimistic rollback flips it back) and reports user
// toggles through `picked`.
Switch {
    id: sw
    property bool source: false
    signal picked(bool on)
    Binding { target: sw; property: "checked"; value: sw.source; restoreMode: Binding.RestoreNone }
    onToggled: sw.picked(sw.checked)
}
