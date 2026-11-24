import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// Enable switch, live section state with toggles, and the permission panel.
GridLayout {
    id: ov
    property var page
    readonly property var status: page.status
    readonly property var perms: status.permissions || ({})
    readonly property bool hiddenOpen: L.get(status, "sections.hidden.expanded", false) === true
    readonly property bool alwaysOpen: L.get(status, "sections.always_hidden.expanded", false) === true
    readonly property bool alwaysOn: L.get(page.settings, "always_hidden_enabled", false) === true
    readonly property bool barOn: status.bar_visible === true
    Layout.fillWidth: true
    columns: page.wide ? 2 : 1
    columnSpacing: 14
    rowSpacing: 14

    // Section row: name, state badge, toggle button.
    component StateRow: MbRow {
        id: sr
        property bool on
        property string onText: qsTr("expanded")
        property string offText: qsTr("collapsed")
        property string buttonText: qsTr("Toggle")
        property bool buttonEnabled: true
        signal activated()
        Badge { text: sr.on ? sr.onText : sr.offText; tone: sr.on ? Theme.ok : Theme.dim }
        Button {
            text: sr.buttonText
            enabled: sr.buttonEnabled
            Accessible.name: sr.label + ": " + sr.buttonText
            onClicked: sr.activated()
        }
    }

    Card {
        title: qsTr("Overview")
        meta: ov.status.display
            ? qsTr("display %1  \u00b7  bar %2 px%3").arg(ov.status.display.id)
                .arg(ov.status.display.menu_bar_height).arg(ov.status.display.has_notch ? qsTr("  \u00b7  notch") : "")
            : ""
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.preferredWidth: 1

        MbRow {
            label: qsTr("Menu bar manager")
            hint: qsTr("Adds the divider items and applies the behavior below.")
            MbSwitch {
                source: L.get(ov.page.settings, "enabled", false) === true
                Accessible.name: qsTr("Enable menu bar manager")
                onPicked: function (on) { ov.page.change({ enabled: on }, true) }
            }
        }
        StateRow {
            label: qsTr("Hidden section")
            hint: qsTr("Items between the two divider icons.")
            on: ov.hiddenOpen
            buttonText: ov.hiddenOpen ? qsTr("Hide") : qsTr("Show")
            onActivated: ov.page.toggleSection("hidden")
        }
        StateRow {
            label: qsTr("Always-hidden section")
            hint: ov.alwaysOn ? qsTr("Items left of the second divider.") : qsTr("Turn this section on under Behavior first.")
            on: ov.alwaysOpen
            buttonEnabled: ov.alwaysOn
            buttonText: ov.alwaysOpen ? qsTr("Hide") : qsTr("Show")
            onActivated: ov.page.toggleSection("always_hidden")
        }
        StateRow {
            label: qsTr("Separate bar")
            hint: qsTr("Hidden items in a bar under the menu bar (for notch displays).")
            last: !ov.page.settingsError
            on: ov.barOn
            onText: qsTr("shown")
            offText: qsTr("closed")
            buttonText: ov.barOn ? qsTr("Close") : qsTr("Open")
            onActivated: ov.page.act("menubar.bar.toggle", {})
        }
        ErrorNote {
            Layout.fillWidth: true
            message: ov.page.settingsError
        }
    }

    Card {
        title: qsTr("Permissions")
        meta: qsTr("macOS Privacy & Security")
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.preferredWidth: 1

        component PermRow: MbRow {
            id: pr
            property string which
            property var granted
            signal request()
            ColumnLayout {
                spacing: 6
                Layout.alignment: Qt.AlignRight
                Badge {
                    Layout.alignment: Qt.AlignRight
                    text: pr.granted === true ? qsTr("granted") : pr.granted === false ? qsTr("missing") : qsTr("unknown")
                    tone: pr.granted === true ? Theme.ok : pr.granted === false ? Theme.warn : Theme.dim
                }
                Button {
                    Layout.alignment: Qt.AlignRight
                    visible: pr.granted !== true
                    text: qsTr("Request")
                    Accessible.name: qsTr("Request %1 permission").arg(pr.label)
                    onClicked: pr.request()
                }
            }
        }

        PermRow {
            label: qsTr("Accessibility")
            granted: ov.perms.accessibility
            hint: ov.perms.accessibility === false
                ? qsTr("Without it, moving and clicking items does not work. Hiding and showing do.")
                : qsTr("Needed to move and click items (synthesized mouse events).")
            onRequest: ov.page.requestPermission("accessibility")
        }
        PermRow {
            label: qsTr("Screen Recording")
            last: true
            granted: ov.perms.screen_recording
            hint: ov.perms.screen_recording === false
                ? qsTr("Without it, item names, images and title search are unavailable; the layout editor shows placeholders.")
                : qsTr("Needed for item images and window titles.")
            onRequest: ov.page.requestPermission("screen_recording")
        }
        Text {
            text: qsTr("macOS may ask for the helper (openwindow-menubar) rather than OpenWindow, and may need a restart of it after granting.")
            font.family: Theme.mono
            font.pixelSize: 11
            color: Theme.faint
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
    }
}
