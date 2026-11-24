import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// Frequency response of the editor's current (possibly unsaved) content from `eq.response`,
// refreshed shortly after each edit, and an `eq.benchmark` of the same content.
Card {
    id: card

    property var doc: null
    property bool active: false
    property var response: null
    property int answeredRevision: -1
    property string error: ""
    property var selected: ({})          // channel index -> false when hidden
    property var bench: null
    property string benchError: ""
    property bool benching: false
    property int _token: 0

    readonly property var channels: response ? response.channels || [] : []
    readonly property var shown: L.visibleChannels(channels, selected)
    readonly property var peak: L.selectedPeak(channels, selected)
    readonly property var diagnostics: response ? response.diagnostics || [] : []
    readonly property bool clipping: peak !== null && peak > 0.05

    title: qsTr("Analysis")
    meta: response ? L.rateLabel(response.sample_rate) : ""

    function refresh() {
        if (!doc || !doc.loaded || !active || !daemon.connected)
            return
        const token = ++_token
        const rev = doc.revision
        doc.textOf(function (text, err) {
            if (token !== card._token) return
            if (err !== "") { card.error = err; return }
            daemon.call("eq.response", { text: text, file: card.doc.file, points: 320 }, function (res, error) {
                if (token !== card._token) return
                card.error = error
                if (error === "") {
                    card.response = res
                    card.answeredRevision = rev
                }
            })
        })
    }
    function runBenchmark() {
        if (!doc || benching) return
        benching = true
        benchError = ""
        doc.textOf(function (text, err) {
            if (err !== "") { card.benching = false; card.benchError = err; return }
            daemon.call("eq.benchmark", { text: text, file: card.doc.file, seconds: 2 }, function (res, error) {
                card.benching = false
                card.benchError = error
                if (error === "") card.bench = res
            })
        })
    }
    function toggle(index) {
        const next = Object.assign({}, selected)
        next[index] = selected[index] === false
        selected = next
    }

    onActiveChanged: if (active) debounce.restart()
    Connections {
        target: card.doc
        function onEdited() { debounce.restart() }
    }
    Timer { id: debounce; interval: 350; onTriggered: card.refresh() }

    // ---- Chart ------------------------------------------------------------------------------
    Flow {
        Layout.fillWidth: true
        spacing: 6
        visible: card.channels.length > 1
        Repeater {
            model: card.channels
            delegate: Button {
                required property var modelData
                text: modelData.name
                highlighted: card.selected[modelData.index] !== false
                Accessible.name: qsTr("Show channel %1").arg(modelData.name)
                onClicked: card.toggle(modelData.index)
            }
        }
    }
    EqResponseChart {
        Layout.fillWidth: true
        Layout.preferredHeight: 280
        frequencies: card.response ? card.response.frequencies || [] : []
        channels: card.shown
    }

    // ---- Peak -------------------------------------------------------------------------------
    RowLayout {
        Layout.fillWidth: true
        spacing: 12
        Text {
            text: qsTr("Peak gain")
            font.family: Theme.mono; font.pixelSize: 10; font.letterSpacing: 1
            font.capitalization: Font.AllUppercase
            color: Theme.faint
        }
        Text {
            text: card.peak === null ? "\u2013" : L.dbLabel(card.peak, 1) + " dB"
            font.family: Theme.mono; font.pixelSize: 22; font.weight: Font.DemiBold
            color: card.clipping ? Theme.bad : Theme.text
        }
        Badge { visible: card.clipping; text: qsTr("clipping"); tone: Theme.bad }
        Item { Layout.fillWidth: true }
    }
    Text {
        visible: card.clipping
        Layout.fillWidth: true
        text: qsTr("The curve boosts above 0 dB and will clip loud passages. Lower the preamp by at least %1 dB.")
            .arg((Math.ceil(card.peak * 10) / 10).toFixed(1))
        font.family: Theme.mono; font.pixelSize: 12
        color: Theme.bad
        wrapMode: Text.Wrap
    }
    ErrorNote { message: card.error; Layout.fillWidth: true }
    EqDiagnostics {
        Layout.fillWidth: true
        heading: qsTr("Current text")
        diagnostics: card.diagnostics
        file: card.doc ? card.doc.file : ""
        limit: 6
    }

    // ---- Benchmark --------------------------------------------------------------------------
    Rectangle { Layout.fillWidth: true; Layout.topMargin: 6; implicitHeight: 1; color: Theme.line }
    RowLayout {
        Layout.fillWidth: true
        spacing: 12
        Button {
            text: card.benching ? qsTr("Running...") : qsTr("Benchmark")
            enabled: !card.benching && card.doc !== null && card.doc.loaded
            Accessible.name: qsTr("Benchmark the current configuration")
            onClicked: card.runBenchmark()
        }
        Text {
            Layout.fillWidth: true
            text: qsTr("Runs the configuration on 2 seconds of test audio and reports the cost.")
            font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint
            wrapMode: Text.Wrap
        }
    }
    GridLayout {
        visible: card.bench !== null
        Layout.fillWidth: true
        columns: width >= 560 ? 4 : 2
        columnSpacing: 10
        rowSpacing: 10
        Readout {
            Layout.fillWidth: true; Layout.preferredWidth: 1
            label: qsTr("CPU"); unit: "%"
            value: card.bench ? card.bench.cpu_percent.toFixed(1) : "\u2013"
            fraction: card.bench ? card.bench.cpu_percent / 100 : -1
            tone: card.bench && card.bench.cpu_percent > 50 ? Theme.warn : Theme.accent
        }
        Readout {
            Layout.fillWidth: true; Layout.preferredWidth: 1
            label: qsTr("Real time"); unit: qsTr("x")
            value: card.bench ? card.bench.realtime_factor.toFixed(0) : "\u2013"
            detail: qsTr("faster than real time")
        }
        Readout {
            Layout.fillWidth: true; Layout.preferredWidth: 1
            label: qsTr("Latency"); unit: qsTr("ms")
            value: card.bench ? card.bench.latency_ms.toFixed(1) : "\u2013"
            detail: card.bench ? qsTr("%n step(s)", "", card.bench.steps) : ""
        }
        Readout {
            Layout.fillWidth: true; Layout.preferredWidth: 1
            label: qsTr("Init"); unit: qsTr("ms")
            value: card.bench ? card.bench.init_ms.toFixed(1) : "\u2013"
            detail: qsTr("filter setup")
        }
    }
    ErrorNote { message: card.benchError; Layout.fillWidth: true }
    EqDiagnostics {
        Layout.fillWidth: true
        heading: qsTr("Benchmark")
        diagnostics: card.bench ? card.bench.diagnostics || [] : []
        file: card.doc ? card.doc.file : ""
        limit: 4
    }
}
