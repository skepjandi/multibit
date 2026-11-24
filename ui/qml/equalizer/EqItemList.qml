import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// The modular editor: one EqItemRow per configuration line. The Repeater counts rows instead of
// listing the item objects, so a keystroke (which replaces the items array) updates the open row
// in place instead of rebuilding it and dropping the cursor.
ColumnLayout {
    id: list

    property var doc: null
    property var catalog: ({})
    property var deviceNames: []
    property var diagnostics: []
    property EqLabels labels: EqLabels {}

    readonly property var items: doc ? doc.items : []
    readonly property var depths: L.depths(items)
    readonly property var byLine: L.diagnosticsByLine(diagnostics, doc ? doc.file : "")
    property int insertAt: 0
    spacing: 0

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: 1
        color: Theme.line
    }
    Repeater {
        model: list.items.length
        delegate: EqItemRow {
            required property int index
            Layout.fillWidth: true
            item: list.items[index]
            count: list.items.length
            depth: list.depths[index] || 0
            diag: list.byLine[index + 1] || null
            catalog: list.catalog
            deviceNames: list.deviceNames
            labels: list.labels
            onPatch: values => list.doc.update(index, values)
            onMove: delta => list.doc.move(index, delta)
            onRemove: list.doc.removeAt(index)
            onAddBelow: { list.insertAt = index + 1; addMenu.popup() }
        }
    }
    Text {
        visible: list.items.length === 0
        Layout.fillWidth: true
        Layout.topMargin: 14
        Layout.bottomMargin: 14
        horizontalAlignment: Text.AlignHCenter
        text: qsTr("This file is empty. Add a line to start.")
        font.family: Theme.mono
        font.pixelSize: 12
        color: Theme.faint
    }
    RowLayout {
        Layout.topMargin: 10
        Button {
            text: qsTr("Add line")
            Accessible.name: qsTr("Add a line at the end")
            onClicked: { list.insertAt = list.items.length; addMenu.popup() }
        }
    }

    EqAddMenu {
        id: addMenu
        labels: list.labels
        onPicked: kind => list.doc.insert(list.insertAt, kind)
    }
}
