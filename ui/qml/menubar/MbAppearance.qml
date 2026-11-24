import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// Tint, shadow, border and shape of the menu bar overlay, with a live preview.
Card {
    id: card
    property var page
    readonly property var a: L.get(page.settings, "appearance", ({}))
    function at(path, fallback) { return L.get(a, path, fallback) }
    function set(path, value, immediate) { page.change(L.nest("appearance." + path, value), immediate === true) }

    title: qsTr("Appearance")
    meta: qsTr("overlay drawn by the helper")
    Layout.fillWidth: true

    component Cap: Text {
        font.family: Theme.mono
        font.pixelSize: 11
        font.weight: Font.Medium
        font.letterSpacing: 1.2
        font.capitalization: Font.AllUppercase
        color: Theme.faint
        Layout.fillWidth: true
        Layout.bottomMargin: 2
    }

    MbPreview {
        appearance: card.a
        barHeight: L.get(card.page.status, "display.menu_bar_height", 24)
    }

    GridLayout {
        Layout.fillWidth: true
        Layout.topMargin: 6
        columns: card.width > 860 ? 3 : 1
        columnSpacing: 24
        rowSpacing: 14

        ColumnLayout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            Layout.alignment: Qt.AlignTop
            spacing: 0
            Cap { text: qsTr("Tint and shadow") }
            MbRow {
                label: qsTr("Tint")
                MbCombo {
                    values: ["none", "solid", "gradient"]
                    labels: [qsTr("None"), qsTr("Solid"), qsTr("Gradient")]
                    source: card.at("tint.mode", "none")
                    Accessible.name: qsTr("Tint mode")
                    onPicked: function (v) { card.set("tint.mode", v, true) }
                }
            }
            MbRow {
                label: card.at("tint.mode", "none") === "gradient" ? qsTr("Start colour") : qsTr("Colour")
                enabled: card.at("tint.mode", "none") !== "none"
                MbColorField {
                    name: qsTr("Tint colour")
                    value: card.at("tint.color", "#00000000")
                    onPicked: function (hex) { card.set("tint.color", hex) }
                }
            }
            MbRow {
                label: qsTr("End colour")
                enabled: card.at("tint.mode", "none") === "gradient"
                MbColorField {
                    name: qsTr("Gradient end colour")
                    value: card.at("tint.color2", "#00000000")
                    onPicked: function (hex) { card.set("tint.color2", hex) }
                }
            }
            MbRow {
                label: qsTr("Shadow")
                last: true
                MbSwitch {
                    source: card.at("shadow", false) === true
                    Accessible.name: qsTr("Shadow")
                    onPicked: function (v) { card.set("shadow", v, true) }
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            Layout.alignment: Qt.AlignTop
            spacing: 0
            Cap { text: qsTr("Border") }
            MbRow {
                label: qsTr("Border")
                MbSwitch {
                    source: card.at("border.enabled", false) === true
                    Accessible.name: qsTr("Border")
                    onPicked: function (v) { card.set("border.enabled", v, true) }
                }
            }
            MbRow {
                label: qsTr("Colour")
                enabled: card.at("border.enabled", false) === true
                MbColorField {
                    name: qsTr("Border colour")
                    value: card.at("border.color", "#FFFFFF33")
                    onPicked: function (hex) { card.set("border.color", hex) }
                }
            }
            MbRow {
                label: qsTr("Width")
                last: true
                enabled: card.at("border.enabled", false) === true
                MbSlider {
                    Layout.preferredWidth: 160
                    from: 0.5; to: 6; stepSize: 0.5; decimals: 1
                    unit: " px"
                    source: card.at("border.width", 1)
                    name: qsTr("Border width")
                    onPicked: function (v) { card.set("border.width", v) }
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            Layout.alignment: Qt.AlignTop
            spacing: 0
            Cap { text: qsTr("Shape") }
            MbRow {
                label: qsTr("Shape")
                MbCombo {
                    values: ["none", "full", "split"]
                    labels: [qsTr("None"), qsTr("Full"), qsTr("Split")]
                    source: card.at("shape.mode", "none")
                    Accessible.name: qsTr("Shape")
                    onPicked: function (v) { card.set("shape.mode", v, true) }
                }
            }
            MbRow {
                label: qsTr("End caps")
                enabled: card.at("shape.mode", "none") !== "none"
                MbCombo {
                    values: ["round", "square"]
                    labels: [qsTr("Round"), qsTr("Square")]
                    source: card.at("shape.end_caps", "round")
                    Accessible.name: qsTr("End caps")
                    onPicked: function (v) { card.set("shape.end_caps", v, true) }
                }
            }
            MbRow {
                label: qsTr("Leading margin")
                enabled: card.at("shape.mode", "none") !== "none"
                MbSlider {
                    Layout.preferredWidth: 160
                    from: 0; to: 48
                    unit: " px"
                    source: card.at("shape.leading_margin", 0)
                    name: qsTr("Leading margin")
                    onPicked: function (v) { card.set("shape.leading_margin", v) }
                }
            }
            MbRow {
                label: qsTr("Trailing margin")
                last: true
                enabled: card.at("shape.mode", "none") !== "none"
                MbSlider {
                    Layout.preferredWidth: 160
                    from: 0; to: 48
                    unit: " px"
                    source: card.at("shape.trailing_margin", 0)
                    name: qsTr("Trailing margin")
                    onPicked: function (v) { card.set("shape.trailing_margin", v) }
                }
            }
        }
    }
}
