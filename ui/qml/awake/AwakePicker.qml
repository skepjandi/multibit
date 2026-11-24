import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Free-text field with a drop-down of suggestions (running apps, volumes, ...). Picking a
// suggestion fills the field; typing is always allowed because the machine may not report
// every value.
RowLayout {
    id: picker
    property string value
    property var suggestions: []
    property string placeholder
    property string name
    readonly property bool open: combo.popup.visible
    signal edited(string value)
    spacing: 6

    TextField {
        id: field
        Layout.fillWidth: true
        Layout.minimumWidth: 120
        placeholderText: picker.placeholder
        Accessible.name: picker.name
        Binding on text { when: !field.activeFocus; value: picker.value; restoreMode: Binding.RestoreNone }
        onTextEdited: picker.edited(text)
    }
    ComboBox {
        id: combo
        implicitWidth: 120
        model: picker.suggestions
        currentIndex: -1
        displayText: qsTr("Pick")
        enabled: picker.suggestions.length > 0
        Accessible.name: qsTr("Choose: %1").arg(picker.name)
        onActivated: function (index) {
            field.text = picker.suggestions[index]
            picker.edited(field.text)
        }
    }
}
