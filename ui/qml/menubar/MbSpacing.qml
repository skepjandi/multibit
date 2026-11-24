import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// Menu bar item spacing. Applying writes macOS preferences and restarts running apps.
Card {
    id: card
    property var page
    readonly property var s: page.settings
    property var result: null
    property string error: ""
    property bool busy: false

    title: qsTr("Spacing")
    meta: L.get(s, "spacing.enabled", false) === true ? qsTr("custom") : qsTr("system default")
    Layout.fillWidth: true
    Layout.fillHeight: true
    Layout.preferredWidth: 2

    function run(method, params) {
        busy = true
        error = ""
        page.flushNow(function () {
            Api.call(method, params, function (res, err) {
                card.busy = false
                card.error = err
                card.result = err === "" ? res : null
            })
        })
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: warn.implicitHeight + 20
        color: Qt.alpha(Theme.warn, 0.1)
        border.width: 1
        border.color: Qt.alpha(Theme.warn, 0.5)
        radius: Theme.radius
        Text {
            id: warn
            anchors.fill: parent
            anchors.margins: 10
            text: qsTr("Applying changes a global macOS setting and restarts every running app that has a menu bar item, so they pick it up. Unsaved work in those apps can be lost: save first.")
            font.family: Theme.mono
            font.pixelSize: 11
            color: Theme.warn
            wrapMode: Text.Wrap
        }
    }

    MbRow {
        label: qsTr("Custom spacing")
        hint: qsTr("Settings are stored; nothing changes until you apply.")
        MbSwitch {
            source: L.get(card.s, "spacing.enabled", false) === true
            Accessible.name: qsTr("Enable custom spacing")
            onPicked: function (v) { card.page.change({ spacing: { enabled: v } }, true) }
        }
    }
    MbRow {
        label: qsTr("Spacing")
        hint: qsTr("Gap between items.")
        MbSlider {
            Layout.preferredWidth: 180
            from: 0; to: 16
            enabled: L.get(card.s, "spacing.enabled", false) === true
            source: L.get(card.s, "spacing.spacing", 6)
            name: qsTr("Item spacing")
            onPicked: function (v) { card.page.change({ spacing: { spacing: v } }) }
        }
    }
    MbRow {
        label: qsTr("Padding")
        hint: qsTr("Space inside each item.")
        last: true
        MbSlider {
            Layout.preferredWidth: 180
            from: 0; to: 16
            enabled: L.get(card.s, "spacing.enabled", false) === true
            source: L.get(card.s, "spacing.padding", 6)
            name: qsTr("Item padding")
            onPicked: function (v) { card.page.change({ spacing: { padding: v } }) }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 8
        Button {
            text: qsTr("Apply and restart apps")
            enabled: !card.busy && L.get(card.s, "spacing.enabled", false) === true
            Accessible.name: qsTr("Apply spacing and restart apps")
            onClicked: confirm.open()
        }
        Button {
            text: qsTr("Reset to default")
            enabled: !card.busy
            Accessible.name: qsTr("Reset spacing")
            onClicked: card.run("menubar.spacing.reset", {})
        }
        Text {
            visible: card.busy
            text: qsTr("working\u2026")
            font.family: Theme.mono
            font.pixelSize: 12
            color: Theme.accent
        }
    }
    ErrorNote { Layout.fillWidth: true; message: card.error }
    ColumnLayout {
        visible: card.result !== null
        Layout.fillWidth: true
        spacing: 6
        Text {
            text: card.result && card.result.restarted && card.result.restarted.length > 0
                ? qsTr("Restarted %1 app(s):").arg(card.result.restarted.length)
                : qsTr("Applied; no running apps needed a restart.")
            font.family: Theme.mono
            font.pixelSize: 12
            color: Theme.ok
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        Flow {
            Layout.fillWidth: true
            spacing: 6
            Repeater {
                model: card.result && card.result.restarted ? card.result.restarted : []
                delegate: Badge { required property string modelData; text: modelData; tone: Theme.dim }
            }
        }
    }

    Dialog {
        id: confirm
        title: qsTr("Restart apps?")
        modal: true
        anchors.centerIn: Overlay.overlay
        width: 420
        standardButtons: Dialog.Ok | Dialog.Cancel
        onAccepted: card.run("menubar.spacing.apply",
                             { spacing: L.get(card.s, "spacing.spacing", 6), padding: L.get(card.s, "spacing.padding", 6) })
        Text {
            width: parent.width
            text: qsTr("Apps with menu bar items will quit and relaunch to apply spacing %1 / padding %2.")
                .arg(L.get(card.s, "spacing.spacing", 6)).arg(L.get(card.s, "spacing.padding", 6))
            wrapMode: Text.Wrap
            font.family: Theme.sans
            font.pixelSize: 13
            color: Theme.text
        }
    }
}
