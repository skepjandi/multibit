import QtQuick

// Display text for remaps. The catalog (mouse.catalog) supplies the English names of buttons,
// system actions, gestures and scroll modes; unknown ids fall back to the id itself.
QtObject {
    id: labels
    property var catalog: ({})
    readonly property var triggerIds: ["click1", "click2", "click3", "hold", "drag"]
    readonly property var triggerNames: [qsTr("Click"), qsTr("Double click"), qsTr("Triple click"), qsTr("Hold"), qsTr("Click and drag")]
    readonly property var categoryIds: ["system", "key", "button", "disabled", "drag", "scroll_mode"]
    readonly property var categoryNames: [qsTr("System action"), qsTr("Keyboard shortcut"), qsTr("Mouse button"), qsTr("Disabled"), qsTr("Drag gesture"), qsTr("Scroll mode")]
    readonly property var fallbackModifiers: [
        { id: "shift", label: qsTr("Shift") }, { id: "control", label: qsTr("Control") },
        { id: "alt", label: qsTr("Option") }, { id: "command", label: qsTr("Command") }]
    readonly property var modifiers: catalog.modifiers && catalog.modifiers.length > 0 ? catalog.modifiers : fallbackModifiers

    function lookup(list, id) {
        const hit = (list || []).find(e => e.id === id)
        return hit ? hit.label : id
    }
    function trigger(t) {
        const id = t.type === "click" ? "click" + t.count : t.type
        const i = triggerIds.indexOf(id)
        return i >= 0 ? triggerNames[i] : id
    }
    function button(n) {
        const names = catalog.button_names || ({})
        return names[String(n)] || (n === 0 ? qsTr("Left button") : n === 1 ? qsTr("Right button") : n === 2 ? qsTr("Middle button") : qsTr("Button %1").arg(n + 1))
    }
    function modifier(id) { return lookup(modifiers, id) }
    function mods(list) {
        return (list || []).map(m => modifier(m)).join(" + ")
    }
    function action(a) {
        switch (a.type) {
        case "disabled": return qsTr("Disabled")
        case "button": return qsTr("Act as %1").arg(button(a.button))
        case "key": return qsTr("Shortcut %1").arg(a.shortcut)
        case "system": return lookup(catalog.system_actions, a.action)
        case "drag": return lookup(catalog.drag_gestures, a.gesture)
        case "scroll_mode": return qsTr("Scroll mode: %1").arg(lookup(catalog.scroll_modes, a.mode))
        }
        return a.type
    }
    function remap(r) {
        const m = mods(r.modifiers)
        return (m !== "" ? m + " + " : "") + button(r.button) + "  \u00b7  " + trigger(r.trigger) + "  \u2192  " + action(r.action)
    }

    // Choices for a scroll modifier picker: "" is "no modifier".
    readonly property var modChoiceValues: [""].concat(modifiers.map(m => m.id))
    readonly property var modChoiceLabels: [qsTr("None")].concat(modifiers.map(m => m.label))
    readonly property var smoothValues: ["off", "regular", "high"]
    readonly property var smoothLabels: [qsTr("Off"), qsTr("Regular"), qsTr("High")]
    readonly property var speedValues: ["low", "medium", "high"]
    readonly property var speedLabels: [qsTr("Low"), qsTr("Medium"), qsTr("High")]
    readonly property var modifierFields: [
        { field: "horizontal_modifier", label: qsTr("Horizontal scroll"), hint: qsTr("Hold to scroll sideways.") },
        { field: "zoom_modifier", label: qsTr("Zoom"), hint: qsTr("Hold to zoom with the wheel.") },
        { field: "quick_modifier", label: qsTr("Quick scroll"), hint: qsTr("Hold to scroll much further per tick.") },
        { field: "precise_modifier", label: qsTr("Precise scroll"), hint: qsTr("Hold to scroll much less per tick.") }]
}
