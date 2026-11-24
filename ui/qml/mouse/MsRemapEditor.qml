import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MouseLogic.js" as L

// Add/edit one remap. Only valid combinations can be built: the action categories offered
// depend on the trigger (drag gestures need the drag trigger, scroll modes need hold) and the
// second-level pickers come from mouse.catalog. `existing` is the list the remap is saved into,
// used to refuse a duplicate button + modifiers + trigger.
Card {
    id: editor
    property var labels
    property var catalog: ({})
    property var existing: []
    property int editIndex: -1
    property int button: -1
    property var modifiers: []
    property string trigger: "click1"
    property var action: ({ type: "disabled" })
    signal saved(var remap, int index)

    readonly property string category: L.categoryOf(action)
    readonly property var categories: L.categoriesFor(trigger)
    readonly property var candidate: ({ button: button, modifiers: L.sortedMods(modifiers), trigger: L.triggerFromId(trigger), action: action })
    readonly property bool duplicate: button >= 0 && L.indexOfKey(existing, candidate, editIndex) >= 0
    readonly property bool valid: button >= 0 && L.actionReady(action) && !duplicate

    title: editIndex >= 0 ? qsTr("Edit remap") : qsTr("Add remap")
    visible: false
    Layout.fillWidth: true

    function open(remap, index) {
        editIndex = index
        button = remap ? remap.button : -1
        modifiers = remap ? L.clone(remap.modifiers || []) : []
        trigger = remap ? L.triggerId(remap.trigger) : "click1"
        action = remap ? L.clone(remap.action) : L.defaultAction("system", catalog)
        capture.error = ""
        visible = true
    }
    function setTrigger(id) {
        trigger = id
        if (L.categoriesFor(id).indexOf(category) < 0)
            action = L.defaultAction(L.categoriesFor(id)[0], catalog)
    }
    function setAction(field, value) {
        const next = L.clone(action)
        next[field] = value
        action = next
    }
    function ids(list) { return (list || []).map(e => e.id) }
    function names(list) { return (list || []).map(e => e.label) }
    function buttonNames() { return L.range(32).map(n => labels.button(n)) }

    MbRow {
        label: qsTr("Button")
        hint: editor.button >= 0 ? editor.labels.button(editor.button) : qsTr("Press the button on the mouse, or pick it from the list.")
        ColumnLayout {
            spacing: 6
            MsCapture {
                id: capture
                onCaptured: function (b, mods) {
                    editor.button = b
                    editor.modifiers = mods
                }
            }
            ComboBox {
                model: editor.buttonNames()
                currentIndex: editor.button
                displayText: editor.button < 0 ? qsTr("Choose a button") : currentText
                implicitWidth: 200
                Accessible.name: qsTr("Mouse button")
                onActivated: function (i) { editor.button = i }
            }
        }
    }
    MbRow {
        label: qsTr("Keyboard modifiers")
        hint: qsTr("Held when the button goes down; the match is exact.")
        Repeater {
            model: editor.labels.modifiers
            delegate: CheckBox {
                required property var modelData
                text: modelData.label
                checked: editor.modifiers.indexOf(modelData.id) >= 0
                Accessible.name: modelData.label
                onToggled: editor.modifiers = L.sortedMods(checked
                    ? editor.modifiers.concat([modelData.id]) : editor.modifiers.filter(m => m !== modelData.id))
            }
        }
    }
    MbRow {
        label: qsTr("Trigger")
        MbCombo {
            values: editor.labels.triggerIds
            labels: editor.labels.triggerNames
            source: editor.trigger
            Accessible.name: qsTr("Trigger")
            onPicked: function (v) { editor.setTrigger(v) }
        }
    }
    MbRow {
        label: qsTr("Action")
        MbCombo {
            values: editor.categories
            labels: editor.categories.map(c => editor.labels.categoryNames[editor.labels.categoryIds.indexOf(c)])
            source: editor.category
            Accessible.name: qsTr("Action type")
            onPicked: function (v) { editor.action = L.defaultAction(v, editor.catalog) }
        }
        MbCombo {
            visible: editor.category === "system"
            values: editor.ids(editor.catalog.system_actions)
            labels: editor.names(editor.catalog.system_actions)
            source: editor.action.action || ""
            implicitWidth: 200
            Accessible.name: qsTr("System action")
            onPicked: function (v) { editor.setAction("action", v) }
        }
        TextField {
            visible: editor.category === "key"
            text: editor.action.shortcut || ""
            placeholderText: qsTr("e.g. cmd+shift+4")
            implicitWidth: 200
            Accessible.name: qsTr("Keyboard shortcut")
            onTextEdited: editor.setAction("shortcut", text)
        }
        ComboBox {
            visible: editor.category === "button"
            model: editor.buttonNames()
            currentIndex: editor.action.button === undefined ? 0 : editor.action.button
            implicitWidth: 200
            Accessible.name: qsTr("Act as mouse button")
            onActivated: function (i) { editor.setAction("button", i) }
        }
        MbCombo {
            visible: editor.category === "drag"
            values: editor.ids(editor.catalog.drag_gestures)
            labels: editor.names(editor.catalog.drag_gestures)
            source: editor.action.gesture || ""
            implicitWidth: 220
            Accessible.name: qsTr("Drag gesture")
            onPicked: function (v) { editor.setAction("gesture", v) }
        }
        MbCombo {
            visible: editor.category === "scroll_mode"
            values: editor.ids(editor.catalog.scroll_modes)
            labels: editor.names(editor.catalog.scroll_modes)
            source: editor.action.mode || ""
            Accessible.name: qsTr("Scroll mode")
            onPicked: function (v) { editor.setAction("mode", v) }
        }
    }
    ErrorNote {
        Layout.fillWidth: true
        message: editor.duplicate ? qsTr("Another remap already uses this button, modifiers and trigger.") : ""
    }
    RowLayout {
        spacing: 8
        Button {
            text: qsTr("Save")
            highlighted: true
            enabled: editor.valid
            Accessible.name: qsTr("Save remap")
            onClicked: {
                capture.cancel()
                editor.visible = false
                editor.saved(L.clone(editor.candidate), editor.editIndex)
            }
        }
        Button {
            text: qsTr("Cancel")
            Accessible.name: qsTr("Cancel editing the remap")
            onClicked: {
                capture.cancel()
                editor.visible = false
            }
        }
    }
}
