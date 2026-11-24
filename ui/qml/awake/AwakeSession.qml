import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "AwakeLogic.js" as L

// Session header: the state readout, quick-start buttons and the custom session forms.
Card {
    id: card
    property var status: ({})
    property var settings: ({})
    property var apps: []
    property var triggers: []
    property bool connected: false
    signal start(var spec)
    signal end()

    // Overrides ticked below ride along with every start button.
    function go(spec) {
        if (sessSleep.checked) spec.allow_display_sleep = true
        if (sessBattery.checked) spec.end_on_low_battery_pct = sessPct.value
        card.start(spec)
    }
    readonly property bool pickerOpen: appPicker.open

    readonly property bool active: status.active === true
    readonly property var manual: status.manual || null
    readonly property bool clock24: settings.clock_24h !== false
    readonly property var quick: settings.quick_durations_secs || []
    readonly property var tr: ({
        idle: qsTr("Not keeping awake"), active: qsTr("Awake"), trigger: qsTr("Held by trigger: %1").arg(L.triggerNames(status, triggers)),
        indefinite: qsTr("Awake indefinitely"), left: qsTr("Awake - %1 left"),
        forDuration: qsTr("for %1"), untilTime: qsTr("until %1"), whileApp: qsTr("while %1 runs"),
        whileDownload: qsTr("while downloading"),
        user: qsTr("ended by you"), expired: qsTr("time ran out"), app_exited: qsTr("the app quit"),
        download_finished: qsTr("the download finished"), low_battery: qsTr("low battery"), error: qsTr("an error")
    })
    readonly property string source: manual ? qsTr("Manual session %1").arg(L.specText(manual.spec, tr))
        : active ? qsTr("Held by trigger: %1").arg(L.triggerNames(status, triggers)) : ""
    readonly property string endsAt: manual && manual.ends_ms ? qsTr("ends at %1").arg(L.clockText(manual.ends_ms, clock24)) : ""

    title: qsTr("Session")
    meta: !connected ? qsTr("offline") : status.supported === false ? qsTr("unsupported") : ""

    RowLayout {
        Layout.fillWidth: true
        spacing: 24
        ColumnLayout {
            spacing: 4
            Text {
                text: !card.active ? qsTr("IDLE") : qsTr("AWAKE")
                font.family: Theme.mono
                font.pixelSize: 36
                font.weight: Font.DemiBold
                font.letterSpacing: 2
                color: card.active ? Theme.accent : Theme.faint
                Accessible.name: text
            }
            Text {
                visible: card.source !== ""
                text: card.source
                font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim
            }
        }
        ColumnLayout {
            visible: card.manual !== null && card.manual.remaining_secs !== null && card.settings.show_remaining !== false
            spacing: 2
            Text {
                text: card.manual && card.manual.remaining_secs !== null ? L.clock(card.manual.remaining_secs) : ""
                font.family: Theme.mono; font.pixelSize: 36; font.weight: Font.Medium; color: Theme.text
                Accessible.name: qsTr("Time remaining %1").arg(text)
            }
            Text { text: card.endsAt; font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim; visible: text !== "" }
        }
        Item { Layout.fillWidth: true }
        Badge { visible: card.status.display_awake === true; text: qsTr("display on"); tone: Theme.ok }
    }

    Text {
        visible: !!card.status.last_end && !card.active
        text: card.status.last_end ? qsTr("Last session: %1 at %2").arg(L.endReasonText(card.status.last_end.reason, card.tr))
            .arg(L.clockText(card.status.last_end.at_ms, card.clock24)) : ""
        font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint
    }
    ErrorNote { message: card.status.backend_error || card.status.settings_error || ""; Layout.fillWidth: true }

    Flow {
        Layout.fillWidth: true
        spacing: 8
        Repeater {
            model: card.quick
            delegate: Button {
                text: L.durationLabel(modelData)
                enabled: card.connected
                Accessible.name: qsTr("Keep awake for %1").arg(text)
                onClicked: card.go({ mode: "duration", seconds: modelData })
            }
        }
        Button {
            text: qsTr("Indefinitely")
            highlighted: true
            enabled: card.connected
            Accessible.name: qsTr("Keep awake indefinitely")
            onClicked: card.go({ mode: "indefinite" })
        }
        Button {
            text: qsTr("End")
            enabled: card.connected && card.manual !== null
            Accessible.name: qsTr("End the manual session")
            onClicked: card.end()
        }
    }

    // ---- custom sessions ------------------------------------------------------------------
    GridLayout {
        Layout.fillWidth: true
        Layout.topMargin: 8
        columns: 3
        columnSpacing: 10
        rowSpacing: 8

        Text { text: qsTr("DURATION"); font.family: Theme.mono; font.pixelSize: 11; font.letterSpacing: 1.2; color: Theme.dim }
        TextField {
            id: custom
            Layout.fillWidth: true
            placeholderText: qsTr("e.g. 45m, 2h, 1d")
            Accessible.name: qsTr("Custom duration")
            onAccepted: customStart.clicked()
        }
        Button {
            id: customStart
            text: qsTr("Start")
            enabled: card.connected && L.parseDuration(custom.text) > 0
            Accessible.name: qsTr("Start custom duration")
            onClicked: card.go({ mode: "duration", seconds: L.parseDuration(custom.text) })
        }

        Text { text: qsTr("UNTIL"); font.family: Theme.mono; font.pixelSize: 11; font.letterSpacing: 1.2; color: Theme.dim }
        TextField {
            id: until
            Layout.fillWidth: true
            placeholderText: qsTr("HH:MM (next occurrence)")
            inputMask: ""
            validator: RegularExpressionValidator { regularExpression: /^([01]?\d|2[0-3]):[0-5]\d$/ }
            Accessible.name: qsTr("Keep awake until a time of day")
            onAccepted: untilStart.clicked()
        }
        Button {
            id: untilStart
            text: qsTr("Start")
            enabled: card.connected && until.acceptableInput
            Accessible.name: qsTr("Start until time")
            onClicked: card.go({ mode: "until", local_time: until.text.length === 4 ? "0" + until.text : until.text })
        }

        Text { text: qsTr("WHILE APP"); font.family: Theme.mono; font.pixelSize: 11; font.letterSpacing: 1.2; color: Theme.dim }
        AwakePicker {
            id: appPicker
            Layout.fillWidth: true
            name: qsTr("App to keep awake for")
            placeholder: qsTr("App name")
            suggestions: card.apps
            onEdited: v => value = v
        }
        Button {
            text: qsTr("Start")
            enabled: card.connected && appPicker.value.trim() !== ""
            Accessible.name: qsTr("Start while the app runs")
            onClicked: card.go({ mode: "while_app", app: appPicker.value.trim() })
        }

        Text { text: qsTr("DOWNLOAD"); font.family: Theme.mono; font.pixelSize: 11; font.letterSpacing: 1.2; color: Theme.dim }
        TextField {
            id: dlDir
            Layout.fillWidth: true
            placeholderText: qsTr("Folder (default: Downloads)")
            Accessible.name: qsTr("Download folder to watch")
        }
        Button {
            text: qsTr("Start")
            enabled: card.connected
            Accessible.name: qsTr("Start while a download is in progress")
            onClicked: card.go(dlDir.text.trim() === "" ? { mode: "while_download" } : { mode: "while_download", dir: dlDir.text.trim() })
        }
    }

    // Per-session overrides apply to every start button above.
    RowLayout {
        Layout.fillWidth: true
        spacing: 16
        CheckBox { id: sessSleep; text: qsTr("Allow display sleep"); Accessible.name: text }
        CheckBox { id: sessBattery; text: qsTr("End on low battery"); Accessible.name: text }
        SpinBox { id: sessPct; from: 1; to: 99; value: 20; enabled: sessBattery.checked; editable: true; Accessible.name: qsTr("Low battery percent") }
        Item { Layout.fillWidth: true }
    }
}
