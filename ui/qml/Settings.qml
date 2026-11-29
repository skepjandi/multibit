import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Layouts

ScrollView {
    id: page
    contentWidth: availableWidth
    clip: true

    property string reloadMessage: ""
    property var override: null
    readonly property var cfg: override || cfgPoll.result
    readonly property var alertData: alertPoll.result || ({ rules: [] })
    property string alertError: ""

    DaemonPoll { id: cfgPoll; method: "config.get"; interval: 10000; active: page.visible }
    DaemonPoll { id: alertPoll; method: "alerts.list"; interval: 5000; active: page.visible }

    // Flatten nested config into [{ key, value }] rows ("section.key" = scalar).
    function flatten(obj, prefix, out) {
        for (const k of Object.keys(obj)) {
            const v = obj[k]
            const key = prefix ? prefix + "." + k : k
            if (v !== null && typeof v === "object" && !Array.isArray(v) && Object.keys(v).length > 0)
                flatten(v, key, out)
            else
                out.push({ key: key, value: Array.isArray(v) || v === null || typeof v === "object" ? JSON.stringify(v) : String(v) })
        }
        return out
    }
    readonly property var cfgRows: cfg ? flatten(cfg, "", []) : []

    function reload() {
        Api.call("config.reload", {}, function (result, error) {
            if (error === "") {
                page.override = result
                page.reloadMessage = qsTr("Configuration reloaded.")
            } else {
                page.reloadMessage = ""
            }
        })
    }
    function saveRules(rules) {
        alertError = ""
        Api.call("alerts.set", { rules: rules }, function (r, e) { alertError = e; alertPoll.refresh() })
    }

    component HeadText: Text {
        font.family: Theme.mono
        font.pixelSize: 11
        font.letterSpacing: 1
        font.capitalization: Font.AllUppercase
        color: Theme.faint
    }
    component CellText: Text {
        font.family: Theme.mono
        font.pixelSize: 12
        color: Theme.dim
        elide: Text.ElideRight
        verticalAlignment: Text.AlignVCenter
    }

    ColumnLayout {
        width: page.availableWidth
        spacing: 0

        PageHeader {
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            title: qsTr("Settings")
            subtitle: page.cfg
                ? qsTr("%1 config keys  \u00b7  %2 alert rule(s)").arg(page.cfgRows.length).arg((page.alertData.rules || []).length)
                : (daemon.connected ? qsTr("loading configuration\u2026") : qsTr("the daemon is not running"))
            Text {
                visible: page.reloadMessage !== ""
                text: page.reloadMessage
                font.family: Theme.mono
                font.pixelSize: 12
                color: Theme.ok
            }
            Button {
                text: qsTr("Reload config.toml")
                highlighted: true
                Accessible.name: qsTr("Reload config.toml")
                onClicked: page.reload()
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 22
            Layout.bottomMargin: 28
            spacing: 14

            Card {
                title: qsTr("Setup")
                meta: qsTr("onboarding and permissions")
                Layout.fillWidth: true
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Text {
                        text: qsTr("Walk through what MultiBit does and which OS permissions it needs.")
                        font.family: Theme.sans
                        font.pixelSize: 13
                        color: Theme.dim
                        wrapMode: Text.Wrap
                        Layout.fillWidth: true
                    }
                    Button {
                        text: qsTr("Review permissions")
                        Accessible.name: qsTr("Review permissions")
                        onClicked: Api.onboardingRequested(1)
                    }
                    Button {
                        text: qsTr("Run setup again")
                        highlighted: true
                        Accessible.name: qsTr("Run setup again")
                        onClicked: Api.onboardingRequested(0)
                    }
                }
            }

            UpdateCard {}

            Card {
                title: qsTr("Configuration")
                meta: qsTr("effective, read-only")
                Layout.fillWidth: true
                ErrorNote { message: cfgPoll.error; Layout.fillWidth: true }
                Text {
                    visible: !page.cfg && cfgPoll.error === ""
                    text: daemon.connected ? qsTr("Loading\u2026") : qsTr("The daemon is not running.")
                    horizontalAlignment: Text.AlignHCenter
                    font.family: Theme.mono
                    font.pixelSize: 12
                    color: Theme.faint
                    Layout.fillWidth: true
                    Layout.topMargin: 12
                    Layout.bottomMargin: 12
                }
                Text {
                    visible: !!page.cfg && page.cfgRows.length === 0
                    text: qsTr("The configuration is empty; defaults are in effect.")
                    horizontalAlignment: Text.AlignHCenter
                    font.family: Theme.mono
                    font.pixelSize: 12
                    color: Theme.faint
                    Layout.fillWidth: true
                    Layout.topMargin: 12
                    Layout.bottomMargin: 12
                }
                Rectangle {
                    visible: page.cfgRows.length > 0
                    Layout.fillWidth: true
                    implicitHeight: Math.min(cfgCol.implicitHeight + 16, 380)
                    clip: true
                    color: Theme.bg0
                    border.width: 1
                    border.color: Theme.line
                    radius: Theme.radius
                    Accessible.role: Accessible.StaticText
                    Accessible.name: qsTr("Effective configuration")
                    Accessible.description: JSON.stringify(page.cfg)
                    Flickable {
                      id: cfgFlick
                      anchors.fill: parent
                      anchors.margins: 1
                      contentWidth: width
                      contentHeight: cfgCol.implicitHeight + 16
                      boundsBehavior: Flickable.StopAtBounds
                      clip: true
                      ScrollBar.vertical: ScrollBar {}
                    ColumnLayout {
                        id: cfgCol
                        x: 14; y: 8
                        width: cfgFlick.width - 28
                        spacing: 0
                        Repeater {
                            model: page.cfgRows
                            delegate: RowLayout {
                                Layout.fillWidth: true
                                spacing: 16
                                Text {
                                    text: modelData.key
                                    font.family: Theme.mono
                                    font.pixelSize: 12
                                    color: Theme.dim
                                    elide: Text.ElideMiddle
                                    Layout.preferredWidth: Math.min(360, cfgCol.width * 0.4)
                                    Layout.preferredHeight: 24
                                    verticalAlignment: Text.AlignVCenter
                                }
                                Text {
                                    text: modelData.value
                                    font.family: Theme.mono
                                    font.pixelSize: 12
                                    color: modelData.value === "true" ? Theme.ok : modelData.value === "false" ? Theme.faint
                                        : (isNaN(Number(modelData.value)) ? Theme.text : Theme.accent)
                                    elide: Text.ElideRight
                                    Layout.fillWidth: true
                                    Layout.preferredHeight: 24
                                    verticalAlignment: Text.AlignVCenter
                                }
                            }
                        }
                    }
                    }
                }
            }

            Card {
                title: qsTr("Alert rules")
                meta: qsTr("%1 rule(s)").arg((page.alertData.rules || []).length)
                Layout.fillWidth: true
                ErrorNote { message: alertPoll.error || page.alertError; Layout.fillWidth: true }

                // Table header
                RowLayout {
                    visible: (page.alertData.rules || []).length > 0
                    Layout.fillWidth: true
                    Layout.preferredHeight: 26
                    spacing: 12
                    HeadText { text: qsTr("Rule"); Layout.fillWidth: true; Layout.preferredWidth: 3 }
                    HeadText { text: qsTr("Metric"); Layout.preferredWidth: 110 }
                    HeadText { text: qsTr("Above"); Layout.preferredWidth: 70; horizontalAlignment: Text.AlignRight }
                    HeadText { text: qsTr("For"); Layout.preferredWidth: 70; horizontalAlignment: Text.AlignRight }
                    Item { Layout.preferredWidth: 84 }
                }
                Rectangle { visible: (page.alertData.rules || []).length > 0; Layout.fillWidth: true; height: 1; color: Theme.line }

                Text {
                    visible: alertPoll.loaded && (page.alertData.rules || []).length === 0
                    text: qsTr("No alert rules. Add one below to be warned when a metric stays high.")
                    font.family: Theme.mono
                    font.pixelSize: 12
                    color: Theme.faint
                    wrapMode: Text.Wrap
                    Layout.fillWidth: true
                    Layout.topMargin: 6
                    Layout.bottomMargin: 6
                }
                Repeater {
                    model: page.alertData.rules || []
                    delegate: Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: 38
                        color: ruleHover.hovered ? Theme.bg2 : "transparent"
                        HoverHandler { id: ruleHover }
                        Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
                        RowLayout {
                            anchors.fill: parent
                            spacing: 12
                            CellText { text: modelData.id; Layout.fillWidth: true; Layout.preferredWidth: 3 }
                            CellText { text: modelData.metric; color: Theme.text; Layout.preferredWidth: 110 }
                            CellText { text: String(modelData.above); color: Theme.accent; Layout.preferredWidth: 70; horizontalAlignment: Text.AlignRight }
                            CellText { text: modelData.for_secs + " s"; Layout.preferredWidth: 70; horizontalAlignment: Text.AlignRight }
                            Button {
                                flat: true
                                text: qsTr("Remove")
                                Layout.preferredWidth: 84
                                Accessible.name: qsTr("Remove rule %1").arg(modelData.id)
                                onClicked: page.saveRules((page.alertData.rules || []).filter(r => r.id !== modelData.id))
                            }
                        }
                    }
                }

                // Add-rule strip
                Rectangle {
                    Layout.fillWidth: true
                    Layout.topMargin: 6
                    implicitHeight: addRow.implicitHeight + 24
                    color: Theme.bg1
                    border.width: 1
                    border.color: Theme.line
                    radius: Theme.radius
                    RowLayout {
                        id: addRow
                        anchors.fill: parent
                        anchors.margins: 12
                        spacing: 10
                        HeadText { text: qsTr("New rule") }
                        ComboBox { id: metricBox; model: ["cpu", "memory", "disk", "temperature"]; Accessible.name: qsTr("Metric") }
                        CellText { text: qsTr("above") }
                        SpinBox { id: aboveBox; from: 1; to: 1000; value: 90; editable: true; Accessible.name: qsTr("Threshold") }
                        CellText { text: qsTr("for") }
                        SpinBox { id: forBox; from: 0; to: 86400; value: 30; editable: true; Accessible.name: qsTr("Duration in seconds") }
                        CellText { text: qsTr("s") }
                        Item { Layout.fillWidth: true }
                        Button {
                            text: qsTr("Add rule")
                            highlighted: true
                            onClicked: {
                                const rules = (page.alertData.rules || []).slice()
                                const id = metricBox.currentText + "-" + Date.now()
                                rules.push({ id: id, metric: metricBox.currentText, above: aboveBox.value, for_secs: forBox.value })
                                page.saveRules(rules)
                            }
                        }
                    }
                }
            }
        }
    }
}
