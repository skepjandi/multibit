import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// Three lanes (always hidden / hidden / visible) of draggable item tiles.
Card {
    id: layoutEditor
    property var page
    property string query: ""
    property string dragId: ""
    readonly property bool dragging: dragId !== ""

    readonly property var items: {
        const all = page.items || []
        const id = page.status && page.status.display ? page.status.display.id : undefined
        const here = all.filter(i => i.display === id)
        return here.length > 0 ? here : all
    }
    readonly property bool alwaysShown: L.get(page.settings, "always_hidden_enabled", false) === true
        || L.itemsIn(items, "always_hidden").length > 0
    readonly property var laneNames: alwaysShown ? ["always_hidden", "hidden", "visible"] : ["hidden", "visible"]
    readonly property var shown: L.filterItems(items, query)

    title: qsTr("Layout editor")
    meta: qsTr("%1 item(s)").arg(items.length)
    Layout.fillWidth: true

    function laneTitle(section) {
        return section === "always_hidden" ? qsTr("Always hidden") : section === "hidden" ? qsTr("Hidden") : qsTr("Visible")
    }

    function beginDrag(tile) {
        dragId = tile.item.id
        ghost.item = tile.item
        ghost.width = tile.width
        ghost.height = tile.height
        ghost.Drag.active = true
    }
    function moveDrag(scene) {
        const p = area.mapFromItem(null, scene.x, scene.y)
        ghost.x = p.x - ghost.width / 2
        ghost.y = p.y - ghost.height / 2
    }
    function endDrag() {
        ghost.Drag.drop()
        ghost.Drag.active = false
        dragId = ""
    }
    // Called by the lane under the pointer with the computed move parameters.
    function dropped(target) {
        const id = dragId
        const after = L.applyMove(page.items, id, target.section, target.before, target.after)
        const same = JSON.stringify(after.map(i => [i.id, i.section])) === JSON.stringify(page.items.map(i => [i.id, i.section]))
        if (!same)
            page.moveItem(Object.assign({ id: id }, target))
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 10
        TextField {
            id: search
            Layout.fillWidth: true
            Layout.maximumWidth: 360
            placeholderText: qsTr("Search items by name or title")
            selectByMouse: true
            Accessible.name: qsTr("Search items")
            onTextChanged: layoutEditor.query = text
        }
        Text {
            visible: layoutEditor.query !== ""
            text: qsTr("%1 of %2").arg(layoutEditor.shown.length).arg(layoutEditor.items.length)
            font.family: Theme.mono
            font.pixelSize: 12
            color: Theme.dim
        }
        Item { Layout.fillWidth: true }
        Badge {
            visible: layoutEditor.page.moving
            text: qsTr("moving \u2013 takes a second or two")
            tone: Theme.accent
        }
    }
    ErrorNote { Layout.fillWidth: true; message: layoutEditor.page.layoutError }
    ErrorNote { Layout.fillWidth: true; message: layoutEditor.page.itemsError }

    Item {
        id: area
        Layout.fillWidth: true
        implicitHeight: lanes.implicitHeight
        opacity: layoutEditor.page.moving ? 0.7 : 1
        Behavior on opacity { NumberAnimation { duration: Theme.base } }

        GridLayout {
            id: lanes
            width: parent.width
            columns: layoutEditor.page.wide ? layoutEditor.laneNames.length : 1
            columnSpacing: 12
            rowSpacing: 12
            Repeater {
                model: layoutEditor.laneNames
                delegate: MbLane {
                    required property string modelData
                    editor: layoutEditor
                    section: modelData
                    tiles: L.itemsIn(layoutEditor.shown, modelData)
                }
            }
        }

        MbTile {
            id: ghost
            ghost: true
            editor: layoutEditor
            visible: layoutEditor.dragging
            z: 100
            enabled: false
            Drag.keys: ["mb-item"]
            Drag.hotSpot.x: width / 2
            Drag.hotSpot.y: height / 2
        }
    }

    Text {
        text: qsTr("Top to bottom is left to right in the menu bar. Drag a tile by its grip, use the \u22ef menu, or press Alt+arrow keys on a focused tile. Moving needs Accessibility permission.")
        font.family: Theme.mono
        font.pixelSize: 11
        color: Theme.faint
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }
}
