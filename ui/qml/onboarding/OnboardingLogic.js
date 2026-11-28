.pragma library

// Pure helpers for the onboarding flow (tested by tst_onboarding).

const WELCOME = 0
const PERMISSIONS = 1
const DONE = 2

// The permissions step only exists on an OS that asks for permissions.
function stepsFor(hasPermissionStep) {
    return hasPermissionStep ? [WELCOME, PERMISSIONS, DONE] : [WELCOME, DONE]
}

const features = [
    { name: "Windows & tiling", what: "Tile windows into 10 workspaces with global hotkeys." },
    { name: "Ports & processes", what: "See what listens where, and stop it." },
    { name: "Downloads", what: "Segmented HTTP and torrent downloads." },
    { name: "Keyboard & mouse", what: "Remap keys, buttons and gestures; smooth scrolling." },
    { name: "Equalizer", what: "System-wide EQ using the Equalizer APO format." },
    { name: "Wallpapers & menu bar", what: "Static and live wallpapers; hide and reorder menu bar items." },
    { name: "Awake, clipboard, cleaner", what: "Keep the machine awake, clipboard history, disk cleanup." }
]

const tips = [
    "Key remapping stuck? Hold both Shift keys and both Control keys for 3 seconds to switch it off.",
    "Quit other window tilers before turning tiling on; two tilers fight over every window.",
    "Pages are on Ctrl+1 to Ctrl+9; the tray icon keeps tiling and Awake one click away.",
    "Run this setup again, or review permissions, from Settings."
]

// `active` is false when the permission is granted but the running daemon has not picked it up.
function stateLabel(state, active) {
    if (state === "granted" && active === false) return "Allowed, applying"
    switch (state) {
    case "granted": return "Allowed"
    case "not_determined": return "Not asked yet"
    case "denied": return "Not allowed"
    default: return "Not checked"
    }
}

function pendingRestart(perms) {
    return (perms || []).some(p => p.state === "granted" && p.active === false)
}

// Name of the Theme color for a state: granted is "ok"; a missing required permission is
// "warn", a missing optional or unchecked one is "dim".
function stateTone(state, optional, active) {
    if (state === "granted") return active === false ? "warn" : "ok"
    if (state === "unknown" || optional) return "dim"
    return "warn"
}

function missingRequired(perms) {
    return (perms || []).filter(p => !p.optional && p.state !== "granted")
}

function summary(perms) {
    const required = (perms || []).filter(p => !p.optional)
    const granted = required.filter(p => p.state === "granted").length
    return granted + " of " + required.length + " required permissions allowed"
}
