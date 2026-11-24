import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// Base scrolling settings: smoothness, speed, trackpad simulation, direction and the modifier
// keys that switch the scroll mode.
Card {
    id: card
    property var page
    readonly property var scroll: page.settings.scroll || ({})
    function set(field, value) {
        card.page.mutate(function (s) { s.scroll[field] = value; return s })
    }

    title: qsTr("Scrolling")
    Layout.fillWidth: true
    Layout.fillHeight: true
    Layout.preferredWidth: 3

    MbRow {
        label: qsTr("Smooth scrolling")
        hint: qsTr("Off passes wheel ticks through unchanged.")
        MbCombo {
            values: card.page.labels.smoothValues
            labels: card.page.labels.smoothLabels
            source: card.scroll.smoothness || "regular"
            Accessible.name: qsTr("Smoothness")
            onPicked: function (v) { card.set("smoothness", v) }
        }
    }
    MbRow {
        label: qsTr("Scroll speed")
        MbCombo {
            values: card.page.labels.speedValues
            labels: card.page.labels.speedLabels
            source: card.scroll.speed || "medium"
            Accessible.name: qsTr("Scroll speed")
            onPicked: function (v) { card.set("speed", v) }
        }
    }
    MbRow {
        label: qsTr("Trackpad simulation")
        hint: qsTr("Gesture phases and momentum after the wheel stops.")
        MbSwitch {
            source: card.scroll.trackpad_simulation !== false
            Accessible.name: qsTr("Trackpad simulation")
            onPicked: function (on) { card.set("trackpad_simulation", on) }
        }
    }
    MbRow {
        label: qsTr("Reverse direction")
        MbSwitch {
            source: card.scroll.reverse_direction === true
            Accessible.name: qsTr("Reverse scroll direction")
            onPicked: function (on) { card.set("reverse_direction", on) }
        }
    }
    Repeater {
        model: card.page.labels.modifierFields
        delegate: MbRow {
            required property var modelData
            required property int index
            label: modelData.label
            hint: modelData.hint
            last: index === card.page.labels.modifierFields.length - 1
            MbCombo {
                values: card.page.labels.modChoiceValues
                labels: card.page.labels.modChoiceLabels
                source: card.scroll[modelData.field] || ""
                Accessible.name: modelData.label
                onPicked: function (v) { card.set(modelData.field, v === "" ? null : v) }
            }
        }
    }
}
