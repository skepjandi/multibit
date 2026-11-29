pragma Singleton
import QtQuick

// Design tokens for the "instrument panel" look: indigo-tinted graphite ground, cool-white text,
// a light indigo from the logo tile as the one accent and its mint for "ok", mono capitals for labels and
// readouts. The hues come from the logo (assets/logo/multibit-mark.svg). Every color in the UI
// comes from here.
QtObject {
    id: theme

    // Brand indigo, the logo tile.
    readonly property color brand: "#2b2a6f"
    readonly property color brandSoft: Qt.alpha(brand, 0.55)

    // Surfaces, darkest to lightest: graphite with the logo's indigo cast.
    readonly property color bg0: "#0a0a12"
    readonly property color bg1: "#10101b"
    readonly property color bg2: "#171726"
    readonly property color bg3: "#202034"
    readonly property color line: "#26263e"
    readonly property color line2: "#383858"

    // Text.
    readonly property color text: "#ecebf5"
    readonly property color dim: "#9c9db2"
    readonly property color faint: "#65667f"
    readonly property color muted: dim

    // Accent is a light tone of the logo's indigo; mint is the logo's.
    readonly property color accent: "#8d8cff"
    readonly property color accentText: "#0b0b22"
    readonly property color ok: "#7cf0c8"
    readonly property color warn: "#ff8a3d"
    readonly property color bad: "#ff4d6d"
    readonly property color grid: Qt.alpha(text, 0.07)
    readonly property bool dark: true

    // Type.
    readonly property string sans: "IBM Plex Sans"
    readonly property string mono: "IBM Plex Mono"

    // Geometry and motion.
    readonly property int radius: 2
    readonly property int fast: 120
    readonly property int base: 200

    // Green below `warnAt`, orange below `badAt`, red above.
    function level(value, warnAt, badAt) {
        return value >= badAt ? bad : value >= warnAt ? warn : ok
    }
}
