.pragma library

// Pure formatting helpers shared by every page. All of them tolerate null/undefined/NaN.

function num(n) {
    return (typeof n === "number" && isFinite(n)) ? n : 0
}

function bytes(n) {
    n = num(n)
    const units = ["B", "KB", "MB", "GB", "TB", "PB"]
    let i = 0
    while (n >= 1024 && i < units.length - 1) {
        n /= 1024
        i++
    }
    return n.toFixed(i === 0 ? 0 : 1) + " " + units[i]
}

function rate(n) {
    return bytes(n) + "/s"
}

function percent(n) {
    return num(n).toFixed(1) + "%"
}

function celsius(n) {
    return num(n).toFixed(0) + " \u00b0C"
}

function uptime(secs) {
    secs = Math.floor(num(secs))
    const d = Math.floor(secs / 86400)
    const h = Math.floor((secs % 86400) / 3600)
    const m = Math.floor((secs % 3600) / 60)
    return (d > 0 ? d + "d " : "") + h + "h " + m + "m"
}

// "1:05", "1:02:03"; used for ETA and battery time.
function duration(secs) {
    secs = Math.max(0, Math.round(num(secs)))
    const h = Math.floor(secs / 3600)
    const m = Math.floor((secs % 3600) / 60)
    const s = secs % 60
    const two = (v) => (v < 10 ? "0" : "") + v
    return h > 0 ? h + ":" + two(m) + ":" + two(s) : m + ":" + two(s)
}

// Seconds remaining for a download, or -1 when unknown.
function etaSeconds(total, downloaded, speed) {
    if (typeof total !== "number" || num(speed) <= 0 || total < downloaded)
        return -1
    return (total - downloaded) / speed
}

// Fraction 0..1 of a download, or -1 when the total is unknown.
function fraction(downloaded, total) {
    if (typeof total !== "number" || total <= 0)
        return -1
    return Math.min(1, Math.max(0, num(downloaded) / total))
}

function basename(path) {
    const parts = String(path || "").split(/[\\/]/)
    return parts[parts.length - 1]
}

// file:// URL for a local path, including Windows drive paths.
function fileUrl(path) {
    let p = String(path || "").replace(/\\/g, "/")
    if (p === "")
        return ""
    if (/^[A-Za-z]:/.test(p))
        p = "/" + p
    return "file://" + encodeURI(p).replace(/#/g, "%23").replace(/\?/g, "%3F")
}

// Clamp a list of {t, ...} history samples to at most `n` trailing items.
function tail(list, n) {
    if (!Array.isArray(list))
        return []
    return list.length > n ? list.slice(list.length - n) : list
}

// Percentage 0..100 of used/total.
function ratio(used, total) {
    return num(total) > 0 ? Math.min(100, 100 * num(used) / total) : 0
}

function isDirection(v) {
    return v === "left" || v === "right" || v === "up" || v === "down"
}
