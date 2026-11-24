import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Per-app profiles: pick a running app to add one; each profile is an MsAppCard.
ColumnLayout {
    id: apps
    property var page
    property var running: []
    property string error: ""
    readonly property var profiles: page.settings.apps || []
    // Running apps that do not have a profile yet.
    readonly property var choices: running.filter(r => !profiles.some(p => p.bundle_id === r.bundle_id))
    spacing: 14
    Layout.fillWidth: true

    function refresh() {
        daemon.call("mouse.apps", {}, function (res, err) {
            apps.error = err
            if (err === "")
                apps.running = Array.from(res || [])
        })
    }
    Component.onCompleted: refresh()

    Card {
        title: qsTr("App profiles")
        meta: qsTr("%n profile(s)", "", apps.profiles.length)
        Layout.fillWidth: true

        Text {
            text: qsTr("Give an app its own scrolling, button remaps, or switch the mouse features off in it.")
            font.family: Theme.mono
            font.pixelSize: 11
            color: Theme.faint
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        RowLayout {
            spacing: 8
            ComboBox {
                id: picker
                model: apps.choices.map(r => r.name !== "" ? r.name + "  (" + r.bundle_id + ")" : r.bundle_id)
                displayText: apps.choices.length === 0 ? qsTr("No running apps to add") : currentText
                enabled: apps.choices.length > 0
                implicitWidth: 320
                Accessible.name: qsTr("Running app")
            }
            Button {
                text: qsTr("Refresh")
                Accessible.name: qsTr("Refresh the running apps")
                onClicked: apps.refresh()
            }
            Button {
                text: qsTr("Add profile")
                highlighted: true
                enabled: apps.choices.length > 0 && picker.currentIndex >= 0
                Accessible.name: qsTr("Add a profile for the selected app")
                onClicked: {
                    const chosen = apps.choices[picker.currentIndex]
                    apps.page.mutate(function (s) {
                        if (!s.apps.some(a => a.bundle_id === chosen.bundle_id))
                            s.apps.push({ bundle_id: chosen.bundle_id, name: chosen.name || "", disabled: false, scroll: {}, buttons: [], removed_buttons: [] })
                        return s
                    })
                }
            }
        }
        ErrorNote { Layout.fillWidth: true; message: apps.error }
    }

    Repeater {
        model: apps.profiles
        delegate: MsAppCard {
            required property var modelData
            page: apps.page
            app: modelData
        }
    }
}
