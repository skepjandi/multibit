.pragma library

// Pure helpers for the Equalizer page: editor item defaults and immutable list edits, number
// formatting and parsing, nesting depth of If/ElseIf/Else/EndIf blocks, graphic-EQ point
// conversion, filter type rules, meters and chart axes. No QML types, so tst_equalizer can
// load it directly. Translated labels live in the QML (qsTr needs literals).

// Serde tags of the daemon's editor items. The daemon writes `else_if` / `end_if`; the shorter
// spellings are accepted so a hand-built item never loses its block structure.
function normKind(kind) {
    if (kind === "elseif") return "else_if"
    if (kind === "endif") return "end_if"
    if (kind === "graphiceq") return "graphic_eq"
    return kind
}

var ADDABLE = ["preamp", "filter", "graphic_eq", "delay", "copy", "convolution", "include",
    "device", "channel", "stage", "eval", "if", "else_if", "else", "end_if", "vst", "loudness",
    "comment", "raw"]

// Kinds that carry an `enabled` flag (an OFF line is stored as a `#! ` comment).
var SWITCHABLE = ["preamp", "filter", "graphic_eq", "delay", "copy", "convolution", "include",
    "eval", "vst", "loudness"]

function isSwitchable(kind) {
    return SWITCHABLE.indexOf(normKind(kind)) >= 0
}

function isEnabled(item) {
    return !item || item.enabled !== false
}

function defaultItem(kind) {
    switch (normKind(kind)) {
    case "preamp": return { kind: "preamp", enabled: true, gain_db: -3 }
    case "filter": return filterDefaults("PK")
    case "graphic_eq": return { kind: "graphic_eq", enabled: true, points: [[100, 0], [1000, 0], [10000, 0]] }
    case "delay": return { kind: "delay", enabled: true, value: 0, unit: "ms" }
    case "copy": return { kind: "copy", enabled: true, assignments: "L=L R=R" }
    case "convolution": return { kind: "convolution", enabled: true, path: "" }
    case "include": return { kind: "include", enabled: true, path: "" }
    case "device": return { kind: "device", patterns: "all" }
    case "channel": return { kind: "channel", channels: "all" }
    case "stage": return { kind: "stage", stages: "post-mix" }
    case "eval": return { kind: "eval", enabled: true, expression: "" }
    case "if": return { kind: "if", expression: "true" }
    case "else_if": return { kind: "else_if", expression: "true" }
    case "else": return { kind: "else" }
    case "end_if": return { kind: "end_if" }
    case "vst": return { kind: "vst", enabled: true, library: "", thread: false, chunk: null, params: [] }
    case "loudness": return { kind: "loudness", enabled: true, reference_phon: 83, strength_percent: 100 }
    case "comment": return { kind: "comment", text: " " }
    default: return { kind: "raw", text: "" }
    }
}

// ---- Immutable list edits -------------------------------------------------------------------

function updateItem(items, index, patch) {
    if (index < 0 || index >= items.length) return items
    const out = items.slice()
    out[index] = Object.assign({}, out[index], patch)
    return out
}

function insertItem(items, index, item) {
    const out = items.slice()
    out.splice(Math.max(0, Math.min(index, out.length)), 0, item)
    return out
}

function removeItem(items, index) {
    return items.filter((x, i) => i !== index)
}

// Moves one item by `delta` rows; out-of-range moves return the list unchanged.
function moveItem(items, index, delta) {
    const to = index + delta
    if (index < 0 || index >= items.length || to < 0 || to >= items.length) return items
    const out = items.slice()
    const moved = out.splice(index, 1)[0]
    out.splice(to, 0, moved)
    return out
}

// ---- Nesting ----------------------------------------------------------------------------------

// Indent level of every row: contents of If/ElseIf/Else are one level deeper than the keyword
// rows, and an EndIf without an If never goes negative.
function depths(items) {
    const out = []
    let depth = 0
    for (const item of items) {
        const kind = normKind(item.kind)
        if (kind === "if") {
            out.push(depth)
            depth++
        } else if (kind === "else_if" || kind === "else") {
            out.push(Math.max(0, depth - 1))
        } else if (kind === "end_if") {
            depth = Math.max(0, depth - 1)
            out.push(depth)
        } else {
            out.push(depth)
        }
    }
    return out
}

// ---- Numbers ----------------------------------------------------------------------------------

// Shortest text that reads back as the same number (at most 6 decimals); "" for absent values.
function fmt(v) {
    if (v === null || v === undefined || typeof v !== "number" || !isFinite(v)) return ""
    return String(Math.round(v * 1e6) / 1e6)
}

// Number from user text (comma allowed as decimal mark); null when it is not a finite number.
function parseNum(text) {
    const s = String(text === undefined || text === null ? "" : text).trim().replace(",", ".")
    if (s === "" || !/^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i.test(s)) return null
    const v = Number(s)
    return isFinite(v) ? v : null
}

function clamp(v, lo, hi) {
    return Math.max(lo, Math.min(hi, v))
}

// "1k", "2.5k", "250": frequency tick text.
function freqLabel(hz) {
    if (hz >= 1000) return fmt(Math.round(hz / 100) / 10) + "k"
    return fmt(Math.round(hz * 10) / 10)
}

function dbLabel(db, digits) {
    if (typeof db !== "number" || !isFinite(db)) return "\u2013"
    const d = digits === undefined ? 1 : digits
    const s = db.toFixed(d)
    return (db > 0 ? "+" : "") + (Number(s) === 0 ? (0).toFixed(d) : s)
}

function latencyLabel(ms) {
    if (typeof ms !== "number" || !isFinite(ms)) return "\u2013"
    return ms < 10 ? ms.toFixed(1) + " ms" : Math.round(ms) + " ms"
}

function rateLabel(hz) {
    if (typeof hz !== "number" || hz <= 0) return ""
    return fmt(hz / 1000) + " kHz"
}

// "Mic \u2192 Speakers \u00b7 48 kHz \u00b7 2 ch" from eq.status `format`; "" without one.
function formatLine(format) {
    if (!format) return ""
    const parts = []
    if (format.input_name || format.output_name)
        parts.push((format.input_name || "?") + " \u2192 " + (format.output_name || "?"))
    const rate = rateLabel(format.sample_rate)
    if (rate !== "") parts.push(rate)
    if (format.in_channels) {
        const same = format.in_channels === format.out_channels || !format.out_channels
        parts.push(same ? format.in_channels + " ch" : format.in_channels + " \u2192 " + format.out_channels + " ch")
    }
    return parts.join(" \u00b7 ")
}

// ---- Meters -----------------------------------------------------------------------------------

// dBFS to 0..1 on a -60..0 scale; silence (-120) is 0.
function meterFraction(db) {
    if (typeof db !== "number" || !isFinite(db)) return 0
    return clamp((db + 60) / 60, 0, 1)
}

// "ok" below -6 dBFS, "warn" up to -1, "bad" above (likely clipping).
function meterTone(db) {
    if (typeof db !== "number" || !isFinite(db)) return "ok"
    return db > -1 ? "bad" : db > -6 ? "warn" : "ok"
}

function peakLabel(db) {
    if (typeof db !== "number" || !isFinite(db) || db <= -119) return "\u2013\u2013"
    return db.toFixed(1)
}

// ---- Filters ----------------------------------------------------------------------------------

// Which parameter fields a filter type shows. `q`/`bw`: "q" shows Q, "bw" shows bandwidth, "either"
// lets the user pick; `slope`: "variant" (6/12 dB shelf variants of LS/HS) or "octave" (dB/oct).
var FILTER_RULES = {
    PK: { fc: true, gain: true, q: "either" },
    LP: { fc: true, q: "optional" },
    HP: { fc: true, q: "optional" },
    BP: { fc: true, q: "optional" },
    LS: { fc: true, gain: true, q: "optional", slope: "variant" },
    HS: { fc: true, gain: true, q: "optional", slope: "variant" },
    LSC: { fc: true, gain: true, slope: "octave" },
    HSC: { fc: true, gain: true, slope: "octave" },
    NO: { fc: true, q: "optional" },
    AP: { fc: true, q: "required" },
    IIR: { iir: true }
}

var FALLBACK_TYPES = [
    { type: "PK", name: "Peaking" }, { type: "LP", name: "Low-pass" }, { type: "HP", name: "High-pass" },
    { type: "BP", name: "Band-pass" }, { type: "LS", name: "Low shelf" }, { type: "HS", name: "High shelf" },
    { type: "LSC", name: "Low shelf (dB/oct)" }, { type: "HSC", name: "High shelf (dB/oct)" },
    { type: "NO", name: "Notch" }, { type: "AP", name: "All-pass" }, { type: "IIR", name: "Custom coefficients" }
]

function filterRule(ftype) {
    const t = String(ftype || "").toUpperCase()
    if (FILTER_RULES[t]) return FILTER_RULES[t]
    if (t === "PEQ" || t === "MODAL") return FILTER_RULES.PK
    if (t === "LPQ") return FILTER_RULES.LP
    if (t === "HPQ") return FILTER_RULES.HP
    return FILTER_RULES.PK
}

// Types for the picker: the catalog's single-word types (the "LS 6dB" forms are the slope picker
// of LS/HS), plus LSC/HSC which the catalog lists as aliases. The current type is always present.
function filterTypes(catalog, current) {
    const list = []
    const seen = {}
    const add = (type, name) => {
        if (!seen[type]) { seen[type] = true; list.push({ type: type, name: name }) }
    }
    const fromCatalog = catalog && catalog.filter_types ? catalog.filter_types : []
    if (fromCatalog.length === 0) {
        for (const f of FALLBACK_TYPES) add(f.type, f.name)
    } else {
        for (const f of fromCatalog) {
            if (String(f.type).indexOf(" ") >= 0) continue
            add(f.type, f.name)
            if (f.type === "LS") add("LSC", "Low shelf (dB/oct)")
            if (f.type === "HS") add("HSC", "High shelf (dB/oct)")
        }
    }
    if (current) add(String(current).toUpperCase(), String(current).toUpperCase())
    return list
}

function filterDefaults(ftype) {
    const t = String(ftype).toUpperCase()
    const rule = filterRule(t)
    const f = { kind: "filter", enabled: true, ftype: t, slope: null, fc: null, gain: null, q: null,
        bw_oct: null, t60_ms: null, order: null, coefficients: [] }
    if (rule.iir) {
        f.order = 1
        f.coefficients = [1, 0, 1, 0]
        return f
    }
    f.fc = t === "LP" || t === "HP" ? 1000 : t === "LS" || t === "LSC" ? 100 : t === "HS" || t === "HSC" ? 8000 : 1000
    if (rule.gain) f.gain = 0
    if (rule.q === "either" || rule.q === "required") f.q = 1
    if (rule.slope === "octave") f.slope = 12
    return f
}

// Switches the type, keeping Fc/Gain/Q where the new type uses them.
function changeFilterType(filter, ftype) {
    const next = filterDefaults(ftype)
    const rule = filterRule(ftype)
    next.enabled = filter.enabled !== false
    if (!rule.iir) {
        if (typeof filter.fc === "number") next.fc = filter.fc
        if (rule.gain && typeof filter.gain === "number") next.gain = filter.gain
        if (rule.q && filter.q !== null && filter.q !== undefined) next.q = filter.q
        if (rule.q === "either" && filter.q == null && filter.bw_oct != null) {
            next.q = null
            next.bw_oct = filter.bw_oct
        }
    }
    return next
}

// Q and bandwidth are alternatives on a Peaking filter: which one the line uses.
function qMode(filter) {
    return filter.bw_oct !== null && filter.bw_oct !== undefined && (filter.q === null || filter.q === undefined) ? "bw" : "q"
}

// Words after Coefficients: "1 0 1 0" <-> [1, 0, 1, 0]. Returns null if any word is not a number.
function parseCoefficients(text) {
    const words = String(text || "").split(/[\s,;]+/).filter(w => w !== "")
    const out = []
    for (const w of words) {
        const v = parseNum(w)
        if (v === null) return null
        out.push(v)
    }
    return out
}

function coefficientsText(list) {
    return (list || []).map(fmt).join(" ")
}

// An IIR of order N needs 2 * (N + 1) coefficients; "" when the count is right.
function iirProblem(filter) {
    const order = filter.order
    if (typeof order !== "number") return "Order missing"
    const need = 2 * (order + 1)
    const have = (filter.coefficients || []).length
    return have === need ? "" : "needs " + need + " coefficients, has " + have
}

// ---- Graphic EQ -------------------------------------------------------------------------------

// "25 6; 1000 0" (also newlines or commas between pairs) to [[25, 6], [1000, 0]].
// Returns { points, error }; points are sorted by frequency.
function parsePoints(text) {
    const chunks = String(text || "").split(/[;\n]+/).map(s => s.trim()).filter(s => s !== "")
    const points = []
    for (const chunk of chunks) {
        const words = chunk.split(/[\s,]+/).filter(w => w !== "")
        if (words.length !== 2) return { points: [], error: "\u201c" + chunk + "\u201d is not a frequency and gain pair" }
        const hz = parseNum(words[0])
        const db = parseNum(words[1])
        if (hz === null || db === null) return { points: [], error: "\u201c" + chunk + "\u201d is not a number pair" }
        if (hz <= 0) return { points: [], error: "frequency must be above 0 Hz" }
        points.push([hz, db])
    }
    points.sort((a, b) => a[0] - b[0])
    return { points: points, error: "" }
}

function pointsText(points) {
    return (points || []).map(p => fmt(p[0]) + " " + fmt(p[1])).join("; ")
}

// ISO one-third-octave centres, 20 Hz to 20 kHz (31 bands).
var ISO_BANDS = [20, 25, 31.5, 40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800,
    1000, 1250, 1600, 2000, 2500, 3150, 4000, 5000, 6300, 8000, 10000, 12500, 16000, 20000]

// Gain at `hz` by linear interpolation in dB over log frequency; flat beyond the ends.
function interpolateDb(points, hz) {
    if (!points || points.length === 0) return 0
    if (hz <= points[0][0]) return points[0][1]
    const last = points[points.length - 1]
    if (hz >= last[0]) return last[1]
    for (let i = 1; i < points.length; i++) {
        if (hz <= points[i][0]) {
            const a = points[i - 1], b = points[i]
            const t = (Math.log(hz) - Math.log(a[0])) / (Math.log(b[0]) - Math.log(a[0]))
            return a[1] + (b[1] - a[1]) * t
        }
    }
    return last[1]
}

// Replaces the points with the 31-band ISO grid sampled from the current curve (0.1 dB steps).
function resampleIso(points) {
    return ISO_BANDS.map(hz => [hz, Math.round(interpolateDb(points, hz) * 10) / 10])
}

// Slider range in dB: at least +-12, widened (in 6 dB steps) to hold every point.
function bandRange(points) {
    let m = 12
    for (const p of points || [])
        m = Math.max(m, Math.ceil(Math.abs(p[1]) / 6) * 6)
    return m
}

function setBandGain(points, index, db) {
    const out = points.map(p => [p[0], p[1]])
    out[index][1] = Math.round(clamp(db, -60, 60) * 10) / 10
    return out
}

// ---- Delay / loudness -------------------------------------------------------------------------

// Delay length in ms for a quick sanity readout; samples need the sample rate.
function delayMs(delay, sampleRate) {
    if (delay.unit === "samples") return sampleRate > 0 ? delay.value / sampleRate * 1000 : null
    return delay.value
}

// ---- VST ----------------------------------------------------------------------------------------

function setParam(params, index, patch) {
    const out = params.map(p => [p[0], p[1]])
    if (patch.name !== undefined) out[index][0] = patch.name
    if (patch.value !== undefined) out[index][1] = patch.value
    return out
}

function addParam(params) {
    return (params || []).concat([["Parameter", 0]])
}

function removeParam(params, index) {
    return params.filter((p, i) => i !== index)
}

function chunkSize(chunk) {
    if (!chunk) return 0
    const pad = (chunk.match(/=+$/) || [""])[0].length
    return Math.max(0, Math.floor(chunk.length * 3 / 4) - pad)
}

// ---- Names for hints ------------------------------------------------------------------------

// Unique channel names across the catalog's layouts, in first-seen order, plus "all".
function channelNames(catalog) {
    const out = ["all"]
    const layouts = catalog && catalog.channel_layouts ? catalog.channel_layouts : []
    for (const layout of layouts)
        for (const n of layout.names || [])
            if (out.indexOf(n.name) < 0) out.push(n.name)
    return out
}

// Appends a whitespace-separated token unless it is already there.
function appendToken(text, token) {
    const words = String(text || "").split(/\s+/).filter(w => w !== "")
    if (words.indexOf(token) >= 0) return words.join(" ")
    return words.concat([token]).join(" ")
}

// Appends `token` to a `sep`-separated list (for example "; " between device patterns).
function appendList(text, token, sep) {
    const parts = String(text || "").split(sep.trim()).map(s => s.trim()).filter(s => s !== "")
    if (parts.indexOf(token) >= 0) return parts.join(sep)
    return parts.concat([token]).join(sep)
}

// ---- Diagnostics ------------------------------------------------------------------------------

// { line: {severity, message} } for diagnostics in `file` (or without a file); an error beats a
// warning on the same line. Lines are 1-based like the daemon's.
function diagnosticsByLine(diags, file) {
    const out = {}
    for (const d of diags || []) {
        if (d.file && file && d.file !== file) continue
        const cur = out[d.line]
        if (!cur || (d.severity === "error" && cur.severity !== "error"))
            out[d.line] = { severity: d.severity, message: d.message }
    }
    return out
}

function countSeverity(diags, severity) {
    return (diags || []).filter(d => d.severity === severity).length
}

// ---- Response chart ---------------------------------------------------------------------------

var FREQ_TICKS = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000]

// Position 0..1 of `hz` on a log axis from `low` to `high`.
function freqPosition(hz, low, high) {
    return (Math.log(hz) - Math.log(low)) / (Math.log(high) - Math.log(low))
}

// dB axis { min, max, step } holding every selected channel: multiples of the step, at least +-6.
function dbAxis(channels) {
    let lo = 0, hi = 0
    for (const c of channels || [])
        for (const v of c.response_db || []) {
            if (v < lo) lo = v
            if (v > hi) hi = v
        }
    const span = Math.max(hi - lo, 6)
    const step = span <= 12 ? 3 : span <= 30 ? 6 : span <= 60 ? 12 : 24
    return { min: Math.floor((lo - 0.01) / step) * step, max: Math.ceil((hi + 0.01) / step) * step, step: step }
}

// Channel ids (indexes) switched on in the selector; `selected` is a map or null for "all".
function visibleChannels(channels, selected) {
    return (channels || []).filter(c => !selected || selected[c.index] !== false)
}

// Peak of the selected channels in dB (the response's peak_db when all are shown).
function selectedPeak(channels, selected) {
    let peak = null
    for (const c of visibleChannels(channels, selected))
        for (const v of c.response_db || [])
            if (peak === null || v > peak) peak = v
    return peak
}
