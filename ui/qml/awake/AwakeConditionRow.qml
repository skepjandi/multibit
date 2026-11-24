import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "AwakeLogic.js" as L

// One condition in the trigger editor: type, negate, the type's fields, remove. The row owns
// its `cond` object and reports every change through `changed`.
Rectangle {
    id: row
    property var cond: ({ type: "external_display" })
    property var environment: ({})
    signal changed(var cond)
    signal removed()

    readonly property var def: L.conditionDef(cond.type)
    readonly property var typeLabels: [
        qsTr("External display attached"), qsTr("USB device"), qsTr("Bluetooth device"), qsTr("App running"),
        qsTr("App frontmost"), qsTr("Battery charging"), qsTr("Battery level"), qsTr("AC power"),
        qsTr("IP address"), qsTr("Wi-Fi network"), qsTr("VPN connected"), qsTr("Audio output"),
        qsTr("Volume mounted"), qsTr("CPU usage"), qsTr("Download in progress")
    ]
    readonly property var fieldLabels: ({
        name: qsTr("Name"), app: qsTr("App"), above: qsTr("At least %"), below: qsTr("At most %"),
        address: qsTr("Address (ends in * for a prefix)"), ssid: qsTr("SSID"), headphones: qsTr("Headphones"),
        volume: qsTr("Volume"), for_secs: qsTr("For seconds"), dir: qsTr("Folder")
    })

    implicitHeight: lay.implicitHeight + 16
    color: Theme.bg2
    border.width: 1
    border.color: Theme.line

    function set(key, value) {
        const next = Object.assign({}, cond)
        if (value === undefined || value === "") delete next[key]
        else next[key] = value
        cond = next
        changed(next)
    }

    RowLayout {
        id: lay
        anchors.fill: parent
        anchors.margins: 8
        spacing: 10

        ComboBox {
            id: typeBox
            Layout.preferredWidth: 220
            model: row.typeLabels
            currentIndex: Math.max(0, L.conditionTypes().indexOf(row.cond.type))
            Accessible.name: qsTr("Condition type")
            onActivated: function (i) {
                const next = { type: L.conditionTypes()[i] }
                if (row.cond.negate) next.negate = true
                row.cond = next
                row.changed(next)
            }
        }
        CheckBox {
            text: qsTr("Not")
            checked: row.cond.negate === true
            Accessible.name: qsTr("Negate condition")
            onToggled: row.set("negate", checked ? true : undefined)
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Repeater {
                model: row.def.fields
                delegate: Loader {
                    id: slot
                    readonly property var field: modelData
                    Layout.fillWidth: field.kind === "text"
                    sourceComponent: field.kind === "text" ? textField : field.kind === "int" ? intField : boolField
                }
            }
        }
        Button {
            text: qsTr("Remove")
            flat: true
            Accessible.name: qsTr("Remove condition")
            onClicked: row.removed()
        }
    }

    Component {
        id: textField
        AwakePicker {
            readonly property var f: parent.field
            name: row.fieldLabels[f.key]
            placeholder: row.fieldLabels[f.key] + (f.required ? "" : qsTr(" (optional)"))
            value: row.cond[f.key] || ""
            suggestions: f.source ? L.sortedUnique(L.suggestions(row.environment, f.source)) : []
            onEdited: v => row.set(f.key, v)
        }
    }
    Component {
        id: intField
        TextField {
            readonly property var f: parent.field
            implicitWidth: 120
            placeholderText: row.fieldLabels[f.key]
            validator: IntValidator { bottom: f.min; top: f.max }
            Accessible.name: row.fieldLabels[f.key]
            Binding on text { when: !activeFocus; value: row.cond[f.key] === undefined ? "" : String(row.cond[f.key]); restoreMode: Binding.RestoreNone }
            onTextEdited: row.set(f.key, text === "" ? undefined : parseInt(text, 10))
        }
    }
    Component {
        id: boolField
        CheckBox {
            readonly property var f: parent.field
            text: row.fieldLabels[f.key]
            checked: row.cond[f.key] === true
            Accessible.name: row.fieldLabels[f.key]
            onToggled: row.set(f.key, checked ? true : undefined)
        }
    }
}
