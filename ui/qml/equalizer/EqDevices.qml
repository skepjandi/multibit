import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Input and output device, mode, jitter prefill and playback volume: `eq.set_settings` values.
Card {
    id: card
    property var settings: ({})
    property var devices: ({})
    property bool connected: false
    property string settingsError
    signal patch(var values)

    title: qsTr("Devices")
    meta: devices.host || ""
    enabled: connected && settings.mode !== undefined

    function choices(list, selected) {
        const out = [{ id: "", name: qsTr("System default") }]
        for (const d of list || [])
            out.push({ id: d.id, name: d.name + (d.is_default ? qsTr("  (default)") : "") })
        if (selected && !out.some(c => c.id === selected))
            out.push({ id: selected, name: qsTr("%1  (not found)").arg(selected) })
        return out
    }
    readonly property var inputChoices: choices(devices.inputs, settings.input)
    readonly property var outputChoices: choices(devices.outputs, settings.output)

    MbRow {
        label: qsTr("Input"); hint: qsTr("Where the system audio arrives, usually a loopback device")
        ComboBox {
            Layout.preferredWidth: 300
            model: card.inputChoices.map(c => c.name)
            currentIndex: Math.max(0, card.inputChoices.findIndex(c => c.id === (card.settings.input || "")))
            Accessible.name: qsTr("Input device")
            onActivated: index => card.patch({ input: card.inputChoices[index].id === "" ? null : card.inputChoices[index].id })
        }
    }
    MbRow {
        label: qsTr("Output"); hint: qsTr("Where the processed audio plays")
        ComboBox {
            Layout.preferredWidth: 300
            model: card.outputChoices.map(c => c.name)
            currentIndex: Math.max(0, card.outputChoices.findIndex(c => c.id === (card.settings.output || "")))
            Accessible.name: qsTr("Output device")
            onActivated: index => card.patch({ output: card.outputChoices[index].id === "" ? null : card.outputChoices[index].id })
        }
    }
    MbRow {
        label: qsTr("Mode"); hint: qsTr("Playback runs the pre-mix and post-mix commands, capture the capture commands")
        ComboBox {
            model: [qsTr("Playback"), qsTr("Capture")]
            currentIndex: card.settings.mode === "capture" ? 1 : 0
            Accessible.name: qsTr("Mode")
            onActivated: index => card.patch({ mode: index === 1 ? "capture" : "playback" })
        }
    }
    MbRow {
        label: qsTr("Prefill"); hint: qsTr("Jitter buffer between the two device clocks; more is safer, less is quicker")
        SpinBox {
            id: prefill
            from: 5; to: 500; stepSize: 5; editable: true
            Accessible.name: qsTr("Prefill in milliseconds")
            Binding on value {
                when: !(prefill.activeFocus || (prefill.contentItem && prefill.contentItem.activeFocus))
                value: card.settings.prefill_ms || 20
                restoreMode: Binding.RestoreNone
            }
            onValueModified: card.patch({ prefill_ms: value })
        }
        Text { text: qsTr("ms"); font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint }
    }
    MbRow {
        last: true
        label: qsTr("Playback volume"); hint: qsTr("The loudness the system volume is set to; Loudness correction compensates for it")
        SpinBox {
            id: volume
            from: 0; to: 100; stepSize: 5; editable: true
            Accessible.name: qsTr("Playback volume in percent")
            Binding on value {
                when: !(volume.activeFocus || (volume.contentItem && volume.contentItem.activeFocus))
                value: Math.round(card.settings.volume_percent !== undefined ? card.settings.volume_percent : 100)
                restoreMode: Binding.RestoreNone
            }
            onValueModified: card.patch({ volume_percent: value })
        }
        Text { text: "%"; font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint }
    }
    ErrorNote { message: card.settingsError; Layout.fillWidth: true }
}
