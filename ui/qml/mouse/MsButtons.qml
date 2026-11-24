import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MouseLogic.js" as L

// Base button remaps plus the editor, and "Restore defaults" for the whole page.
Card {
    id: card
    property var page
    readonly property var remaps: page.settings.buttons || []

    title: qsTr("Buttons")
    meta: qsTr("%n remap(s)", "", remaps.length)
    Layout.fillWidth: true

    Text {
        text: qsTr("Remap any button by click, double click, triple click, hold or drag, optionally with keyboard modifiers held.")
        font.family: Theme.mono
        font.pixelSize: 11
        color: Theme.faint
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }
    MsRemapList {
        remaps: card.remaps
        labels: card.page.labels
        onEditRequested: function (i) { editor.open(card.remaps[i], i) }
        onRemoveRequested: function (i) {
            card.page.mutate(function (s) { s.buttons = L.without(s.buttons, i); return s })
        }
    }
    RowLayout {
        spacing: 8
        Button {
            text: qsTr("Add remap")
            highlighted: !editor.visible
            enabled: !editor.visible
            Accessible.name: qsTr("Add a button remap")
            onClicked: editor.open(null, -1)
        }
        Button {
            text: qsTr("Restore defaults")
            Accessible.name: qsTr("Restore all mouse settings to defaults")
            onClicked: resetDialog.open()
        }
    }
    MsRemapEditor {
        id: editor
        labels: card.page.labels
        catalog: card.page.catalog
        existing: card.remaps
        onSaved: function (remap, index) {
            card.page.mutate(function (s) { s.buttons = L.upsert(s.buttons, remap, index); return s })
        }
    }

    Dialog {
        id: resetDialog
        title: qsTr("Restore default mouse settings?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        Text {
            text: qsTr("Scrolling, pointer, button remaps and app profiles go back to their defaults. The Enable switch keeps its state.")
            font.family: Theme.sans
            font.pixelSize: 13
            color: Theme.text
            wrapMode: Text.Wrap
            width: 360
        }
        onAccepted: card.page.act("mouse.reset")
    }
}
