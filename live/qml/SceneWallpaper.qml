import QtQuick

// Built-in shader scenes. A ~30 fps timer drives `time`; nothing renders in between.
Item {
    id: root
    property var source: "aurora"
    property string kind: "scene"
    property string mode: "fill"
    property bool muted: true

    function activate() {}

    property real time: 0
    Timer {
        interval: 33
        repeat: true
        running: true
        onTriggered: root.time += 0.033
    }

    ShaderEffect {
        anchors.fill: parent
        property real time: root.time
        property size resolution: Qt.size(width, height)
        fragmentShader: "qrc:/OpenWindowLive/shaders/" + root.source + ".frag.qsb"
    }
}
