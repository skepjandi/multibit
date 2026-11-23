import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "Format.js" as Format

ScrollView {
    id: page
    contentWidth: availableWidth
    clip: true

    readonly property var snap: snapshot.result || ({})
    readonly property bool ready: snapshot.loaded
    property var fallback: []     // client-side samples used while stats.history is unavailable
    readonly property bool useFallback: history.error !== "" || !history.loaded
    readonly property var samples: useFallback ? fallback : (history.result || [])
    readonly property var sensorData: sensors.result || ({})
    readonly property var alertData: alerts.result || ({})
    readonly property var activeAlerts: alertData.active || []

    function column(key, scale) {
        return samples.map(s => typeof s[key] === "number" ? s[key] * (scale || 1) : 0)
    }
    function hasColumn(key) {
        return samples.some(s => typeof s[key] === "number")
    }
    function ruleName(id) {
        for (const r of (alertData.rules || []))
            if (r.id === id)
                return r.metric + " > " + r.above
        return id
    }

    DaemonPoll { id: snapshot; method: "stats.snapshot"; interval: 2000; active: page.visible
        onUpdated: {
            if (!page.useFallback)
                return
            const s = result
            let rx = 0, tx = 0
            for (const n of (s.networks || [])) {
                rx += n.received_delta || 0
                tx += n.transmitted_delta || 0
            }
            const list = page.fallback.slice(-299)
            list.push({
                t: Date.now() / 1000,
                cpu: s.cpu_percent || 0,
                memory_used: s.memory ? s.memory.used : 0,
                memory_total: s.memory ? s.memory.total : 0,
                net_rx_per_sec: rx / (interval / 1000),
                net_tx_per_sec: tx / (interval / 1000)
            })
            page.fallback = list
        }
    }
    DaemonPoll { id: history; method: "stats.history"; params: ({ seconds: 300 }); interval: 2000; active: page.visible }
    DaemonPoll { id: sensors; method: "stats.sensors"; interval: 5000; active: page.visible }
    DaemonPoll { id: alerts; method: "alerts.list"; interval: 5000; active: page.visible }

    function lastOf(key) {
        return samples.length ? (samples[samples.length - 1][key] || 0) : 0
    }
    readonly property var rootDisk: {
        const list = snap.disks || []
        for (const d of list)
            if (d.mount_point === "/" || d.mount_point === "C:\\")
                return d
        return list.length ? list[0] : null
    }
    readonly property real rootDiskUsed: rootDisk ? Format.ratio(rootDisk.total - rootDisk.available, rootDisk.total) : 0
    readonly property real memPct: snap.memory ? Format.ratio(snap.memory.used, snap.memory.total) : 0

    ColumnLayout {
        width: page.availableWidth
        spacing: 0

        PageHeader {
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            title: qsTr("Dashboard")
            subtitle: page.ready
                ? ((snap.hostname || qsTr("unknown")) + "  \u00b7  " + (snap.os || "") + "  \u00b7  " + qsTr("up %1").arg(Format.uptime(snap.uptime_secs)))
                : (daemon.connected ? qsTr("waiting for the daemon\u2026") : qsTr("the daemon is not running"))
            Badge {
                visible: page.useFallback && page.ready
                text: qsTr("live samples")
                tone: Theme.warn
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 22
            Layout.bottomMargin: 28
            spacing: 14

            ErrorNote { message: snapshot.error; Layout.fillWidth: true }

            Repeater {
                model: page.activeAlerts
                delegate: Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: alertText.implicitHeight + 20
                    color: Qt.alpha(Theme.bad, 0.12)
                    border.width: 1
                    border.color: Qt.alpha(Theme.bad, 0.6)
                    Accessible.role: Accessible.AlertMessage
                    Accessible.name: alertText.text
                    Rectangle { width: 3; height: parent.height; color: Theme.bad }
                    Text {
                        id: alertText
                        anchors.fill: parent
                        anchors.margins: 10
                        anchors.leftMargin: 18
                        verticalAlignment: Text.AlignVCenter
                        wrapMode: Text.Wrap
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: Theme.bad
                        text: qsTr("ALERT  %1 is %2 (since %3)")
                            .arg(page.ruleName(modelData.rule_id))
                            .arg(Number(modelData.value).toFixed(1))
                            .arg(new Date(modelData.since * 1000).toLocaleTimeString(Qt.locale(), Locale.ShortFormat))
                    }
                }
            }

            // ---- Four big readouts ----
            GridLayout {
                visible: page.ready
                Layout.fillWidth: true
                columns: width > 980 ? 4 : 2
                columnSpacing: 14
                rowSpacing: 14
                Readout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    label: qsTr("CPU")
                    value: (snap.cpu_percent || 0).toFixed(0)
                    unit: "%"
                    fraction: (snap.cpu_percent || 0) / 100
                    tone: Theme.level(snap.cpu_percent || 0, 60, 85)
                    detail: qsTr("%1 cores").arg((snap.cpu_per_core || []).length)
                }
                Readout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    label: qsTr("Memory")
                    value: snap.memory ? (snap.memory.used / 1073741824).toFixed(1) : "\u2013"
                    unit: "GB"
                    fraction: page.memPct / 100
                    tone: Theme.level(page.memPct, 70, 90)
                    detail: snap.memory ? qsTr("of %1").arg(Format.bytes(snap.memory.total)) : ""
                }
                Readout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    label: qsTr("Network")
                    value: Format.rate(page.lastOf("net_rx_per_sec")).split(" ")[0]
                    unit: Format.rate(page.lastOf("net_rx_per_sec")).split(" ").slice(1).join(" ")
                    tone: Theme.accent
                    detail: qsTr("\u2191 %1 up").arg(Format.rate(page.lastOf("net_tx_per_sec")))
                }
                Readout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    label: qsTr("Disk  %1").arg(page.rootDisk ? page.rootDisk.mount_point : "")
                    value: page.rootDiskUsed.toFixed(0)
                    unit: "%"
                    fraction: page.rootDiskUsed / 100
                    tone: Theme.level(page.rootDiskUsed, 75, 90)
                    detail: page.rootDisk ? qsTr("%1 free").arg(Format.bytes(page.rootDisk.available)) : ""
                }
            }

            // ---- History charts ----
            GridLayout {
                visible: page.ready
                Layout.fillWidth: true
                columns: width > 860 ? 2 : 1
                columnSpacing: 14
                rowSpacing: 14

                Card {
                    title: qsTr("CPU history")
                    meta: qsTr("5 min")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    LineChart {
                        Layout.fillWidth: true
                        implicitHeight: 150
                        maxValue: 100
                        formatter: Format.percent
                        series: [{ label: qsTr("CPU"), color: Theme.accent, values: page.column("cpu") }]
                    }
                }
                Card {
                    title: qsTr("Memory history")
                    meta: qsTr("5 min")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    LineChart {
                        Layout.fillWidth: true
                        implicitHeight: 150
                        maxValue: 100
                        formatter: Format.percent
                        series: [{
                            label: qsTr("Memory"), color: Theme.ok,
                            values: page.samples.map(s => Format.ratio(s.memory_used, s.memory_total))
                        }]
                    }
                }
                Card {
                    title: qsTr("Network")
                    meta: qsTr("\u2193 download   \u2191 upload")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    LineChart {
                        Layout.fillWidth: true
                        implicitHeight: 150
                        formatter: Format.rate
                        series: [
                            { label: qsTr("Download"), color: Theme.accent, values: page.column("net_rx_per_sec") },
                            { label: qsTr("Upload"), color: Theme.warn, values: page.column("net_tx_per_sec") }
                        ]
                    }
                }
                Card {
                    title: qsTr("Disk")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    LineChart {
                        visible: page.hasColumn("disk_read_per_sec") || page.hasColumn("disk_write_per_sec")
                        Layout.fillWidth: true
                        implicitHeight: 100
                        formatter: Format.rate
                        series: [
                            { label: qsTr("Read"), color: Theme.accent, values: page.column("disk_read_per_sec") },
                            { label: qsTr("Write"), color: Theme.warn, values: page.column("disk_write_per_sec") }
                        ]
                    }
                    Text {
                        visible: !page.hasColumn("disk_read_per_sec") && !page.hasColumn("disk_write_per_sec")
                        text: qsTr("Disk throughput is not reported on this system.")
                        color: Theme.faint
                        font.family: Theme.mono
                        font.pixelSize: 12
                        wrapMode: Text.Wrap
                        Layout.fillWidth: true
                    }
                    Repeater {
                        model: snap.disks || []
                        delegate: ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 4
                            readonly property real usedPct: Format.ratio(modelData.total - modelData.available, modelData.total)
                            RowLayout {
                                Layout.fillWidth: true
                                Text {
                                    text: modelData.mount_point
                                    font.family: Theme.mono
                                    font.pixelSize: 12
                                    color: Theme.dim
                                    elide: Text.ElideMiddle
                                    Layout.fillWidth: true
                                }
                                Text {
                                    text: qsTr("%1 free / %2").arg(Format.bytes(modelData.available)).arg(Format.bytes(modelData.total))
                                    font.family: Theme.mono
                                    font.pixelSize: 12
                                    color: Theme.dim
                                }
                            }
                            ProgressBar {
                                Layout.fillWidth: true
                                value: usedPct / 100
                                tone: Theme.level(usedPct, 75, 90)
                                Accessible.name: qsTr("Disk %1 used").arg(modelData.mount_point)
                            }
                        }
                    }
                }
            }

            // ---- Sensors ----
            GridLayout {
                visible: page.ready
                Layout.fillWidth: true
                columns: width > 860 ? 3 : 1
                columnSpacing: 14
                rowSpacing: 14

                Card {
                    title: qsTr("Temperatures")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    ErrorNote { message: sensors.error; Layout.fillWidth: true }
                    Text {
                        visible: sensors.loaded && (page.sensorData.temperatures || []).length === 0
                        text: qsTr("No temperature sensors available.")
                        color: Theme.faint
                        font.family: Theme.mono
                        font.pixelSize: 12
                    }
                    Repeater {
                        model: (page.sensorData.temperatures || []).slice(0, 8)
                        delegate: RowLayout {
                            Layout.fillWidth: true
                            Text { text: modelData.label; font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim; Layout.fillWidth: true; elide: Text.ElideRight }
                            Text { text: Format.celsius(modelData.celsius); font.family: Theme.mono; font.pixelSize: 12; font.weight: Font.Medium; color: Theme.level(modelData.celsius, 70, 85) }
                        }
                    }
                }
                Card {
                    id: batteryCard
                    title: qsTr("Battery")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    readonly property var b: page.sensorData.battery
                    Text {
                        visible: !batteryCard.b
                        text: sensors.loaded ? qsTr("No battery.") : ""
                        color: Theme.faint
                        font.family: Theme.mono
                        font.pixelSize: 12
                    }
                    Text {
                        visible: !!batteryCard.b
                        text: batteryCard.b ? Math.round(batteryCard.b.percent) + "%" : ""
                        font.family: Theme.mono
                        font.pixelSize: 34
                        font.weight: Font.DemiBold
                        color: Theme.text
                    }
                    ProgressBar {
                        visible: !!batteryCard.b
                        Layout.fillWidth: true
                        value: batteryCard.b ? batteryCard.b.percent / 100 : 0
                        tone: batteryCard.b ? (batteryCard.b.percent < 20 ? Theme.bad : Theme.ok) : Theme.ok
                        Accessible.name: qsTr("Battery level")
                    }
                    Text {
                        visible: !!batteryCard.b
                        text: batteryCard.b
                            ? ((batteryCard.b.charging ? qsTr("charging") : qsTr("on battery"))
                               + (batteryCard.b.minutes_remaining != null
                                  ? "  \u00b7  " + qsTr("%1 left").arg(Format.duration(batteryCard.b.minutes_remaining * 60)) : ""))
                            : ""
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: Theme.dim
                    }
                }
                Card {
                    title: qsTr("GPU")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    Text {
                        visible: sensors.loaded && (page.sensorData.gpus || []).length === 0
                        text: qsTr("No GPU information available.")
                        color: Theme.faint
                        font.family: Theme.mono
                        font.pixelSize: 12
                    }
                    Repeater {
                        model: page.sensorData.gpus || []
                        delegate: ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 6
                            Text { text: modelData.name; font.family: Theme.sans; font.pixelSize: 14; font.weight: Font.Medium; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true }
                            ProgressBar {
                                visible: modelData.utilization != null
                                Layout.fillWidth: true
                                value: (modelData.utilization || 0) / 100
                                tone: Theme.level(modelData.utilization || 0, 60, 85)
                            }
                            Text {
                                visible: modelData.utilization != null
                                text: qsTr("utilization %1").arg(Format.percent(modelData.utilization))
                                font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim
                            }
                            Text {
                                visible: modelData.memory_used != null
                                text: modelData.memory_total != null
                                    ? qsTr("memory %1 / %2").arg(Format.bytes(modelData.memory_used)).arg(Format.bytes(modelData.memory_total))
                                    : qsTr("memory %1").arg(Format.bytes(modelData.memory_used))
                                font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim
                            }
                            Text {
                                visible: modelData.temperature != null
                                text: qsTr("temperature %1").arg(Format.celsius(modelData.temperature))
                                font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim
                            }
                        }
                    }
                }
            }

            // ---- Top processes ----
            Card {
                visible: page.ready
                title: qsTr("Top processes")
                meta: qsTr("by cpu")
                Layout.fillWidth: true
                Repeater {
                    model: snap.top_processes || []
                    delegate: RowLayout {
                        Layout.fillWidth: true
                        spacing: 16
                        Text { text: modelData.name; font.family: Theme.sans; font.pixelSize: 13; color: Theme.text; Layout.fillWidth: true; elide: Text.ElideRight }
                        Rectangle {
                            Layout.preferredWidth: 120
                            height: 4
                            color: Theme.line
                            Rectangle {
                                width: parent.width * Math.min(1, modelData.cpu_percent / 100)
                                height: parent.height
                                color: Theme.level(modelData.cpu_percent, 40, 80)
                            }
                        }
                        Text { text: Format.percent(modelData.cpu_percent); font.family: Theme.mono; font.pixelSize: 12; color: Theme.text; Layout.preferredWidth: 64; horizontalAlignment: Text.AlignRight }
                        Text { text: Format.bytes(modelData.memory); font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim; Layout.preferredWidth: 84; horizontalAlignment: Text.AlignRight }
                    }
                }
            }
        }
    }
}
