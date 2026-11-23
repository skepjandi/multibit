import QtQuick

// Root item of one wallpaper window. `source` is a file URL for media or a scene id.
Item {
    id: root
    required property string kind
    required property var source
    required property string mode
    required property bool muted

    Loader {
        anchors.fill: parent
        source: root.kind === "scene" ? "SceneWallpaper.qml" : "MediaWallpaper.qml"
        onLoaded: {
            item.source = root.source
            item.kind = root.kind
            item.mode = root.mode
            item.muted = root.muted
            item.activate()
        }
    }
}
