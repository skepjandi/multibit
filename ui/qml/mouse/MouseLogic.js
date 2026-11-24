.pragma library

// Pure helpers for the Mouse page: settings copies, remap keys and the trigger/action rules
// that mirror Settings::validate in crates/openwindow-mouse/src/model.rs. No QML types, so
// the rules are unit tested in tests/tst_mouse.qml.

const MODIFIERS = ["shift", "control", "alt", "command"]
const MAX_BUTTON = 31

function clone(v) {
    return v === undefined || v === null ? v : JSON.parse(JSON.stringify(v))
}

// "click1".."click3", "hold", "drag" <-> the wire trigger object.
function triggerId(t) {
    return t.type === "click" ? "click" + t.count : t.type
}

function triggerFromId(id) {
    return id.indexOf("click") === 0 ? { type: "click", count: parseInt(id.slice(5)) } : { type: id }
}

const TRIGGERS = ["click1", "click2", "click3", "hold", "drag"]

// Action categories the editor offers for a trigger. Drag actions only exist for the drag
// trigger and scroll modes only for hold, so invalid pairings cannot be built.
function categoriesFor(trigger) {
    if (trigger === "drag")
        return ["drag"]
    const common = ["system", "key", "button", "disabled"]
    return trigger === "hold" ? common.concat(["scroll_mode"]) : common
}

function sortedMods(mods) {
    return MODIFIERS.filter(m => (mods || []).indexOf(m) >= 0)
}

function remapKey(r) {
    return r.button + "|" + sortedMods(r.modifiers).join(",") + "|" + triggerId(r.trigger)
}

function sameKey(a, b) {
    return remapKey(a) === remapKey(b)
}

function indexOfKey(list, remap, ignore) {
    return (list || []).findIndex((r, i) => i !== ignore && sameKey(r, remap))
}

function categoryOf(action) {
    return action.type === "scroll_mode" ? "scroll_mode" : action.type
}

function defaultAction(category, catalog) {
    switch (category) {
    case "system": return { type: "system", action: firstId(catalog.system_actions, "mission_control") }
    case "key": return { type: "key", shortcut: "" }
    case "button": return { type: "button", button: 0 }
    case "drag": return { type: "drag", gesture: firstId(catalog.drag_gestures, "scroll_and_navigate") }
    case "scroll_mode": return { type: "scroll_mode", mode: firstId(catalog.scroll_modes, "horizontal") }
    default: return { type: "disabled" }
    }
}

function firstId(list, fallback) {
    return list && list.length > 0 ? list[0].id : fallback
}

// The action is complete enough to send; the daemon still validates shortcut syntax.
function actionReady(action) {
    return action.type !== "key" || String(action.shortcut || "").trim() !== ""
}

// Inserts or replaces (`at` >= 0) a remap; any other remap with the same key is replaced.
function upsert(list, remap, at) {
    const out = (list || []).filter((r, i) => i !== at && !sameKey(r, remap))
    const pos = at >= 0 ? Math.min(at, out.length) : out.length
    out.splice(pos, 0, remap)
    return out
}

function without(list, index) {
    return (list || []).filter((r, i) => i !== index)
}

function isRemoved(app, remap) {
    return indexOfKey(app.removed_buttons, remap, -1) >= 0
}

function setRemoved(app, remap, removed) {
    const rest = (app.removed_buttons || []).filter(r => !sameKey(r, remap))
    app.removed_buttons = removed ? rest.concat([clone(remap)]) : rest
}

// ScrollPatch fields: absent = inherit, null = modifier disabled, value = override.
function hasOverride(patch, field) {
    return patch && patch[field] !== undefined
}

function buttonNameFallback(n) {
    return n === 0 ? "Left button" : n === 1 ? "Right button" : n === 2 ? "Middle button" : "Button " + (n + 1)
}

function range(n) {
    const out = []
    for (let i = 0; i < n; i++)
        out.push(i)
    return out
}

function clampSpeed(v) {
    return Math.max(0.1, Math.min(10, Math.round(v * 10) / 10))
}
