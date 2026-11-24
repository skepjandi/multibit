import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "awake/AwakeLogic.js" as L

// Keep-awake page: `awake.*`. State lives in the daemon; this page polls it while visible
// (status 1 s, triggers 2 s, settings 5 s, environment only while a picker can use it) and
// replaces its copies with whatever the daemon answers.
ScrollView {
    id: page
    contentWidth: availableWidth
    clip: true

    readonly property var status: statusPoll.result || ({})
    readonly property var settings: settingsPoll.result || ({})
    readonly property var triggers: triggersPoll.result || []
    readonly property var environment: envPoll.result || ({})
    readonly property bool wide: availableWidth >= 1000
    // Pickers are fed by awake.environment, which shells out on some OSes: load it once, then
    // refresh only while something that shows it is open.
    readonly property bool envWanted: !envPoll.loaded || triggerDialog.visible || session.pickerOpen
        || (page.settings.drive_alive || ({})).enabled === true

    DaemonPoll { id: statusPoll; method: "awake.status"; interval: 1000; active: page.visible }
    DaemonPoll { id: triggersPoll; method: "awake.triggers.list"; interval: 2000; active: page.visible }
    DaemonPoll { id: settingsPoll; method: "awake.settings.get"; interval: 5000; active: page.visible }
    DaemonPoll { id: envPoll; method: "awake.environment"; interval: 5000; active: page.visible && page.envWanted }

    function refreshAll() { statusPoll.refresh(); triggersPoll.refresh(); settingsPoll.refresh() }
    function act(method, params) { Api.call(method, params, () => page.refreshAll()) }
    function patch(values) {
        Api.call("awake.settings.set", values, (res, err) => {
            if (err === "") settingsPoll.result = res
            settingsPoll.refresh()
            statusPoll.refresh()
        })
    }

    ColumnLayout {
        width: page.availableWidth
        spacing: 0

        PageHeader {
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            title: qsTr("Keep Awake")
            subtitle: !daemon.connected ? qsTr("the daemon is not running")
                : page.status.supported === false ? qsTr("not supported on this machine")
                : page.status.active ? L.statusLine(page.status, page.settings, session.tr) : session.tr.idle
            Button {
                text: page.status.manual ? qsTr("End session") : qsTr("Keep awake")
                enabled: daemon.connected
                Accessible.name: page.status.manual ? qsTr("End the manual session") : qsTr("Toggle keep awake")
                onClicked: page.act("awake.toggle", { mode: "indefinite" })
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

            AwakeSession {
                id: session
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                Layout.columnSpan: page.wide ? 2 : 1
                status: page.status
                settings: page.settings
                connected: daemon.connected
                triggers: page.triggers
                apps: L.sortedUnique(page.environment.apps || [])
                onStart: spec => page.act("awake.start", spec)
                onEnd: page.act("awake.end", {})
            }
            AwakeTriggers {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.alignment: Qt.AlignTop
                Layout.preferredWidth: 1
                triggers: page.triggers
                error: triggersPoll.error
                loaded: triggersPoll.loaded
                connected: daemon.connected
                onAdd: triggerDialog.openNew()
                onEdit: t => triggerDialog.openEdit(t)
                onToggle: (t, enabled) => page.act("awake.triggers.update", { id: t.id, enabled: enabled })
                onRemove: t => { deleteDialog.target = t; deleteDialog.open() }
            }
            AwakeSettings {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                Layout.preferredWidth: 1
                settings: page.settings
                status: page.status
                volumes: page.environment.volumes || []
                connected: daemon.connected
                onPatch: values => page.patch(values)
            }
        }
    }

    AwakeTriggerDialog {
        id: triggerDialog
        environment: page.environment
        onSaved: triggersPoll.refresh()
    }

    Dialog {
        id: deleteDialog
        property var target: null
        title: qsTr("Delete trigger?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        Text {
            text: deleteDialog.target ? qsTr("\u201c%1\u201d is removed for good.").arg(deleteDialog.target.name) : ""
            font.family: Theme.sans; font.pixelSize: 13; color: Theme.text
        }
        onAccepted: page.act("awake.triggers.remove", { id: target.id })
    }
}
