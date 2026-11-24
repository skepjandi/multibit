import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// Colour as "#RRGGBBAA": swatch button (opens an HSV + alpha picker) and a hex field. An in-page
// picker instead of QtQuick.Dialogs so it works with alpha and identically on every platform.
RowLayout {
    id: field
    property string value: "#000000FF"
    property string name
    signal picked(string hex)
    spacing: 8

    readonly property var rgba: L.parseHex(value) || ({ r: 0, g: 0, b: 0, a: 1 })
    readonly property color swatchColor: Qt.rgba(rgba.r, rgba.g, rgba.b, rgba.a)

    component Swatch: Rectangle {
        id: sw
        property color tint
        color: Theme.bg0
        border.width: 1
        border.color: Theme.line2
        radius: Theme.radius
        clip: true
        Grid {
            anchors.fill: parent
            anchors.margins: 1
            columns: Math.ceil(width / 6)
            Repeater {
                model: Math.ceil(sw.width / 6) * Math.ceil(sw.height / 6)
                delegate: Rectangle {
                    width: 6; height: 6
                    color: (index % Math.ceil(sw.width / 6) + Math.floor(index / Math.ceil(sw.width / 6))) % 2 === 0
                        ? Theme.bg3 : Theme.bg1
                }
            }
        }
        Rectangle { anchors.fill: parent; anchors.margins: 1; color: sw.tint }
    }

    Button {
        id: swatchButton
        flat: true
        implicitWidth: 44
        implicitHeight: 32
        leftPadding: 0
        rightPadding: 0
        topPadding: 0
        bottomPadding: 0
        Accessible.name: qsTr("%1: choose colour").arg(field.name)
        onClicked: picker.open()
        contentItem: Swatch { tint: field.swatchColor; implicitWidth: 44; implicitHeight: 32 }
    }

    TextField {
        id: hex
        implicitWidth: 112
        maximumLength: 9
        selectByMouse: true
        font.capitalization: Font.AllUppercase
        Accessible.name: qsTr("%1 as hex").arg(field.name)
        Binding { target: hex; property: "text"; value: field.value; when: !hex.activeFocus; restoreMode: Binding.RestoreNone }
        onEditingFinished: {
            const n = L.normalizeHex(text)
            if (n !== "" && n !== field.value)
                field.picked(n)
            else if (n === "")
                text = field.value
        }
    }
    Text {
        visible: hex.activeFocus && hex.text !== "" && L.parseHex(hex.text) === null
        text: qsTr("#RRGGBB or #RRGGBBAA")
        font.family: Theme.mono
        font.pixelSize: 11
        color: Theme.bad
    }

    Popup {
        id: picker
        parent: swatchButton
        y: swatchButton.height + 4
        width: 300
        padding: 14
        modal: false
        focus: true
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

        property real ph: 0
        property real ps: 0
        property real pv: 0
        property real pa: 1
        property bool editing: false

        function load() {
            const c = field.rgba
            const hsv = L.rgbToHsv(c.r, c.g, c.b)
            // Keep the hue while the colour is grey or black, where HSV cannot encode it.
            if (hsv.s > 0 && hsv.v > 0)
                ph = hsv.h
            ps = hsv.s
            pv = hsv.v
            pa = c.a
        }
        function emit() {
            const rgb = L.hsvToRgb(ph, ps, pv)
            editing = true
            field.picked(L.formatHex({ r: rgb.r, g: rgb.g, b: rgb.b, a: pa }))
            editing = false
        }
        onAboutToShow: load()
        Connections {
            target: field
            function onValueChanged() { if (picker.visible && !picker.editing) picker.load() }
        }

        background: Rectangle {
            color: Theme.bg2
            border.width: 1
            border.color: Theme.line2
            radius: Theme.radius
        }
        contentItem: ColumnLayout {
            spacing: 8
            Swatch { tint: field.swatchColor; Layout.fillWidth: true; implicitHeight: 28 }
            Repeater {
                model: [
                    { key: "h", label: qsTr("Hue"), max: 360, unit: "\u00b0" },
                    { key: "s", label: qsTr("Saturation"), max: 100, unit: "%" },
                    { key: "v", label: qsTr("Value"), max: 100, unit: "%" },
                    { key: "a", label: qsTr("Alpha"), max: 100, unit: "%" }
                ]
                delegate: RowLayout {
                    required property var modelData
                    spacing: 8
                    Layout.fillWidth: true
                    Text {
                        text: modelData.label
                        font.family: Theme.mono
                        font.pixelSize: 11
                        font.capitalization: Font.AllUppercase
                        color: Theme.dim
                        Layout.preferredWidth: 78
                    }
                    MbSlider {
                        Layout.fillWidth: true
                        implicitWidth: 100
                        from: 0
                        to: modelData.max
                        unit: modelData.unit
                        name: qsTr("%1 %2").arg(field.name).arg(modelData.label)
                        source: (modelData.key === "h" ? picker.ph : modelData.key === "s" ? picker.ps
                                 : modelData.key === "v" ? picker.pv : picker.pa) * modelData.max
                        onPicked: function (v) {
                            const f = v / modelData.max
                            if (modelData.key === "h") picker.ph = f
                            else if (modelData.key === "s") picker.ps = f
                            else if (modelData.key === "v") picker.pv = f
                            else picker.pa = f
                            picker.emit()
                        }
                    }
                }
            }
        }
    }
}
