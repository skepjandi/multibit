import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "AwakeLogic.js" as L

// Add or edit a trigger. `conds` is a plain array the rows write into by index; the Repeater
// is rebuilt only when rows are added or removed so typing never loses focus.
Dialog {
    id: dlg
    property var environment: ({})
    property var existing: null        // the trigger being edited, or null for a new one
    property var conds: []
    property int condCount: 0
    property string problem: ""
    property bool saving: false
    signal saved()

    title: existing ? qsTr("Edit trigger") : qsTr("New trigger")
    width: Math.min(parent ? parent.width - 40 : 760, 820)
    anchors.centerIn: Overlay.overlay
    modal: true
    closePolicy: Popup.CloseOnEscape

    readonly property var problemTr: ({
        missing: qsTr("%1 is required"), range: qsTr("%1 must be %2 to %3"),
        needOne: qsTr("Battery level needs a minimum or a maximum")
    })

    function rebuild() {
        const n = conds.length
        condCount = 0
        condCount = n
    }

    function openNew() {
        existing = null
        name.text = ""
        matchBox.currentIndex = 0
        sleepBox.currentIndex = 0
        conds = [L.blankCondition("external_display")]
        problem = ""
        rebuild()
        open()
    }

    function openEdit(trigger) {
        existing = trigger
        name.text = trigger.name || ""
        matchBox.currentIndex = trigger.match === "any" ? 1 : 0
        sleepBox.currentIndex = trigger.allow_display_sleep === true ? 1 : trigger.allow_display_sleep === false ? 2 : 0
        conds = (trigger.conditions || []).map(c => Object.assign({}, c))
        problem = ""
        rebuild()
        open()
    }

    function save() {
        problem = ""
        if (name.text.trim() === "") { problem = qsTr("Give the trigger a name"); return }
        if (conds.length === 0) { problem = qsTr("Add at least one condition"); return }
        for (const c of conds) {
            const p = L.conditionProblem(c, problemTr)
            if (p) { problem = p; return }
        }
        const sleep = [null, true, false][sleepBox.currentIndex]
        const params = {
            name: name.text.trim(),
            match: matchBox.currentIndex === 1 ? "any" : "all",
            conditions: conds.map(L.cleanCondition),
            allow_display_sleep: sleep
        }
        if (existing) params.id = existing.id
        saving = true
        Api.call(existing ? "awake.triggers.update" : "awake.triggers.add", params, (res, err) => {
            saving = false
            if (err !== "") { problem = err; return }
            close()
            saved()
        })
    }

    contentItem: ColumnLayout {
        spacing: 12
        RowLayout {
            Layout.fillWidth: true
            spacing: 10
            TextField { id: name; Layout.fillWidth: true; placeholderText: qsTr("Trigger name"); Accessible.name: qsTr("Trigger name") }
            ComboBox {
                id: matchBox
                model: [qsTr("Match all"), qsTr("Match any")]
                Accessible.name: qsTr("Match mode")
            }
            ComboBox {
                id: sleepBox
                implicitWidth: 230
                model: [qsTr("Display: use setting"), qsTr("Allow display sleep"), qsTr("Keep display awake")]
                Accessible.name: qsTr("Display sleep for this trigger")
            }
        }
        ScrollView {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(conditionColumn.implicitHeight, 320)
            contentWidth: availableWidth
            clip: true
            ColumnLayout {
                id: conditionColumn
                width: parent.width
                spacing: 6
                Repeater {
                    model: dlg.condCount
                    delegate: AwakeConditionRow {
                        Layout.fillWidth: true
                        cond: dlg.conds[index]
                        environment: dlg.environment
                        onChanged: next => dlg.conds[index] = next
                        onRemoved: { dlg.conds.splice(index, 1); dlg.rebuild() }
                    }
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Button {
                text: qsTr("Add condition")
                Accessible.name: qsTr("Add a condition")
                onClicked: { dlg.conds.push(L.blankCondition("external_display")); dlg.rebuild() }
            }
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Cancel"); Accessible.name: qsTr("Cancel"); onClicked: dlg.close() }
            Button { text: qsTr("Save"); highlighted: true; enabled: !dlg.saving; Accessible.name: qsTr("Save trigger"); onClicked: dlg.save() }
        }
        ErrorNote { message: dlg.problem; Layout.fillWidth: true }
    }
}
