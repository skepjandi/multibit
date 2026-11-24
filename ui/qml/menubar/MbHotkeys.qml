import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Native search panel launcher and copy-paste hotkey bindings for config.toml.
Card {
    id: card
    property var page
    property string copied: ""

    readonly property var samples: [
        { label: qsTr("Toggle hidden section"), line: "\"alt+shift+m\" = { method = \"menubar.toggle\", params = { section = \"hidden\" } }" },
        { label: qsTr("Toggle always-hidden section"), line: "\"alt+shift+a\" = { method = \"menubar.toggle\", params = { section = \"always_hidden\" } }" },
        { label: qsTr("Search menu bar items"), line: "\"alt+shift+space\" = { method = \"menubar.search.show\" }" },
        { label: qsTr("Toggle the separate bar"), line: "\"alt+shift+b\" = { method = \"menubar.bar.toggle\" }" },
        { label: qsTr("Toggle divider icons"), line: "\"alt+shift+i\" = { method = \"menubar.divider_icons.toggle\" }" },
        { label: qsTr("Toggle application menus"), line: "\"alt+shift+n\" = { method = \"menubar.app_menus.toggle\" }" }
    ]
    function copy(text, key) {
        clip.text = text
        clip.selectAll()
        clip.copy()
        copied = key
        copiedTimer.restart()
    }

    title: qsTr("Search and hotkeys")
    meta: qsTr("config.toml")
    Layout.fillWidth: true

    TextEdit { id: clip; visible: false }
    Timer { id: copiedTimer; interval: 1800; onTriggered: card.copied = "" }

    RowLayout {
        Layout.fillWidth: true
        spacing: 12
        Text {
            text: qsTr("The search panel lists every item, including hidden ones, and clicks the one you pick.")
            font.family: Theme.sans
            font.pixelSize: 13
            color: Theme.dim
            wrapMode: Text.Wrap
            Layout.fillWidth: true
            Layout.preferredWidth: 1
        }
        Button {
            text: qsTr("Open search")
            Accessible.name: qsTr("Open the search panel")
            onClicked: card.page.act("menubar.search.show", {})
        }
        Button {
            text: qsTr("Close search")
            Accessible.name: qsTr("Close the search panel")
            onClicked: card.page.act("menubar.search.hide", {})
        }
    }

    Text {
        text: qsTr("Bind any menubar method to a key under [hotkeys] in config.toml; none are bound by default. Pick chords that are free on your system.")
        font.family: Theme.mono
        font.pixelSize: 11
        color: Theme.faint
        wrapMode: Text.Wrap
        Layout.fillWidth: true
        Layout.topMargin: 6
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: lines.implicitHeight + 20
        color: Theme.bg0
        border.width: 1
        border.color: Theme.line
        radius: Theme.radius
        ColumnLayout {
            id: lines
            anchors.fill: parent
            anchors.margins: 10
            spacing: 6
            Text {
                text: "[hotkeys]"
                font.family: Theme.mono
                font.pixelSize: 12
                color: Theme.accent
                Layout.fillWidth: true
            }
            Repeater {
                model: card.samples
                delegate: RowLayout {
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: 10
                    Text {
                        text: modelData.line
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: Theme.text
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        Accessible.name: modelData.label + ": " + modelData.line
                    }
                    Button {
                        flat: true
                        text: card.copied === modelData.line ? qsTr("Copied") : qsTr("Copy")
                        Accessible.name: qsTr("Copy hotkey binding: %1").arg(modelData.label)
                        onClicked: card.copy(modelData.line, modelData.line)
                    }
                }
            }
        }
    }
}
