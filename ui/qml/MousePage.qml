import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "mouse/MouseLogic.js" as L

// Mouse settings (smooth scrolling, button remaps, per-app profiles, pointer). Every edit goes
// through mutate(): the change shows at once, then a serialized queue reads the daemon's latest
// settings (mouse.get), applies the change and writes the full object back (mouse.set).
ScrollView {
    id: mousePage
    contentWidth: availableWidth
    clip: true

    property var settings: null           // what the controls show
    property var queue: []                // pending writes: functions(settings) or {method, params}
    property bool busy: false
    property string saveError: ""
    readonly property bool polling: mousePage.visible && daemon.connected
    readonly property var status: statusPoll.result || ({})
    readonly property var catalog: catalogPoll.result || ({})
    readonly property bool ready: settings !== null
    readonly property bool wide: availableWidth >= 980
    readonly property var labels: textLabels

    MsLabels { id: textLabels; catalog: mousePage.catalog }

    DaemonPoll { id: statusPoll; method: "mouse.status"; interval: 2000; active: mousePage.polling }
    DaemonPoll {
        id: settingsPoll
        method: "mouse.get"
        interval: 5000
        active: mousePage.polling
        onUpdated: if (!mousePage.busy && mousePage.queue.length === 0) mousePage.adopt(result)
    }
    // The catalog never changes: stop polling once it is loaded.
    DaemonPoll { id: catalogPoll; method: "mouse.catalog"; interval: 3000; active: mousePage.polling && !catalogPoll.loaded }

    // Replaces the shown settings only when they differ, so open editors survive a refresh.
    function adopt(value) {
        const next = L.clone(value)
        if (JSON.stringify(next) !== JSON.stringify(settings))
            settings = next
    }
    // Applies fn(copy) to the shown settings now and queues the same change for the daemon.
    function mutate(fn) {
        if (settings !== null)
            settings = fn(L.clone(settings))
        enqueue(fn)
    }
    // Calls a settings-returning method (mouse.enable, mouse.reset) in order with the writes.
    function act(method, params) {
        enqueue({ method: method, params: params || ({}) })
    }
    function enqueue(entry) {
        queue = queue.concat([entry])
        pump()
    }
    function finish(error) {
        busy = false
        if (error !== "") {
            saveError = error
            queue = []
            settingsPoll.refresh()
        } else {
            saveError = ""
            pump()
        }
        statusPoll.refresh()
    }
    function pump() {
        if (busy || queue.length === 0)
            return
        const entry = queue[0]
        queue = queue.slice(1)
        busy = true
        if (typeof entry === "function")
            daemon.call("mouse.get", {}, function (cur, err) {
                if (err !== "")
                    finish(err)
                else
                    save("mouse.set", entry(L.clone(cur)))
            })
        else
            save(entry.method, entry.params)
    }
    function save(method, params) {
        daemon.call(method, params, function (res, err) {
            if (err === "" && queue.length === 0 && res && res.settings)
                adopt(res.settings)
            finish(err)
        })
    }
    function reload() {
        settingsPoll.refresh()
        statusPoll.refresh()
    }

    readonly property bool permissionMissing: status.permission === false
    readonly property string statusText: !daemon.connected ? qsTr("the daemon is not running")
        : statusPoll.error !== "" ? statusPoll.error
        : !statusPoll.loaded ? qsTr("connecting\u2026")
        : status.error ? String(status.error)
        : status.running ? qsTr("running")
        : status.enabled ? qsTr("enabled but not running") : qsTr("off")
    readonly property string problem: statusPoll.error !== "" ? statusPoll.error
        : status.error ? String(status.error)
        : status.settings_error ? qsTr("Settings file problem: %1").arg(status.settings_error) : ""

    ColumnLayout {
        width: mousePage.availableWidth
        spacing: 0

        PageHeader {
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            title: qsTr("Mouse")
            subtitle: mousePage.statusText
            Badge {
                visible: statusPoll.loaded && statusPoll.error === ""
                text: mousePage.permissionMissing && mousePage.settings && mousePage.settings.enabled ? qsTr("needs permission")
                    : status.running ? qsTr("running") : qsTr("stopped")
                tone: mousePage.permissionMissing && mousePage.settings && mousePage.settings.enabled ? Theme.warn
                    : status.running ? Theme.ok : Theme.dim
            }
            Label { text: qsTr("Enable"); color: Theme.dim; font.family: Theme.mono; font.pixelSize: 12 }
            MbSwitch {
                enabled: mousePage.ready
                source: mousePage.settings ? mousePage.settings.enabled === true : false
                Accessible.name: qsTr("Enable mouse enhancements")
                onPicked: function (on) {
                    mousePage.settings = Object.assign({}, mousePage.settings, { enabled: on })
                    mousePage.act("mouse.enable", { enabled: on })
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 22
            Layout.bottomMargin: 28
            spacing: 14

            ErrorNote { Layout.fillWidth: true; message: mousePage.saveError }
            ErrorNote { Layout.fillWidth: true; message: mousePage.problem }
            ErrorNote {
                Layout.fillWidth: true
                message: mousePage.permissionMissing && mousePage.settings && mousePage.settings.enabled
                    ? qsTr("OpenWindow needs Accessibility access to read and change mouse input. Grant it in System Settings > Privacy & Security > Accessibility, then it starts by itself.")
                    : ""
            }
            MbNotice {
                visible: !mousePage.ready
                title: daemon.connected ? qsTr("Loading") : qsTr("Daemon offline")
                message: daemon.connected ? (settingsPoll.error !== "" ? settingsPoll.error : qsTr("Reading the mouse settings\u2026"))
                    : qsTr("The daemon is not running, so there are no mouse settings to show.")
                hint: daemon.connected ? "" : qsTr("Start openwindowd; this page connects by itself.")
            }

            // Created only once settings exist, so the cards never see null settings.
            Loader {
                active: mousePage.ready
                Layout.fillWidth: true
                sourceComponent: ColumnLayout {
                    spacing: 14

                    GridLayout {
                        Layout.fillWidth: true
                        columns: mousePage.wide ? 2 : 1
                        columnSpacing: 14
                        rowSpacing: 14
                        MsScroll { page: mousePage }
                        MsPointer { page: mousePage }
                    }
                    MsButtons { page: mousePage }
                    MsApps { page: mousePage }
                }
            }
        }
    }
}
