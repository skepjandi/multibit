import QtQuick
import QtQuick.Layouts
import OWStyle
import "MenuBarLogic.js" as L

// Live strip that mimics the menu bar with the chosen tint, shape, border and shadow. It is a
// drawing, not a capture: the real bar is rendered by the helper's overlay window.
Rectangle {
    id: preview
    property var appearance: ({})
    property real barHeight: 24

    readonly property string tintMode: L.get(appearance, "tint.mode", "none")
    readonly property string shapeMode: L.get(appearance, "shape.mode", "none")
    readonly property bool roundCaps: L.get(appearance, "shape.end_caps", "round") === "round"
    readonly property real lead: Math.max(0, L.get(appearance, "shape.leading_margin", 0))
    readonly property real trail: Math.max(0, L.get(appearance, "shape.trailing_margin", 0))
    readonly property bool shadowOn: L.get(appearance, "shadow", false) === true
    readonly property bool borderOn: L.get(appearance, "border.enabled", false) === true
    readonly property real borderW: Math.max(0, L.get(appearance, "border.width", 1))
    readonly property color c1: toColor(L.get(appearance, "tint.color", "#00000000"))
    readonly property color c2: toColor(L.get(appearance, "tint.color2", "#00000000"))
    readonly property color borderColor: toColor(L.get(appearance, "border.color", "#FFFFFF33"))
    readonly property real barH: Math.max(22, barHeight)
    readonly property real padTop: 14

    function toColor(hex) {
        const c = L.parseHex(hex)
        return c ? Qt.rgba(c.r, c.g, c.b, c.a) : "transparent"
    }

    // Pill rectangles in strip coordinates, depending on the shape.
    readonly property var segments: {
        const W = width
        if (shapeMode === "split") {
            const lw = leftContent.width + 24
            const rw = rightContent.width + 24
            return [{ x: lead, w: lw }, { x: Math.max(lead + lw + 8, W - trail - rw), w: rw }]
        }
        if (shapeMode === "full")
            return [{ x: lead, w: Math.max(0, W - lead - trail) }]
        return [{ x: 0, w: W }]
    }

    Layout.fillWidth: true
    implicitHeight: padTop + barH + 40
    radius: Theme.radius
    border.width: 1
    border.color: Theme.line
    gradient: Gradient {
        GradientStop { position: 0; color: Theme.bg3 }
        GradientStop { position: 1; color: Theme.bg1 }
    }
    clip: true
    Accessible.role: Accessible.Graphic
    Accessible.name: qsTr("Menu bar preview")
    Accessible.description: qsTr("Tint %1, shape %2").arg(tintMode).arg(shapeMode)

    // The system bar underneath the overlay.
    Rectangle { x: 0; y: preview.padTop; width: parent.width; height: preview.barH; color: Qt.alpha(Theme.bg0, 0.55) }

    Repeater {
        model: preview.segments
        delegate: Item {
            required property var modelData
            x: modelData.x
            y: preview.padTop
            width: modelData.w
            height: preview.barH
            readonly property real r: preview.shapeMode === "none" ? 0 : preview.roundCaps ? height / 2 : 0
            Repeater {
                model: preview.shadowOn ? 4 : 0
                delegate: Rectangle {
                    required property int index
                    anchors.fill: parent
                    anchors.topMargin: index + 1
                    anchors.bottomMargin: -(index + 1)
                    anchors.leftMargin: 1
                    anchors.rightMargin: 1
                    radius: parent.r
                    color: Qt.alpha(Theme.bg0, 0.22)
                }
            }
            Rectangle {
                anchors.fill: parent
                radius: parent.r
                visible: preview.tintMode !== "none"
                color: preview.tintMode === "solid" ? preview.c1 : "transparent"
                gradient: preview.tintMode === "gradient" ? tintGradient : null
                border.width: preview.borderOn ? preview.borderW : 0
                border.color: preview.borderColor
            }
            // Border without a tint still draws.
            Rectangle {
                anchors.fill: parent
                radius: parent.r
                visible: preview.tintMode === "none" && preview.borderOn
                color: "transparent"
                border.width: preview.borderW
                border.color: preview.borderColor
            }
        }
    }
    Gradient {
        id: tintGradient
        orientation: Gradient.Horizontal
        GradientStop { position: 0; color: preview.c1 }
        GradientStop { position: 1; color: preview.c2 }
    }

    // Fake content: app menus on the left, status items and clock on the right.
    Row {
        id: leftContent
        x: preview.lead + 14
        y: preview.padTop
        height: preview.barH
        spacing: 14
        Text { anchors.verticalCenter: parent.verticalCenter; text: "\u25c6"; color: Theme.text; font.pixelSize: 12 }
        Repeater {
            model: [qsTr("Finder"), qsTr("File"), qsTr("Edit"), qsTr("View")]
            delegate: Text {
                required property string modelData
                anchors.verticalCenter: parent.verticalCenter
                text: modelData
                color: Theme.text
                font.family: Theme.sans
                font.pixelSize: 12
            }
        }
    }
    Row {
        id: rightContent
        x: preview.width - preview.trail - width - 14
        y: preview.padTop
        height: preview.barH
        spacing: 12
        Repeater {
            model: 4
            delegate: Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: 12; height: 12; radius: 3
                color: "transparent"
                border.width: 1
                border.color: Theme.dim
            }
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Tue 9:41")
            color: Theme.text
            font.family: Theme.sans
            font.pixelSize: 12
        }
    }

    Text {
        anchors.left: parent.left
        anchors.leftMargin: 14
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 8
        text: qsTr("preview \u2013 approximate")
        font.family: Theme.mono
        font.pixelSize: 10
        color: Theme.faint
    }
}
