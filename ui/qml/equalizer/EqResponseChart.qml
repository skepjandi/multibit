import QtQuick
import QtQuick.Controls
import OWStyle
import "EqualizerLogic.js" as L

// Magnitude response: log frequency axis (low..high Hz), dB axis fitted to the data, one line per
// channel. `channels`: [{ index, name, response_db: [...] }] sampled at `frequencies`.
Control {
    id: chart

    property var frequencies: []
    property var channels: []
    property real low: 20
    property real high: 20000

    readonly property var axis: L.dbAxis(channels)
    readonly property int padLeft: 44
    readonly property int padBottom: 20
    readonly property int padTop: 8
    readonly property int padRight: 10

    function color(i) {
        const palette = [Theme.accent, Theme.text, Qt.darker(Theme.accent, 1.7), Theme.dim,
            Qt.lighter(Theme.accent, 1.4), Qt.darker(Theme.text, 1.6), Theme.faint, Qt.lighter(Theme.dim, 1.4)]
        return palette[i % palette.length]
    }

    implicitHeight: 260
    implicitWidth: 360
    Accessible.role: Accessible.Chart
    Accessible.name: qsTr("Frequency response, %1 to %2 dB").arg(axis.min).arg(axis.max)

    onChannelsChanged: canvas.requestPaint()
    onFrequenciesChanged: canvas.requestPaint()

    Canvas {
        id: canvas
        anchors.fill: parent
        onWidthChanged: requestPaint()
        onHeightChanged: requestPaint()
        onPaint: {
            const ctx = getContext("2d")
            ctx.reset()
            const x0 = chart.padLeft, x1 = width - chart.padRight
            const y0 = chart.padTop, y1 = height - chart.padBottom
            const axis = chart.axis
            const xOf = hz => x0 + L.freqPosition(hz, chart.low, chart.high) * (x1 - x0)
            const yOf = db => y1 - (db - axis.min) / (axis.max - axis.min) * (y1 - y0)
            ctx.font = "10px '" + Theme.mono + "'"
            ctx.textBaseline = "middle"

            // dB grid: a line and a label at every step; 0 dB stands out.
            ctx.textAlign = "right"
            for (let db = axis.min; db <= axis.max + 1e-9; db += axis.step) {
                const y = Math.round(yOf(db)) + 0.5
                ctx.strokeStyle = db === 0 ? Theme.line2 : Qt.alpha(Theme.text, 0.07)
                ctx.lineWidth = 1
                ctx.beginPath(); ctx.moveTo(x0, y); ctx.lineTo(x1, y); ctx.stroke()
                ctx.fillStyle = db === 0 ? Theme.dim : Theme.faint
                ctx.fillText(L.dbLabel(db, 0), x0 - 6, y)
            }
            // Frequency grid.
            ctx.textAlign = "center"
            ctx.textBaseline = "top"
            for (const hz of L.FREQ_TICKS) {
                if (hz < chart.low || hz > chart.high) continue
                const x = Math.round(xOf(hz)) + 0.5
                ctx.strokeStyle = Qt.alpha(Theme.text, 0.07)
                ctx.beginPath(); ctx.moveTo(x, y0); ctx.lineTo(x, y1); ctx.stroke()
                ctx.fillStyle = Theme.faint
                ctx.fillText(L.freqLabel(hz), x, y1 + 5)
            }
            // Lines.
            const freqs = chart.frequencies
            ctx.save()
            ctx.beginPath(); ctx.rect(x0, y0, x1 - x0, y1 - y0); ctx.clip()
            ctx.lineJoin = "round"
            ctx.lineWidth = 1.5
            for (const ch of chart.channels) {
                const values = ch.response_db || []
                if (values.length < 2 || values.length !== freqs.length) continue
                ctx.strokeStyle = chart.color(ch.index)
                ctx.beginPath()
                for (let i = 0; i < values.length; i++) {
                    const x = xOf(freqs[i]), y = yOf(values[i])
                    if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y)
                }
                ctx.stroke()
            }
            ctx.restore()
        }
    }
}
