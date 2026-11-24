.pragma library

// Pure helpers for the Menu Bar page: colour parsing, drag-and-drop target computation, optimistic
// item moves, filtering and settings patch merging. No QML types are used so they are unit tested
// in tests/tst_menubar.qml.

const SECTIONS = ["always_hidden", "hidden", "visible"]

function sectionRank(section) {
    const i = SECTIONS.indexOf(section)
    return i < 0 ? SECTIONS.length : i
}

// ---- colours ---------------------------------------------------------------------------------

function hex2(v) {
    const n = Math.max(0, Math.min(255, Math.round(v * 255)))
    return (n < 16 ? "0" : "") + n.toString(16).toUpperCase()
}

// "#RGB", "#RGBA", "#RRGGBB", "#RRGGBBAA" (the leading # is optional) -> {r,g,b,a} in 0..1, or null.
// Note the alpha is LAST (the daemon schema), unlike Qt's own "#AARRGGBB".
function parseHex(text) {
    let s = String(text === undefined || text === null ? "" : text).trim()
    if (s[0] === "#")
        s = s.slice(1)
    if (!/^[0-9a-fA-F]+$/.test(s))
        return null
    if (s.length === 3 || s.length === 4)
        s = s.split("").map(c => c + c).join("")
    if (s.length !== 6 && s.length !== 8)
        return null
    const at = i => parseInt(s.substr(i, 2), 16) / 255
    return { r: at(0), g: at(2), b: at(4), a: s.length === 8 ? at(6) : 1 }
}

function formatHex(c) {
    return "#" + hex2(c.r) + hex2(c.g) + hex2(c.b) + hex2(c.a === undefined ? 1 : c.a)
}

// Canonical "#RRGGBBAA", or "" when `text` is not a colour.
function normalizeHex(text) {
    const c = parseHex(text)
    return c ? formatHex(c) : ""
}

function rgbToHsv(r, g, b) {
    const max = Math.max(r, g, b)
    const min = Math.min(r, g, b)
    const d = max - min
    let h = 0
    if (d > 0) {
        if (max === r)
            h = ((g - b) / d) % 6
        else if (max === g)
            h = (b - r) / d + 2
        else
            h = (r - g) / d + 4
        h /= 6
        if (h < 0)
            h += 1
    }
    return { h: h, s: max === 0 ? 0 : d / max, v: max }
}

function hsvToRgb(h, s, v) {
    h = ((h % 1) + 1) % 1
    const i = Math.floor(h * 6)
    const f = h * 6 - i
    const p = v * (1 - s)
    const q = v * (1 - f * s)
    const t = v * (1 - (1 - f) * s)
    switch (i % 6) {
    case 0: return { r: v, g: t, b: p }
    case 1: return { r: q, g: v, b: p }
    case 2: return { r: p, g: v, b: t }
    case 3: return { r: p, g: q, b: v }
    case 4: return { r: t, g: p, b: v }
    default: return { r: v, g: p, b: q }
    }
}

// ---- settings --------------------------------------------------------------------------------

function isObject(v) {
    return v !== null && typeof v === "object" && !Array.isArray(v)
}

// Deep merge of plain objects; `patch` wins. Never mutates its arguments.
function merge(base, patch) {
    const out = isObject(base) ? Object.assign({}, base) : {}
    for (const k of Object.keys(patch || {})) {
        out[k] = isObject(patch[k]) ? merge(out[k], patch[k]) : patch[k]
    }
    return out
}

function isEmpty(obj) {
    return !obj || Object.keys(obj).length === 0
}

// Builds {a: {b: value}} from a dotted path: nest("appearance.tint.mode", "solid").
function nest(path, value) {
    const keys = path.split(".")
    const out = {}
    let cur = out
    for (let i = 0; i < keys.length - 1; i++) {
        cur[keys[i]] = {}
        cur = cur[keys[i]]
    }
    cur[keys[keys.length - 1]] = value
    return out
}

function get(obj, path, fallback) {
    let cur = obj
    for (const k of path.split(".")) {
        if (cur === null || cur === undefined || typeof cur !== "object")
            return fallback
        cur = cur[k]
    }
    return cur === undefined || cur === null ? fallback : cur
}

// ---- items -----------------------------------------------------------------------------------

function itemsIn(items, section) {
    return (items || []).filter(i => i.section === section)
}

function matches(item, query) {
    const q = String(query || "").trim().toLowerCase()
    if (q === "")
        return true
    return [item.owner, item.title, item.bundle_id].some(f => String(f || "").toLowerCase().indexOf(q) >= 0)
}

function filterItems(items, query) {
    return (items || []).filter(i => matches(i, query))
}

// Cache key for a fetched item image: the image changes when the window's frame does.
function imageKey(item) {
    const f = item.frame || {}
    return item.id + "@" + [f.x, f.y, f.width, f.height].join(",")
}

function dataUrl(png) {
    return png && png.png_base64 ? "data:image/png;base64," + png.png_base64 : ""
}

// Where to drop on a lane. `ids` are the lane's item ids in order WITHOUT the dragged item,
// `centers` their vertical centres in the lane's coordinates and `y` the pointer position.
// The result is the `menubar.move` parameter set (without the id).
function dropTarget(section, ids, centers, y) {
    for (let i = 0; i < ids.length; i++) {
        if (y < centers[i])
            return { section: section, before: ids[i] }
    }
    if (ids.length > 0)
        return { section: section, after: ids[ids.length - 1] }
    return { section: section }
}

// Insertion index (0..ids.length) matching dropTarget, for drawing the drop marker.
function dropIndex(centers, y) {
    for (let i = 0; i < centers.length; i++) {
        if (y < centers[i])
            return i
    }
    return centers.length
}

// Applies a move to a copy of the item list, the way the helper will: the item changes section and
// sits before/after the reference item, or at the end of its section when there is none.
function applyMove(items, id, section, before, after) {
    const list = (items || []).filter(i => i.id !== id)
    const moved = (items || []).find(i => i.id === id)
    if (!moved)
        return (items || []).slice()
    const next = Object.assign({}, moved, { section: section })
    let at = -1
    if (before !== undefined && before !== null)
        at = list.findIndex(i => i.id === before)
    else if (after !== undefined && after !== null) {
        const k = list.findIndex(i => i.id === after)
        at = k < 0 ? -1 : k + 1
    }
    if (at < 0) {
        at = list.findIndex(i => sectionRank(i.section) > sectionRank(section))
        if (at < 0)
            at = list.length
    }
    list.splice(at, 0, next)
    return list
}

// Parameters for the keyboard/menu alternatives to dragging. All return a `menubar.move` params
// object (with id) or null when the move is not possible.
function moveToSection(items, id, section) {
    const item = (items || []).find(i => i.id === id)
    if (!item || item.section === section)
        return null
    const lane = itemsIn(items, section)
    const p = { id: id, section: section }
    if (lane.length > 0)
        p.after = lane[lane.length - 1].id
    return p
}

// dir -1: one place left (up in the lane), +1: one place right.
function moveWithin(items, id, dir) {
    const item = (items || []).find(i => i.id === id)
    if (!item)
        return null
    const lane = itemsIn(items, item.section)
    const k = lane.findIndex(i => i.id === id)
    if (dir < 0 && k > 0)
        return { id: id, section: item.section, before: lane[k - 1].id }
    if (dir > 0 && k >= 0 && k < lane.length - 1)
        return { id: id, section: item.section, after: lane[k + 1].id }
    return null
}

// Neighbouring lane for Alt+Left/Right: -1 towards always hidden, +1 towards visible.
function neighbourSection(section, dir, laneNames) {
    const i = laneNames.indexOf(section) + dir
    return i >= 0 && i < laneNames.length ? laneNames[i] : ""
}

// The item can be moved by the user: the helper says so and it is not one of our control items.
function isMovable(item) {
    return !!item && item.movable !== false && item.own !== true
}

// "owner" or "owner - title" caption pair.
function captions(item) {
    const owner = item.owner || ""
    const title = item.title || ""
    return { primary: owner !== "" ? owner : title, secondary: owner !== "" && title !== owner ? title : "" }
}
