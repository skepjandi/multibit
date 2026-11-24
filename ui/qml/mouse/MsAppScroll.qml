import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MouseLogic.js" as L

// Scroll overrides of one app profile: each field either inherits the base value (shown dimmed)
// or is set for this app. `edit(fn)` applies fn to the profile's scroll patch.
ColumnLayout {
    id: sc
    property var labels
    property var patch: ({})
    property var base: ({})
    signal edit(var fn)
    Layout.fillWidth: true
    spacing: 0

    readonly property var fields: [
        { field: "smoothness", kind: "smooth", label: qsTr("Smooth scrolling") },
        { field: "speed", kind: "speed", label: qsTr("Scroll speed") },
        { field: "trackpad_simulation", kind: "bool", label: qsTr("Trackpad simulation") },
        { field: "reverse_direction", kind: "bool", label: qsTr("Reverse direction") }
    ].concat(labels.modifierFields.map(f => ({ field: f.field, kind: "mod", label: f.label })))

    Repeater {
        model: sc.fields
        delegate: MbRow {
            id: row
            required property var modelData
            required property int index
            readonly property bool overridden: L.hasOverride(sc.patch, modelData.field)
            readonly property var shown: overridden ? sc.patch[modelData.field] : sc.base[modelData.field]
            function put(v) {
                sc.edit(function (p) { p[row.modelData.field] = v })
            }
            label: modelData.label
            hint: overridden ? "" : qsTr("Inherited from the global setting.")
            last: index === sc.fields.length - 1
            CheckBox {
                text: qsTr("Override")
                checked: row.overridden
                Accessible.name: qsTr("Override %1 for this app").arg(row.modelData.label)
                onToggled: {
                    const field = row.modelData.field
                    const inherited = sc.base[field]
                    sc.edit(function (p) {
                        if (checked)
                            p[field] = inherited === undefined ? null : inherited
                        else
                            delete p[field]
                    })
                }
            }
            MbCombo {
                visible: row.modelData.kind === "smooth"
                enabled: row.overridden
                values: sc.labels.smoothValues
                labels: sc.labels.smoothLabels
                source: String(row.shown || "")
                Accessible.name: row.modelData.label
                onPicked: function (v) { row.put(v) }
            }
            MbCombo {
                visible: row.modelData.kind === "speed"
                enabled: row.overridden
                values: sc.labels.speedValues
                labels: sc.labels.speedLabels
                source: String(row.shown || "")
                Accessible.name: row.modelData.label
                onPicked: function (v) { row.put(v) }
            }
            MbSwitch {
                visible: row.modelData.kind === "bool"
                enabled: row.overridden
                source: row.shown === true
                Accessible.name: row.modelData.label
                onPicked: function (on) { row.put(on) }
            }
            MbCombo {
                visible: row.modelData.kind === "mod"
                enabled: row.overridden
                values: sc.labels.modChoiceValues
                labels: sc.labels.modChoiceLabels
                source: row.shown ? String(row.shown) : ""
                Accessible.name: row.modelData.label
                onPicked: function (v) { row.put(v === "" ? null : v) }
            }
        }
    }
}
