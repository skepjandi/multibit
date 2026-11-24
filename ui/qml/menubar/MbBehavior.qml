import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// Triggers, auto-rehide, bar and divider icon options. Every control sends a minimal patch.
Card {
    id: card
    property var page
    readonly property var s: page.settings
    function on(path) { return L.get(s, path, false) === true }

    title: qsTr("Behavior")
    meta: qsTr("saved by the helper")
    Layout.fillWidth: true
    Layout.fillHeight: true
    Layout.preferredWidth: 3

    MbRow {
        label: qsTr("Show on hover")
        hint: qsTr("Reveal hidden items when the pointer rests on the menu bar.")
        MbSpin {
            from: 0; to: 3000; stepSize: 50
            enabled: card.on("show_on_hover")
            source: L.get(card.s, "hover_delay_ms", 200)
            textFromValue: function (v) { return v + " ms" }
            valueFromText: function (t) { return parseInt(t) || 0 }
            Accessible.name: qsTr("Hover delay in milliseconds")
            onPicked: function (v) { card.page.change({ hover_delay_ms: v }) }
        }
        MbSwitch {
            source: card.on("show_on_hover")
            Accessible.name: qsTr("Show on hover")
            onPicked: function (v) { card.page.change({ show_on_hover: v }, true) }
        }
    }
    MbRow {
        label: qsTr("Show on click")
        hint: qsTr("Click an empty spot of the menu bar.")
        MbSwitch {
            source: card.on("show_on_click")
            Accessible.name: qsTr("Show on click")
            onPicked: function (v) { card.page.change({ show_on_click: v }, true) }
        }
    }
    MbRow {
        label: qsTr("Show on scroll")
        hint: qsTr("Scroll over the menu bar.")
        MbSwitch {
            source: card.on("show_on_scroll")
            Accessible.name: qsTr("Show on scroll")
            onPicked: function (v) { card.page.change({ show_on_scroll: v }, true) }
        }
    }
    MbRow {
        label: qsTr("Auto rehide")
        hint: qsTr("Hide the items again by itself.")
        MbCombo {
            enabled: card.on("auto_rehide")
            values: ["timed", "focus_change", "smart"]
            labels: [qsTr("After a delay"), qsTr("On focus change"), qsTr("Smart")]
            source: L.get(card.s, "rehide_strategy", "timed")
            Accessible.name: qsTr("Rehide strategy")
            onPicked: function (v) { card.page.change({ rehide_strategy: v }, true) }
        }
        MbSpin {
            from: 1; to: 600
            enabled: card.on("auto_rehide") && L.get(card.s, "rehide_strategy", "timed") !== "focus_change"
            source: L.get(card.s, "rehide_after_secs", 15)
            textFromValue: function (v) { return v + " s" }
            valueFromText: function (t) { return parseInt(t) || 1 }
            Accessible.name: qsTr("Rehide after seconds")
            onPicked: function (v) { card.page.change({ rehide_after_secs: v }) }
        }
        MbSwitch {
            source: card.on("auto_rehide")
            Accessible.name: qsTr("Auto rehide")
            onPicked: function (v) { card.page.change({ auto_rehide: v }, true) }
        }
    }
    MbRow {
        label: qsTr("Hide application menus")
        hint: qsTr("While items are shown and would overlap the menus of the front app.")
        MbSwitch {
            source: card.on("hide_app_menus")
            Accessible.name: qsTr("Hide application menus")
            onPicked: function (v) { card.page.change({ hide_app_menus: v }, true) }
        }
    }
    MbRow {
        label: qsTr("Always-hidden section")
        hint: qsTr("A second divider; items left of it stay hidden until you ask for them.")
        MbSwitch {
            source: card.on("always_hidden_enabled")
            Accessible.name: qsTr("Always-hidden section")
            onPicked: function (v) { card.page.change({ always_hidden_enabled: v }, true) }
        }
    }
    MbRow {
        label: qsTr("Use the separate bar")
        hint: qsTr("Show hidden items in a bar below the menu bar instead of expanding in place.")
        MbCombo {
            enabled: card.on("use_bar")
            values: ["dynamic", "mouse", "icon"]
            labels: [qsTr("Dynamic"), qsTr("Under pointer"), qsTr("Under icon")]
            source: L.get(card.s, "bar_location", "dynamic")
            Accessible.name: qsTr("Bar location")
            onPicked: function (v) { card.page.change({ bar_location: v }, true) }
        }
        MbSwitch {
            source: card.on("use_bar")
            Accessible.name: qsTr("Use the separate bar")
            onPicked: function (v) { card.page.change({ use_bar: v }, true) }
        }
    }
    MbRow {
        label: qsTr("Divider icon")
        hint: qsTr("The icon of the toggle item.")
        MbCombo {
            values: ["chevron", "dot", "ellipsis", "logo"]
            labels: [qsTr("Chevron"), qsTr("Dot"), qsTr("Ellipsis"), qsTr("Logo")]
            source: L.get(card.s, "icon", "chevron")
            Accessible.name: qsTr("Divider icon style")
            onPicked: function (v) { card.page.change({ icon: v }, true) }
        }
        MbSwitch {
            source: card.on("show_divider_icons")
            Accessible.name: qsTr("Show divider icons")
            onPicked: function (v) { card.page.change({ show_divider_icons: v }, true) }
        }
    }
    MbRow {
        label: qsTr("Launch at login")
        hint: qsTr("Installs a login item for the menu bar helper.")
        last: true
        MbSwitch {
            source: card.on("launch_at_login")
            Accessible.name: qsTr("Launch at login")
            onPicked: function (v) { card.page.change({ launch_at_login: v }, true) }
        }
    }
}
