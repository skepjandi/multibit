pragma Singleton
import QtQuick

// Design tokens for the "instrument panel" look: graphite ground, warm-white text, one amber
// accent, mono capitals for labels and readouts. Every color in the UI comes from here.
QtObject {
    id: theme

    // Surfaces, darkest to lightest.
    readonly property color bg0: "#0a0b0d"
    readonly property color bg1: "#111215"
    readonly property color bg2: "#17191d"
    readonly property color bg3: "#1f2126"
    readonly property color line: "#25282d"
    readonly property color line2: "#353941"

    // Text.
    readonly property color text: "#ece9e2"
    readonly property color dim: "#9a9da5"
    readonly property color faint: "#62666e"
    readonly property color muted: dim

    // Signal colors.
    readonly property color accent: "#ffb224"
    readonly property color accentText: "#1a1100"
    readonly property color ok: "#3ddc97"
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
