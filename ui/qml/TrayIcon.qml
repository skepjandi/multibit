import QtQuick
import OWStyle
import "awake/AwakeLogic.js" as L

// Glue between the C++ tray (context property `tray`) and the window / daemon.
Item {
    id: glue
    property var window
    property bool tilingEnabled: false

    onTilingEnabledChanged: tray.tilingEnabled = tilingEnabled

    // Awake status and settings feed the tray's "Keep awake" submenu, tooltip and icon.
    DaemonPoll { id: awakeStatus; method: "awake.status"; interval: 2000; active: daemon.connected && tray.available }
    DaemonPoll { id: awakeSettings; method: "awake.settings.get"; interval: 2000; active: daemon.connected && tray.available }

    DaemonPoll {
        id: awakeTriggers; method: "awake.triggers.list"; interval: 2000
        active: daemon.connected && tray.available && glue.awakeOn && !glue.awakeManual
    }

    readonly property var awakeState: daemon.connected && awakeStatus.result ? awakeStatus.result : ({})
    readonly property var awakePrefs: daemon.connected && awakeSettings.result ? awakeSettings.result : ({})
    readonly property bool awakeOn: awakeState.active === true
    readonly property bool awakeManual: awakeOn && !!awakeState.manual
    readonly property var tr: ({
        idle: qsTr("Not keeping awake"), active: qsTr("Awake"), trigger: qsTr("Held by trigger: %1").arg(L.triggerNames(awakeState, awakeTriggers.result)),
        indefinite: qsTr("Awake indefinitely"), left: qsTr("Awake - %1 left")
    })
    readonly property string awakeLine: {
        const line = L.statusLine(awakeState, awakePrefs, tr)
        const m = awakeState.manual
        // The end time follows the remaining time so the clock_24h preference has an effect.
        return awakeOn && m && m.ends_ms && awakePrefs.show_remaining !== false
            ? qsTr("%1 (until %2)").arg(line).arg(L.clockText(m.ends_ms, awakePrefs.clock_24h !== false)) : line
    }

    onAwakeOnChanged: tray.awakeActive = awakeOn
    onAwakeManualChanged: tray.awakeManual = awakeManual
    onAwakeLineChanged: tray.awakeText = awakeLine
    readonly property var quick: awakePrefs.quick_durations_secs || []
    onQuickChanged: tray.quickDurations = quick
    readonly property string iconPath: (awakeOn ? awakePrefs.icon_active : awakePrefs.icon_idle) || ""
    onIconPathChanged: tray.iconPath = iconPath

    Connections {
        target: tray
        function onToggleTilingRequested() { Api.call("tiling.enable", { enabled: !glue.tilingEnabled }) }
        function onShowRequested() { glue.window.show(); glue.window.raise(); glue.window.requestActivate() }
        function onQuitRequested() { lifecycle.quit() }
        function onStartAwakeRequested(seconds) {
            Api.call("awake.start", seconds > 0 ? { mode: "duration", seconds: seconds } : { mode: "indefinite" },
                     () => awakeStatus.refresh())
        }
        function onEndAwakeRequested() { Api.call("awake.end", {}, () => awakeStatus.refresh()) }
    }
}
