import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "equalizer/EqualizerLogic.js" as L

// System-wide equalizer (Equalizer APO feature set): `eq.*`. The daemon owns the audio session and
// the configuration files; this page polls status and devices while visible and edits one
// configuration file through EqDocument (list or raw view, saved with eq.config_write).
ScrollView {
    id: page
    contentWidth: availableWidth
    clip: true

    readonly property var status: statusPoll.result || ({})
    readonly property var devices: devicesPoll.result || ({})
    readonly property var catalog: catalogPoll.result || ({})
    readonly property bool online: daemon.connected
    readonly property bool wide: availableWidth >= 1000
    readonly property string eqState: status.error ? "error" : status.running ? "running" : "stopped"
    property string enableError: ""
    readonly property var deviceNames: (devices.outputs || []).map(d => d.name)

    DaemonPoll { id: statusPoll; method: "eq.status"; interval: 1000; active: page.visible }
    DaemonPoll { id: devicesPoll; method: "eq.devices"; interval: 5000; active: page.visible }
    // The catalog never changes: stop polling once it is loaded.
    DaemonPoll { id: catalogPoll; method: "eq.catalog"; interval: 3000; active: page.visible && !catalogPoll.loaded }

    EqDocument {
        id: eqDoc
        connected: page.online
        onSaved: statusPoll.refresh()
    }

    onOnlineChanged: if (online) eqDoc.refreshFiles()
    onVisibleChanged: if (visible && online && !eqDoc.dirty) eqDoc.refreshFiles()
    Component.onCompleted: if (online) eqDoc.refreshFiles()

    function setEnabled(enabled) {
        enableError = ""
        Api.call("eq.enable", { enabled: enabled }, function (res, err) {
            if (err === "")
                statusPoll.result = res
            else
                page.enableError = err
            statusPoll.refresh()
        })
    }
    function patchSettings(values, done) {
        Api.call("eq.set_settings", values, function (res, err) {
            if (err === "")
                statusPoll.result = res
            statusPoll.refresh()
            if (done) done(err)
        })
    }

    ColumnLayout {
        width: page.availableWidth
        spacing: 0

        PageHeader {
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            title: qsTr("Equalizer")
            subtitle: !page.online ? qsTr("the daemon is not running")
                : page.status.running ? L.formatLine(page.status.format)
                : page.status.enabled ? qsTr("enabled, waiting for the audio devices")
                : qsTr("system-wide, Equalizer APO configuration")
            Badge {
                text: page.eqState === "error" ? qsTr("error") : page.eqState === "running" ? qsTr("running") : qsTr("stopped")
                tone: page.eqState === "error" ? Theme.bad : page.eqState === "running" ? Theme.ok : Theme.faint
            }
            Switch {
                id: power
                text: qsTr("Equalizer")
                enabled: page.online && page.status.settings !== undefined
                checked: page.status.enabled === true
                Accessible.name: qsTr("Turn the system-wide equalizer on or off")
                onToggled: {
                    const want = checked
                    // Show the daemon's state again at once; the answer decides.
                    checked = Qt.binding(() => page.status.enabled === true)
                    page.setEnabled(want)
                }
            }
        }

        GridLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 22
            Layout.bottomMargin: 28
            columns: page.wide ? 2 : 1
            columnSpacing: 14
            rowSpacing: 14

            EqStatus {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.alignment: Qt.AlignTop
                Layout.preferredWidth: 1
                status: page.status
                catalog: page.catalog
                enableError: page.enableError
            }
            EqDevices {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.alignment: Qt.AlignTop
                Layout.preferredWidth: 1
                settings: page.status.settings || ({})
                settingsError: page.status.settings_error || ""
                devices: page.devices
                connected: page.online
                onPatch: values => page.patchSettings(values)
            }
            EqEditor {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                Layout.columnSpan: page.wide ? 2 : 1
                doc: eqDoc
                catalog: page.catalog
                deviceNames: page.deviceNames
                diagnostics: analysis.answeredRevision === eqDoc.revision ? analysis.diagnostics : eqDoc.diagnostics
                enabled: page.online
                onUseAsMain: file => page.patchSettings({ config_file: file }, () => eqDoc.refreshFiles())
            }
            EqAnalysis {
                id: analysis
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                Layout.columnSpan: page.wide ? 2 : 1
                doc: eqDoc
                active: page.visible && page.online
            }
        }
    }
}
