import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// VSTPlugin: library path, thread flag, named parameters; the saved plugin state is read-only.
ColumnLayout {
    id: fields
    property var item: ({})
    signal patch(var values)
    readonly property var params: item.params || []
    spacing: 6

    RowLayout {
        Layout.fillWidth: true
        spacing: 10
        EqTextField {
            Layout.fillWidth: true
            label: qsTr("Library")
            value: fields.item.library || ""
            placeholder: qsTr("/path/to/Plugin.vst3")
            onEdited: text => fields.patch({ library: text })
        }
        CheckBox {
            text: qsTr("Thread")
            checked: fields.item.thread === true
            Accessible.name: qsTr("Run the plugin on its own thread")
            onToggled: fields.patch({ thread: checked })
        }
    }
    Text {
        visible: !!fields.item.chunk
        text: qsTr("Saved plugin state: %1 bytes (kept as is)").arg(L.chunkSize(fields.item.chunk))
        font.family: Theme.mono
        font.pixelSize: 11
        color: Theme.faint
    }
    Repeater {
        model: fields.params.length
        delegate: RowLayout {
            id: paramRow
            required property int index
            readonly property var param: fields.params[index] || ["", 0]
            Layout.fillWidth: true
            spacing: 8
            EqTextField {
                Layout.fillWidth: true
                label: qsTr("Param")
                value: paramRow.param[0]
                onEdited: text => fields.patch({ params: L.setParam(fields.params, paramRow.index, { name: text }) })
            }
            EqNumField {
                value: paramRow.param[1]
                onEdited: v => fields.patch({ params: L.setParam(fields.params, paramRow.index, { value: v }) })
            }
            ToolButton {
                text: "\u00d7"
                Accessible.name: qsTr("Remove parameter")
                onClicked: fields.patch({ params: L.removeParam(fields.params, paramRow.index) })
            }
        }
    }
    Button {
        text: qsTr("Add parameter")
        flat: true
        onClicked: fields.patch({ params: L.addParam(fields.params) })
    }
}
