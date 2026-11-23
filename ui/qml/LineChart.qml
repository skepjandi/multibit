import QtQuick
import QtQuick.Controls
import OWStyle

// Multi-series line chart. `series`: [{values: number[], color, label}]. `maxValue` 0 = auto-scale.
Control {
    id: chart

    property var series: []
    property real maxValue: 0
    property var formatter: function (v) { return v.toFixed(0) }
    readonly property real scaleMax: {
        if (maxValue > 0)
            return maxValue
        let m = 0
        for (const s of series)
            for (const v of s.values)
                m = Math.max(m, v)
        return m > 0 ? m * 1.15 : 1
    }

    implicitHeight: 140
    implicitWidth: 240
    Accessible.role: Accessible.Chart
    Accessible.name: series.map(s => s.label + " " + (s.values.length ? formatter(s.values[s.values.length - 1]) : "")).join(", ")

    onSeriesChanged: canvas.requestPaint()
    onScaleMaxChanged: canvas.requestPaint()

    Canvas {
        id: canvas
        anchors.fill: parent
        onWidthChanged: requestPaint()
        onHeightChanged: requestPaint()
        onPaint: {
            const ctx = getContext("2d")
            ctx.reset()
            const w = width, h = height
            ctx.strokeStyle = Qt.alpha(Theme.text, 0.07)
            ctx.lineWidth = 1
            ctx.setLineDash([2, 4])
            for (let i = 1; i < 4; i++) {
                const y = Math.round(h * i / 4) + 0.5
                ctx.beginPath()
                ctx.moveTo(0, y)
                ctx.lineTo(w, y)
                ctx.stroke()
            }
            ctx.setLineDash([])
            ctx.strokeStyle = Theme.line
            ctx.beginPath()
            ctx.moveTo(0, h - 0.5)
            ctx.lineTo(w, h - 0.5)
            ctx.stroke()
            let first = true
            for (const s of chart.series) {
                const n = s.values.length
                if (n < 2)
                    continue
                const step = w / Math.max(n - 1, 1)
                ctx.beginPath()
                for (let i = 0; i < n; i++) {
                    const x = i * step
                    const y = h - Math.min(1, s.values[i] / chart.scaleMax) * (h - 4) - 2
                    if (i === 0)
                        ctx.moveTo(x, y)
                    else
                        ctx.lineTo(x, y)
                }
                ctx.strokeStyle = s.color
                ctx.lineWidth = 1.5
                ctx.lineJoin = "round"
                ctx.stroke()
                if (first) {
                    ctx.lineTo(w, h)
                    ctx.lineTo(0, h)
                    ctx.closePath()
                    const g = ctx.createLinearGradient(0, 0, 0, h)
                    g.addColorStop(0, Qt.alpha(s.color, 0.28))
                    g.addColorStop(1, Qt.alpha(s.color, 0.0))
                    ctx.fillStyle = g
                    ctx.fill()
                    first = false
                }
            }
        }
    }

    Text {
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 2
        text: chart.formatter(chart.scaleMax)
        font.family: Theme.mono
        font.pixelSize: 10
        color: Theme.faint
    }
}
