import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MouseLogic.js" as L

// One per-app profile: disable switch, scroll overrides, extra remaps, base remaps removed here.
Card {
    id: card
    property var page
    property var app: ({})
    readonly property string bundleId: app.bundle_id
    readonly property var baseRemaps: page.settings.buttons || []

    function edit(fn) {
        const id = card.bundleId
        card.page.mutate(function (s) {
            const a = s.apps.find(x => x.bundle_id === id)
            if (a)
                fn(a)
            return s
        })
    }

    title: app.name !== "" ? app.name : app.bundle_id
    meta: app.name !== "" ? app.bundle_id : ""
    Layout.fillWidth: true

    MbRow {
        label: qsTr("Disable in this app")
        hint: qsTr("The mouse is left entirely alone while this app is in front.")
        MbSwitch {
            source: card.app.disabled === true
            Accessible.name: qsTr("Disable the mouse in this app")
            onPicked: function (on) { card.edit(function (a) { a.disabled = on }) }
        }
    }

    SectionLabel { text: qsTr("Scrolling") }
    MsAppScroll {
        labels: card.page.labels
        patch: card.app.scroll || ({})
        base: card.page.settings.scroll || ({})
        onEdit: function (fn) { card.edit(function (a) { a.scroll = a.scroll || {}; fn(a.scroll) }) }
    }

    SectionLabel { text: qsTr("Remaps for this app") }
    MsRemapList {
        remaps: card.app.buttons || []
        labels: card.page.labels
        emptyText: qsTr("No extra remaps. A remap here replaces the global one with the same button, modifiers and trigger.")
        onEditRequested: function (i) { editor.open(card.app.buttons[i], i) }
        onRemoveRequested: function (i) { card.edit(function (a) { a.buttons = L.without(a.buttons, i) }) }
    }
    Button {
        text: qsTr("Add remap")
        enabled: !editor.visible
        Accessible.name: qsTr("Add a remap for this app")
        onClicked: editor.open(null, -1)
    }
    MsRemapEditor {
        id: editor
        labels: card.page.labels
        catalog: card.page.catalog
        existing: card.app.buttons || []
        onSaved: function (remap, index) { card.edit(function (a) { a.buttons = L.upsert(a.buttons, remap, index) }) }
    }

    SectionLabel { text: qsTr("Global remaps active in this app") }
    Text {
        visible: card.baseRemaps.length === 0
        text: qsTr("There are no global remaps.")
        font.family: Theme.mono
        font.pixelSize: 12
        color: Theme.faint
    }
    Repeater {
        model: card.baseRemaps
        delegate: CheckBox {
            required property var modelData
            text: card.page.labels.remap(modelData)
            checked: !L.isRemoved(card.app, modelData)
            Layout.fillWidth: true
            Accessible.name: qsTr("Keep remap in this app: %1").arg(text)
            onToggled: {
                const remap = modelData
                const keep = checked
                card.edit(function (a) { L.setRemoved(a, remap, !keep) })
            }
        }
    }

    Button {
        text: qsTr("Delete profile")
        Layout.topMargin: 8
        Accessible.name: qsTr("Delete the profile for %1").arg(card.title)
        onClicked: {
            const id = card.bundleId
            card.page.mutate(function (s) { s.apps = s.apps.filter(x => x.bundle_id !== id); return s })
        }
    }

    component SectionLabel: Text {
        Layout.topMargin: 8
        font.family: Theme.mono
        font.pixelSize: 11
        font.weight: Font.Medium
        font.letterSpacing: 1.2
        font.capitalization: Font.AllUppercase
        color: Theme.dim
    }
}
