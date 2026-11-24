import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// One section column: a drop target holding the item tiles in left-to-right (top-to-bottom) order.
Rectangle {
    id: lane
    property var editor
    property string section
    property var tiles: []
    property real hoverY: 0
    readonly property bool over: drop.containsDrag
    Layout.fillWidth: true
    Layout.fillHeight: true
    Layout.preferredWidth: 1
    implicitHeight: col.implicitHeight + 24
    color: Theme.bg0
    border.width: 1
    border.color: over ? Theme.accent : Theme.line
    radius: Theme.radius
    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("%1 section, %2 item(s)").arg(editor.laneTitle(section)).arg(tiles.length)

    // Lane items without the dragged one, with their vertical centres in drop-area coordinates.
    function geometry() {
        const ids = []
        const centers = []
        for (let i = 0; i < repeater.count; i++) {
            const t = repeater.itemAt(i)
            if (!t || t.item.id === editor.dragId)
                continue
            ids.push(t.item.id)
            centers.push(t.mapToItem(drop, 0, t.height / 2).y)
        }
        return { ids: ids, centers: centers }
    }
    function markerY() {
        const g = geometry()
        const idx = L.dropIndex(g.centers, hoverY)
        if (g.centers.length === 0)
            return 0
        const t = idx < g.centers.length ? repeater.itemAt(indexOfId(g.ids[idx])) : repeater.itemAt(indexOfId(g.ids[g.ids.length - 1]))
        if (!t)
            return 0
        const y = t.mapToItem(drop, 0, 0).y
        return idx < g.centers.length ? y - 3 : y + t.height + 1
    }
    function indexOfId(id) {
        for (let i = 0; i < repeater.count; i++)
            if (repeater.itemAt(i) && repeater.itemAt(i).item.id === id)
                return i
        return -1
    }

    DropArea {
        id: drop
        anchors.fill: parent
        keys: ["mb-item"]
        onPositionChanged: function (d) { lane.hoverY = d.y }
        onDropped: function (d) {
            d.accept()
            const g = lane.geometry()
            lane.editor.dropped(L.dropTarget(lane.section, g.ids, g.centers, d.y))
        }
    }

    ColumnLayout {
        id: col
        anchors.fill: parent
        anchors.margins: 12
        spacing: 8

        RowLayout {
            spacing: 8
            Text {
                text: lane.editor.laneTitle(lane.section)
                font.family: Theme.mono
                font.pixelSize: 11
                font.weight: Font.Medium
                font.letterSpacing: 1.2
                font.capitalization: Font.AllUppercase
                color: Theme.dim
                Layout.fillWidth: true
                elide: Text.ElideRight
            }
            Badge { text: String(lane.tiles.length); tone: Theme.dim }
        }
        Repeater {
            id: repeater
            model: lane.tiles
            delegate: MbTile {
                required property var modelData
                item: modelData
                editor: lane.editor
                Layout.fillWidth: true
                opacity: lane.editor.dragId === modelData.id ? 0.35 : 1
                onDragBegan: lane.editor.beginDrag(this)
                onDragMoved: function (p) { lane.editor.moveDrag(p) }
                onDragFinished: lane.editor.endDrag()
            }
        }
        Text {
            visible: lane.tiles.length === 0
            text: lane.editor.query !== "" ? qsTr("No matching items.") : qsTr("Drop items here.")
            font.family: Theme.mono
            font.pixelSize: 12
            color: Theme.faint
            Layout.fillWidth: true
            Layout.topMargin: 8
            horizontalAlignment: Text.AlignHCenter
        }
        Item { Layout.fillHeight: true }
    }

    // Insertion marker while a tile hovers over this lane.
    Rectangle {
        visible: lane.over
        x: 12
        width: parent.width - 24
        height: 2
        color: Theme.accent
        y: lane.over ? lane.markerY() : 0
    }
}
