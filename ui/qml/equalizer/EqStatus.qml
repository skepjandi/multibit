import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// What the running equalizer is doing: format, latency, CPU, underruns and per-channel peak
// meters from `eq.status`; the routing hint and any error while it is not running.
Card {
    id: card
    property var status: ({})
    property var catalog: ({})
    property string enableError: ""

    readonly property bool running: status.running === true
    readonly property var stats: status.stats || ({})
    readonly property var peaks: stats.peaks_db || []
    readonly property var format: status.format || null
    readonly property var layout: (catalog.channel_layouts || []).find(l => l.channels === peaks.length)

    title: qsTr("Status")
    meta: running ? L.formatLine(format) : ""

    function channelName(i) {
        const names = card.layout ? card.layout.names.filter(n => n.index === i) : []
        return names.length > 0 ? names[0].name : String(i + 1)
    }

    GridLayout {
        visible: card.running
        Layout.fillWidth: true
        columns: width >= 640 ? 4 : 2
        columnSpacing: 10
        rowSpacing: 10
        Readout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            label: qsTr("Latency")
            value: card.status.pipeline_latency_ms !== undefined ? card.status.pipeline_latency_ms.toFixed(1) : "\u2013"
            unit: qsTr("ms")
            detail: card.status.buffer_ms !== undefined ? qsTr("buffer %1").arg(L.latencyLabel(card.status.buffer_ms)) : ""
        }
        Readout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            label: qsTr("Load")
            value: card.stats.load_percent !== undefined ? Math.round(card.stats.load_percent) : "\u2013"
            unit: "%"
            fraction: (card.stats.load_percent || 0) / 100
            tone: (card.stats.load_percent || 0) > 80 ? Theme.bad : (card.stats.load_percent || 0) > 50 ? Theme.warn : Theme.accent
            detail: card.status.steps !== undefined ? qsTr("%n step(s)", "", card.status.steps) : ""
        }
        Readout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            label: qsTr("Underruns")
            value: card.stats.underruns !== undefined ? card.stats.underruns : "\u2013"
            tone: (card.stats.underruns || 0) > 0 ? Theme.warn : Theme.accent
            detail: card.stats.trims !== undefined ? qsTr("%n trim(s)", "", card.stats.trims) : ""
        }
        Readout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            label: qsTr("Channels")
            value: card.format ? card.format.out_channels : "\u2013"
            detail: card.format ? L.rateLabel(card.format.sample_rate) : ""
        }
    }

    // Peak meters, one per channel (dBFS; the daemon reports -120 for silence).
    ColumnLayout {
        visible: card.running && card.peaks.length > 0
        Layout.fillWidth: true
        Layout.topMargin: 6
        spacing: 6
        Text {
            text: qsTr("Output peak")
            font.family: Theme.mono
            font.pixelSize: 10
            font.letterSpacing: 1
            font.capitalization: Font.AllUppercase
            color: Theme.faint
        }
        Repeater {
            model: card.peaks
            delegate: RowLayout {
                required property real modelData
                required property int index
                readonly property string tone: L.meterTone(modelData)
                Layout.fillWidth: true
                spacing: 10
                Text {
                    Layout.preferredWidth: 26
                    text: card.channelName(index)
                    font.family: Theme.mono
                    font.pixelSize: 11
                    color: Theme.dim
                }
                ProgressBar {
                    Layout.fillWidth: true
                    value: L.meterFraction(modelData)
                    tone: parent.tone === "bad" ? Theme.bad : parent.tone === "warn" ? Theme.warn : Theme.ok
                    Behavior on value { NumberAnimation { duration: 120 } }
                    Accessible.name: qsTr("Peak of channel %1").arg(card.channelName(index))
                }
                Text {
                    Layout.preferredWidth: 64
                    horizontalAlignment: Text.AlignRight
                    text: L.peakLabel(modelData) + " dB"
                    font.family: Theme.mono
                    font.pixelSize: 11
                    color: parent.tone === "bad" ? Theme.bad : Theme.dim
                }
            }
        }
    }

    // Not running: why, and how to route system audio in.
    Text {
        visible: !card.running
        Layout.fillWidth: true
        text: card.status.enabled === true
            ? qsTr("Enabled, but the audio devices are not open.")
            : qsTr("The equalizer is off. Turn it on to process system audio.")
        font.family: Theme.mono
        font.pixelSize: 12
        color: Theme.dim
        wrapMode: Text.Wrap
    }
    Text {
        visible: !card.running && (card.status.platform || "") !== ""
        Layout.fillWidth: true
        text: qsTr("Routing: %1").arg(card.status.platform || "")
        font.family: Theme.mono
        font.pixelSize: 12
        color: Theme.text
        wrapMode: Text.Wrap
    }
    ErrorNote { message: card.status.error || ""; Layout.fillWidth: true }
    ErrorNote { message: card.enableError; Layout.fillWidth: true }
    EqDiagnostics {
        Layout.fillWidth: true
        heading: qsTr("Active configuration")
        diagnostics: card.status.diagnostics || []
        limit: 4
    }
}
