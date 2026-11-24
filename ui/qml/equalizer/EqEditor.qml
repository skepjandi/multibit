import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// Configuration editor: file selector and actions, list / raw views of the same document,
// save state and the daemon's diagnostics.
Card {
    id: card

    property var doc: null
    property var catalog: ({})
    property var deviceNames: []
    property var diagnostics: []
    signal useAsMain(string file)

    readonly property bool isMain: doc !== null && doc.file === doc.mainFile
    property var pendingAction: null

    title: qsTr("Configuration")
    meta: doc && doc.file !== "" ? doc.file : ""

    // Runs `action` now, or after the user agrees to drop unsaved edits.
    function guarded(action) {
        if (doc.dirty) {
            pendingAction = action
            discardDialog.open()
        } else {
            action()
        }
    }
    function syncFile() {
        fileBox.currentIndex = doc ? doc.files.findIndex(f => f.file === doc.file) : -1
    }
    Connections {
        target: card.doc
        function onFileChanged() { card.syncFile() }
        function onFilesInfoChanged() { card.syncFile() }
    }

    // ---- File row ---------------------------------------------------------------------------
    Flow {
        Layout.fillWidth: true
        spacing: 8

        ComboBox {
            id: fileBox
            width: 230
            model: card.doc ? card.doc.files.map(f => f.file + (f.file === card.doc.mainFile ? "  \u2605" : "")) : []
            Accessible.name: qsTr("Configuration file")
            onActivated: index => {
                const name = card.doc.files[index].file
                if (name === card.doc.file)
                    return
                card.guarded(() => card.doc.open(name))
                card.syncFile()
            }
        }
        Button { text: qsTr("New"); onClicked: card.guarded(() => { newName.text = ""; newDialog.open() }) }
        Button { text: qsTr("Import text"); onClicked: { importText.text = ""; importDialog.open() } }
        Button { text: qsTr("Delete"); enabled: card.doc !== null && !card.isMain; onClicked: deleteDialog.open() }
        Button {
            text: qsTr("Use as main")
            visible: card.doc !== null && !card.isMain && card.doc.file !== ""
            Accessible.name: qsTr("Make this file the active configuration")
            onClicked: card.useAsMain(card.doc.file)
        }
    }

    // ---- Save row ---------------------------------------------------------------------------
    RowLayout {
        Layout.fillWidth: true
        spacing: 10

        Button {
            text: qsTr("List")
            highlighted: card.doc !== null && card.doc.view === "list"
            enabled: card.doc !== null && !card.doc.busy
            onClicked: card.doc.setView("list")
        }
        Button {
            text: qsTr("Raw text")
            highlighted: card.doc !== null && card.doc.view === "raw"
            enabled: card.doc !== null && !card.doc.busy
            onClicked: card.doc.setView("raw")
        }
        Item { Layout.fillWidth: true }
        Badge {
            visible: card.doc !== null && card.doc.loaded
            text: card.doc && card.doc.saving ? qsTr("saving") : card.doc && card.doc.dirty ? qsTr("unsaved") : qsTr("saved")
            tone: card.doc && card.doc.dirty ? Theme.accent : Theme.ok
        }
        Switch {
            text: qsTr("Instant")
            checked: card.doc !== null && card.doc.instant
            Accessible.name: qsTr("Save and apply after every edit")
            ToolTip.visible: hovered
            ToolTip.delay: 500
            ToolTip.text: qsTr("Save and apply after every edit")
            onToggled: card.doc.instant = checked
        }
        Button {
            text: qsTr("Save")
            highlighted: true
            enabled: card.doc !== null && card.doc.dirty && !card.doc.saving
            Accessible.name: qsTr("Save and apply the configuration")
            onClicked: card.doc.save()
        }
    }

    ErrorNote { message: card.doc ? card.doc.error : ""; Layout.fillWidth: true }

    // ---- Views ------------------------------------------------------------------------------
    EqItemList {
        visible: card.doc !== null && card.doc.view === "list"
        Layout.fillWidth: true
        doc: card.doc
        catalog: card.catalog
        deviceNames: card.deviceNames
        diagnostics: card.diagnostics
    }
    EqRawEditor {
        visible: card.doc !== null && card.doc.view === "raw"
        Layout.fillWidth: true
        Layout.preferredHeight: 340
        doc: card.doc
        diagnostics: card.diagnostics
    }

    EqDiagnostics {
        Layout.fillWidth: true
        diagnostics: card.diagnostics
        file: card.doc ? card.doc.file : ""
    }

    // ---- Dialogs ----------------------------------------------------------------------------
    Dialog {
        id: discardDialog
        title: qsTr("Discard unsaved changes?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Discard | Dialog.Cancel
        Text {
            text: qsTr("The edits to %1 have not been saved.").arg(card.doc ? card.doc.file : "")
            font.family: Theme.sans; font.pixelSize: 13; color: Theme.text
        }
        onAccepted: { const action = card.pendingAction; card.pendingAction = null; if (action) action() }
        onRejected: { card.pendingAction = null; card.syncFile() }
    }
    Dialog {
        id: newDialog
        title: qsTr("New configuration file")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Ok | Dialog.Cancel
        TextField {
            id: newName
            width: 280
            placeholderText: qsTr("name.txt")
            Accessible.name: qsTr("File name")
            onAccepted: newDialog.accept()
        }
        onAccepted: card.doc.create(newName.text, err => { if (err !== "") card.doc.error = err })
        onOpened: newName.forceActiveFocus()
    }
    Dialog {
        id: importDialog
        title: qsTr("Import configuration text")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Ok | Dialog.Cancel
        ColumnLayout {
            spacing: 8
            Text {
                text: qsTr("Paste an Equalizer APO configuration. It replaces the contents of %1 until you save.").arg(card.doc ? card.doc.file : "")
                font.family: Theme.sans; font.pixelSize: 13; color: Theme.text
                wrapMode: Text.Wrap
                Layout.preferredWidth: 460
            }
            ScrollView {
                Layout.preferredWidth: 460
                Layout.preferredHeight: 240
                TextArea {
                    id: importText
                    wrapMode: TextEdit.NoWrap
                    placeholderText: qsTr("Preamp: -6 dB\nFilter: ON PK Fc 100 Hz Gain 3 dB Q 2")
                    Accessible.name: qsTr("Configuration text to import")
                }
            }
        }
        onAccepted: card.doc.importText(importText.text)
    }
    Dialog {
        id: deleteDialog
        title: qsTr("Delete file?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        Text {
            text: qsTr("\u201c%1\u201d is removed for good.").arg(card.doc ? card.doc.file : "")
            font.family: Theme.sans; font.pixelSize: 13; color: Theme.text
        }
        onAccepted: card.doc.remove(card.doc.file)
    }
}
