import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// One menu bar item: grip (drag), captured image, owner/title, click and a "move" menu. Everything
// the mouse can do is also reachable from the menu and from Alt+arrow keys.
FocusScope {
    id: tile
    property var item: ({})
    property var editor
    property bool ghost: false
    readonly property bool movable: L.isMovable(item)
    readonly property bool canMove: movable && !editor.page.moving
    readonly property bool busy: editor.page.pending !== null && editor.page.pending.params.id === item.id
    readonly property var caps: L.captions(item)
    readonly property string imageKey: L.imageKey(item)
    readonly property string imageSource: editor.page.imageUrl(item, editor.page.imageRev)

    signal dragBegan()
    signal dragMoved(point scene)
    signal dragFinished()

    implicitHeight: 52
    implicitWidth: 240
    activeFocusOnTab: !ghost
    Accessible.role: Accessible.ListItem
    Accessible.name: caps.primary + (caps.secondary !== "" ? ", " + caps.secondary : "")
    Accessible.description: movable
        ? qsTr("Alt+arrow keys move this item; Enter opens the menu.")
        : (item.own === true ? qsTr("OpenWindow control item; cannot be moved.") : qsTr("This item cannot be moved."))

    onImageKeyChanged: editor.page.ensureImage(item)
    Component.onCompleted: if (!ghost) editor.page.ensureImage(item)
    Connections {
        target: tile.editor.page
        function onImageGenChanged() { if (!tile.ghost) tile.editor.page.ensureImage(tile.item) }
    }

    function move(params) {
        if (params && canMove)
            editor.page.moveItem(params)
    }

    Keys.onPressed: function (e) {
        if (ghost)
            return
        if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter || e.key === Qt.Key_Space) {
            menu.popup(menuButton, 0, menuButton.height)
            e.accepted = true
        } else if (e.modifiers & Qt.AltModifier) {
            const lanes = editor.laneNames
            if (e.key === Qt.Key_Up) move(L.moveWithin(editor.page.items, item.id, -1))
            else if (e.key === Qt.Key_Down) move(L.moveWithin(editor.page.items, item.id, 1))
            else if (e.key === Qt.Key_Left) move(L.moveToSection(editor.page.items, item.id, L.neighbourSection(item.section, -1, lanes)))
            else if (e.key === Qt.Key_Right) move(L.moveToSection(editor.page.items, item.id, L.neighbourSection(item.section, 1, lanes)))
            else return
            e.accepted = true
        }
    }

    Rectangle {
        anchors.fill: parent
        color: tile.ghost ? Theme.bg3 : hover.hovered ? Theme.bg2 : Theme.bg1
        border.width: 1
        border.color: tile.ghost || tile.activeFocus || tile.busy ? Theme.accent : Theme.line2
        radius: Theme.radius
        opacity: 1
        SequentialAnimation on border.color {
            running: tile.busy
            loops: Animation.Infinite
            ColorAnimation { to: Theme.accent; duration: 500 }
            ColorAnimation { to: Theme.line2; duration: 500 }
        }
    }
    HoverHandler { id: hover; enabled: !tile.ghost }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 4
        anchors.rightMargin: 6
        spacing: 8

        // Grip: the only drag handle, so the buttons stay clickable.
        Item {
            id: grip
            Layout.preferredWidth: 20
            Layout.fillHeight: true
            Accessible.role: Accessible.Button
            Accessible.name: qsTr("Drag %1").arg(tile.caps.primary)
            Text {
                anchors.centerIn: parent
                text: "\u22ee\u22ee"
                font.family: Theme.mono
                font.pixelSize: 14
                color: tile.canMove ? Theme.dim : Theme.line2
            }
            DragHandler {
                enabled: tile.canMove && !tile.ghost
                target: null
                cursorShape: active ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                onActiveChanged: if (active) tile.dragBegan(); else tile.dragFinished()
                onCentroidChanged: if (active) tile.dragMoved(centroid.scenePosition)
            }
        }

        Rectangle {
            Layout.preferredWidth: 56
            Layout.preferredHeight: 32
            color: Theme.bg0
            border.width: 1
            border.color: Theme.line
            radius: Theme.radius
            clip: true
            Image {
                id: image
                anchors.fill: parent
                anchors.margins: 2
                fillMode: Image.PreserveAspectFit
                smooth: true
                source: tile.imageSource
                visible: status === Image.Ready
                Accessible.ignored: true
            }
            Text {
                visible: !image.visible
                anchors.centerIn: parent
                width: parent.width - 6
                horizontalAlignment: Text.AlignHCenter
                text: (tile.caps.primary || "?").slice(0, 3)
                font.family: Theme.mono
                font.pixelSize: 11
                color: Theme.faint
                elide: Text.ElideRight
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            spacing: 1
            Text {
                text: tile.caps.primary
                font.family: Theme.sans
                font.pixelSize: 13
                font.weight: Font.Medium
                color: Theme.text
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
            Text {
                text: tile.busy ? qsTr("moving\u2026")
                    : tile.caps.secondary !== "" ? tile.caps.secondary
                    : (tile.item.own === true ? qsTr("control item") : tile.item.movable === false ? qsTr("fixed") : "")
                visible: text !== ""
                font.family: Theme.mono
                font.pixelSize: 11
                color: tile.busy ? Theme.accent : Theme.faint
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
        }

        Button {
            visible: !tile.ghost && tile.item.own !== true
            flat: true
            leftPadding: 8
            rightPadding: 8
            text: qsTr("Click")
            Accessible.name: qsTr("Click %1").arg(tile.caps.primary)
            onClicked: tile.editor.page.clickItem(tile.item, "left")
        }
        ToolButton {
            id: menuButton
            visible: !tile.ghost
            text: "\u22ef"
            Accessible.name: qsTr("Actions for %1").arg(tile.caps.primary)
            onClicked: menu.popup(menuButton, 0, menuButton.height)
        }
    }

    Menu {
        id: menu
        readonly property var lanes: tile.editor.laneNames
        Repeater {
            model: menu.lanes
            delegate: MenuItem {
                required property string modelData
                visible: modelData !== tile.item.section
                height: visible ? implicitHeight : 0
                enabled: tile.canMove
                text: qsTr("Move to %1").arg(tile.editor.laneTitle(modelData))
                onTriggered: tile.move(L.moveToSection(tile.editor.page.items, tile.item.id, modelData))
            }
        }
        MenuItem {
            text: qsTr("Move up (left in the bar)")
            enabled: tile.canMove && L.moveWithin(tile.editor.page.items, tile.item.id, -1) !== null
            onTriggered: tile.move(L.moveWithin(tile.editor.page.items, tile.item.id, -1))
        }
        MenuItem {
            text: qsTr("Move down (right in the bar)")
            enabled: tile.canMove && L.moveWithin(tile.editor.page.items, tile.item.id, 1) !== null
            onTriggered: tile.move(L.moveWithin(tile.editor.page.items, tile.item.id, 1))
        }
        MenuSeparator {}
        MenuItem {
            text: qsTr("Click item")
            enabled: tile.item.own !== true
            onTriggered: tile.editor.page.clickItem(tile.item, "left")
        }
        MenuItem {
            text: qsTr("Right-click item")
            enabled: tile.item.own !== true
            onTriggered: tile.editor.page.clickItem(tile.item, "right")
        }
    }
}
