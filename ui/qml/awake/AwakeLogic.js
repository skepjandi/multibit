.pragma library

// Pure helpers for the Awake page and the tray: duration and clock formatting, session text,
// and the condition catalog that drives the trigger editor. No QML types, so they can be
// shared by every awake component.

function num(n) {
    return (typeof n === "number" && isFinite(n)) ? n : 0
}

// "1:23:45" under a day, "2d 3:00:00" beyond. Whole seconds.
function clock(secs) {
    secs = Math.max(0, Math.round(num(secs)))
    const d = Math.floor(secs / 86400)
    const h = Math.floor((secs % 86400) / 3600)
    const m = Math.floor((secs % 3600) / 60)
    const s = secs % 60
    const two = (v) => (v < 10 ? "0" : "") + v
    const base = h + ":" + two(m) + ":" + two(s)
    return d > 0 ? d + "d " + base : base
}

// "15 min", "2 h", "1 h 30 min", "1 d": a duration as the quick-start buttons show it.
function durationLabel(secs) {
    secs = Math.max(0, Math.round(num(secs)))
    if (secs % 86400 === 0 && secs > 0) return (secs / 86400) + " d"
    if (secs >= 3600) {
        const h = Math.floor(secs / 3600)
        const m = Math.round((secs % 3600) / 60)
        return m > 0 ? h + " h " + m + " min" : h + " h"
    }
    if (secs >= 60) return Math.round(secs / 60) + " min"
    return secs + " s"
}

// "90m", "2h", "3600s", "1d" to seconds; -1 when the text is not a duration in 1..2592000.
function parseDuration(text) {
    const m = /^\s*(\d+)\s*([smhd])\s*$/i.exec(String(text))
    if (!m) return -1
    const secs = parseInt(m[1], 10) * { s: 1, m: 60, h: 3600, d: 86400 }[m[2].toLowerCase()]
    return secs >= 1 && secs <= 2592000 ? secs : -1
}

// "17:30" or "5:30 PM" for a Unix-ms timestamp, honoring the clock_24h setting.
function clockText(ms, clock24) {
    const d = new Date(ms)
    const two = (v) => (v < 10 ? "0" : "") + v
    if (clock24) return two(d.getHours()) + ":" + two(d.getMinutes())
    const h = d.getHours() % 12 === 0 ? 12 : d.getHours() % 12
    return h + ":" + two(d.getMinutes()) + (d.getHours() < 12 ? " AM" : " PM")
}

// One line for the tray: what is happening and, when it ends, when.
function statusLine(status, settings, tr) {
    status = status || ({})
    settings = settings || ({})
    if (!status.active) return tr.idle
    const m = status.manual
    if (!m) return tr.trigger
    if (m.remaining_secs === null || m.remaining_secs === undefined) return tr.indefinite
    return settings.show_remaining === false ? tr.active : tr.left.arg(clock(m.remaining_secs))
}

// Names of the triggers holding the machine awake, resolved from awake.triggers.list.
function triggerNames(status, triggers) {
    const ids = (status && status.triggers_active) || []
    return ids.map(id => {
        const t = (triggers || []).find(x => x.id === id)
        return t ? t.name : String(id)
    }).join(", ")
}

// Text for a SessionSpec, e.g. "while Xcode runs".
function specText(spec, tr) {
    if (!spec) return ""
    switch (spec.mode) {
    case "duration": return tr.forDuration.arg(durationLabel(spec.seconds))
    case "until": return spec.local_time ? tr.untilTime.arg(spec.local_time) : tr.untilTime.arg(new Date(spec.until_ms).toLocaleTimeString())
    case "while_app": return tr.whileApp.arg(spec.app)
    case "while_download": return tr.whileDownload
    default: return tr.indefinite
    }
}

function endReasonText(reason, tr) {
    return tr[reason] || reason
}

// ---- Trigger conditions -------------------------------------------------------------------
// field kinds: text (optional picker from environment[source]), bool, int (empty = unset).
const CONDITIONS = [
    { type: "external_display", fields: [] },
    { type: "usb_device", fields: [{ key: "name", kind: "text", source: "usb" }] },
    { type: "bluetooth_device", fields: [{ key: "name", kind: "text", source: "bluetooth" }] },
    { type: "app_running", fields: [{ key: "app", kind: "text", source: "apps", required: true }] },
    { type: "app_frontmost", fields: [{ key: "app", kind: "text", source: "apps", required: true }] },
    { type: "battery_charging", fields: [] },
    { type: "battery_level", fields: [
        { key: "above", kind: "int", min: 0, max: 100 },
        { key: "below", kind: "int", min: 0, max: 100 }], needsOne: ["above", "below"] },
    { type: "ac_power", fields: [] },
    { type: "ip_address", fields: [{ key: "address", kind: "text", source: "ips", required: true }] },
    { type: "wifi", fields: [{ key: "ssid", kind: "text", source: "wifi", required: true }] },
    { type: "vpn", fields: [{ key: "name", kind: "text", source: "vpn" }] },
    { type: "audio_output", fields: [
        { key: "headphones", kind: "bool" },
        { key: "name", kind: "text", source: "audio" }] },
    { type: "volume_mounted", fields: [{ key: "volume", kind: "text", source: "volumes", required: true }] },
    { type: "cpu_usage", fields: [
        { key: "above", kind: "int", min: 1, max: 100, required: true },
        { key: "for_secs", kind: "int", min: 0, max: 3600 }] },
    { type: "downloading", fields: [{ key: "dir", kind: "text" }] }
]

function conditionDef(type) {
    return CONDITIONS.find(c => c.type === type) || CONDITIONS[0]
}

function conditionTypes() {
    return CONDITIONS.map(c => c.type)
}

// Translated type and field labels live in the QML (qsTr needs literals); this maps type to a
// default empty condition.
function blankCondition(type) {
    return { type: type }
}

// Strips unset fields so the daemon only sees what the user filled in.
function cleanCondition(c) {
    const out = { type: c.type }
    for (const f of conditionDef(c.type).fields) {
        const v = c[f.key]
        if (f.kind === "text" && typeof v === "string" && v.trim() !== "") out[f.key] = v.trim()
        else if (f.kind === "int" && typeof v === "number") out[f.key] = v
        else if (f.kind === "bool" && v === true) out[f.key] = true
    }
    if (c.negate === true) out.negate = true
    return out
}

// Null when valid, else a short reason (already translated by the caller's `tr` table).
function conditionProblem(c, tr) {
    const def = conditionDef(c.type)
    for (const f of def.fields) {
        const v = c[f.key]
        if (f.required && (v === undefined || v === null || v === "" )) return tr.missing.arg(f.key)
        if (f.kind === "int" && typeof v === "number" && (v < f.min || v > f.max))
            return tr.range.arg(f.key).arg(f.min).arg(f.max)
    }
    if (def.needsOne && !def.needsOne.some(k => typeof c[k] === "number")) return tr.needOne
    return null
}

// A readable one-liner for the trigger list.
function conditionText(c) {
    const n = c.negate ? "not " : ""
    switch (c.type) {
    case "external_display": return n + "external display"
    case "usb_device": return n + "USB " + (c.name || "device")
    case "bluetooth_device": return n + "Bluetooth " + (c.name || "device")
    case "app_running": return n + "app " + c.app
    case "app_frontmost": return n + "frontmost " + c.app
    case "battery_charging": return n + "charging"
    case "battery_level": return n + "battery" + (c.above !== undefined ? " >=" + c.above : "") + (c.below !== undefined ? " <=" + c.below : "") + "%"
    case "ac_power": return n + "on AC"
    case "ip_address": return n + "IP " + c.address
    case "wifi": return n + "Wi-Fi " + c.ssid
    case "vpn": return n + "VPN " + (c.name || "")
    case "audio_output": return n + (c.headphones ? "headphones" : "audio " + (c.name || "output"))
    case "volume_mounted": return n + "volume " + c.volume
    case "cpu_usage": return n + "CPU >=" + c.above + "%" + (c.for_secs ? " for " + c.for_secs + "s" : "")
    case "downloading": return n + "downloading" + (c.dir ? " " + c.dir : "")
    default: return c.type
    }
}

// Picker suggestions out of an awake.environment result.
function suggestions(env, source) {
    env = env || ({})
    switch (source) {
    case "apps": return env.apps || []
    case "volumes": return (env.volumes || []).map(v => v.name)
    case "usb": return env.usb || []
    case "bluetooth": return env.bluetooth || []
    case "wifi": return env.wifi ? [env.wifi] : []
    case "vpn": return env.vpn || []
    case "ips": return env.ips || []
    case "audio": return (env.audio || []).map(a => a.name)
    default: return []
    }
}

function sortedUnique(list) {
    return Array.from(new Set(list)).sort((a, b) => a.localeCompare(b))
}
