import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Every Settings key from docs/wiki/awake.md. Each control sends a partial patch; the page
// replaces its settings with the daemon's answer, so a rejected value snaps back.
Card {
    id: card
    property var settings: ({})
    property var status: ({})
    property var volumes: []          // [{ name, path }] from awake.environment
    property bool connected: false
    signal patch(var patch)

    readonly property var drive: settings.drive_alive || ({})
    readonly property var selected: drive.volumes || []
    readonly property var closed: status.closed_display || ({})
    readonly property var driveStatus: status.drive_alive || ({})
    // Mounted volumes plus anything selected that is not mounted right now.
    readonly property var volumeChoices: {
        const paths = card.volumes.map(v => v.path)
        const extra = card.selected.filter(p => paths.indexOf(p) < 0).map(p => ({ name: p, path: p }))
        return card.volumes.concat(extra)
    }

    title: qsTr("Settings")
    enabled: connected && settings.quick_durations_secs !== undefined

    MbRow {
        label: qsTr("Allow display sleep"); hint: qsTr("Only the system is kept awake")
        Switch { checked: card.settings.allow_display_sleep === true; Accessible.name: qsTr("Allow display sleep"); onToggled: card.patch({ allow_display_sleep: checked }) }
    }
    MbRow {
        label: qsTr("Start the screen saver"); hint: qsTr("After this much idle time while awake")
        AwakeOptionalSpin {
            value: card.settings.screensaver_after_mins; from: 1; to: 240; fallback: 10; suffix: qsTr("min")
            name: qsTr("Screen saver after idle"); onChanged: v => card.patch({ screensaver_after_mins: v })
        }
    }
    MbRow {
        label: qsTr("End on low battery"); hint: qsTr("While discharging at or below this level")
        AwakeOptionalSpin {
            value: card.settings.end_on_low_battery_pct; from: 1; to: 99; fallback: 20; suffix: "%"
            name: qsTr("End on low battery"); onChanged: v => card.patch({ end_on_low_battery_pct: v })
        }
    }
    MbRow {
        label: qsTr("Start on launch"); hint: qsTr("Start the default session when the daemon starts")
        Switch { checked: card.settings.start_on_launch === true; Accessible.name: qsTr("Start on launch"); onToggled: card.patch({ start_on_launch: checked }) }
    }
    MbRow {
        label: qsTr("Closed-display mode"); hint: qsTr("Keep running with the lid closed")
        Switch { checked: card.settings.closed_display === true; Accessible.name: qsTr("Closed-display mode"); onToggled: card.patch({ closed_display: checked }) }
    }
    ErrorNote { message: card.closed.error || ""; Layout.fillWidth: true }

    MbRow {
        label: qsTr("Keep drives alive"); hint: qsTr("Touch a hidden file on the chosen volumes so they do not spin down")
        Switch { checked: card.drive.enabled === true; Accessible.name: qsTr("Keep drives alive"); onToggled: card.patch({ drive_alive: { enabled: checked } }) }
    }
    MbRow {
        label: qsTr("Drive interval")
        SpinBox {
            id: interval
            from: 5; to: 3600; editable: true; stepSize: 5
            Accessible.name: qsTr("Drive keep-alive interval in seconds")
            Binding on value {
                when: !(interval.activeFocus || (interval.contentItem && interval.contentItem.activeFocus))
                value: card.drive.interval_secs || 60
                restoreMode: Binding.RestoreNone
            }
            onValueModified: card.patch({ drive_alive: { interval_secs: value } })
        }
        Text { text: qsTr("s"); font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint }
    }
    ColumnLayout {
        Layout.fillWidth: true
        spacing: 2
        Text {
            visible: card.volumeChoices.length === 0
            text: qsTr("No volumes reported")
            font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint
        }
        Repeater {
            model: card.volumeChoices
            delegate: CheckBox {
                text: modelData.name + (modelData.name !== modelData.path ? "  (" + modelData.path + ")" : "")
                checked: card.selected.indexOf(modelData.path) >= 0
                Accessible.name: qsTr("Keep %1 alive").arg(modelData.name)
                onToggled: card.patch({ drive_alive: { volumes: checked
                    ? card.selected.concat([modelData.path]) : card.selected.filter(p => p !== modelData.path) } })
            }
        }
        ErrorNote { message: card.driveStatus.error || ""; Layout.fillWidth: true }
    }

    MbRow {
        label: qsTr("Quick durations"); hint: qsTr("Buttons on the session card and in the tray menu")
        Item { Layout.preferredWidth: 1 }
    }
    AwakeDurations {
        Layout.fillWidth: true
        durations: card.settings.quick_durations_secs || []
        onChanged: list => card.patch({ quick_durations_secs: list })
    }

    MbRow {
        label: qsTr("Show remaining time"); hint: qsTr("In the tray menu and on this page")
        Switch { checked: card.settings.show_remaining !== false; Accessible.name: qsTr("Show remaining time"); onToggled: card.patch({ show_remaining: checked }) }
    }
    MbRow {
        label: qsTr("24-hour clock"); hint: qsTr("For the end time of a session")
        Switch { checked: card.settings.clock_24h !== false; Accessible.name: qsTr("24-hour clock"); onToggled: card.patch({ clock_24h: checked }) }
    }

    MbRow {
        label: qsTr("Tray icon, idle"); hint: qsTr("PNG path; empty uses the bundled icon")
        TextField {
            id: idleIcon
            Layout.preferredWidth: 260
            placeholderText: qsTr("/path/to/idle.png")
            Accessible.name: qsTr("Idle tray icon path")
            Binding on text { when: !idleIcon.activeFocus; value: card.settings.icon_idle || ""; restoreMode: Binding.RestoreNone }
            onEditingFinished: if (text !== (card.settings.icon_idle || "")) card.patch({ icon_idle: text.trim() === "" ? null : text.trim() })
        }
    }
    MbRow {
        last: true
        label: qsTr("Tray icon, awake"); hint: qsTr("PNG path shown while keeping awake")
        TextField {
            id: activeIcon
            Layout.preferredWidth: 260
            placeholderText: qsTr("/path/to/awake.png")
            Accessible.name: qsTr("Active tray icon path")
            Binding on text { when: !activeIcon.activeFocus; value: card.settings.icon_active || ""; restoreMode: Binding.RestoreNone }
            onEditingFinished: if (text !== (card.settings.icon_active || "")) card.patch({ icon_active: text.trim() === "" ? null : text.trim() })
        }
    }
}
