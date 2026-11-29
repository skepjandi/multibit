.pragma library

// Pure helpers for the update card and banner (tested by tst_update). `st` is the result of
// the daemon's `update.status`, or null before the first answer.

function busy(st) {
    return !!st && ["checking", "downloading", "staging"].indexOf(st.phase) >= 0
}

// A newer version exists, this install can replace itself, and nothing is under way.
function canInstall(st) {
    return !!st && st.available === true && st.can_install === true
        && (st.phase === "idle" || st.phase === "failed")
}

// A newer version exists but this install cannot replace itself (a command-line or development
// install, or another OS): the card links to the release page instead.
function needsManualInstall(st) {
    return !!st && st.available === true && st.can_install !== true
        && (st.phase === "idle" || st.phase === "failed")
}

function percent(st) {
    return Math.round(Math.max(0, Math.min(1, st.progress || 0)) * 100)
}

function headline(st) {
    if (!st)
        return "Waiting for the daemon."
    switch (st.phase) {
    case "checking": return "Checking for updates\u2026"
    case "downloading": return "Downloading MultiBit " + st.latest + "\u2026 " + percent(st) + "%"
    case "staging": return "Verifying and unpacking MultiBit " + st.latest + "\u2026"
    case "ready": return "MultiBit " + st.latest + " is downloaded and verified."
    }
    if (st.available)
        return "MultiBit " + st.latest + " is available. You have " + st.current + "."
    if (st.latest)
        return "You are on the latest version (" + st.current + ")."
    return "You have " + st.current + ". Not checked yet."
}

function bannerText(st) {
    if (!st || !st.available)
        return ""
    return st.phase === "ready"
        ? "MultiBit " + st.latest + " is ready to install."
        : "MultiBit " + st.latest + " is available."
}
