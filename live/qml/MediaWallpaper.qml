import QtQuick
import QtMultimedia

Item {
    id: root
    property var source
    property string kind: "image"
    property string mode: "fill"
    property bool muted: true

    readonly property int imageFill: mode === "fit" ? Image.PreserveAspectFit
        : mode === "stretch" ? Image.Stretch
        : mode === "center" ? Image.Pad
        : mode === "tile" ? Image.Tile
        : Image.PreserveAspectCrop
    // VideoOutput has no centered/tiled mode: those fall back to fit.
    readonly property int videoFill: mode === "stretch" ? VideoOutput.Stretch
        : mode === "fill" ? VideoOutput.PreserveAspectCrop
        : VideoOutput.PreserveAspectFit

    function activate() {
        if (kind === "video") {
            loader.sourceComponent = videoComponent
        } else if (kind === "gif") {
            loader.sourceComponent = gifComponent
        } else {
            loader.sourceComponent = imageComponent
        }
    }

    Rectangle { anchors.fill: parent; color: "black" }
    Loader { id: loader; anchors.fill: parent }

    Component {
        id: videoComponent
        Item {
            MediaPlayer {
                id: player
                source: root.source
                loops: MediaPlayer.Infinite
                videoOutput: output
                audioOutput: AudioOutput { muted: root.muted }
                Component.onCompleted: play()
            }
            VideoOutput {
                id: output
                anchors.fill: parent
                fillMode: root.videoFill
            }
        }
    }
    Component {
        id: gifComponent
        AnimatedImage {
            source: root.source
            playing: true
            asynchronous: true
            cache: false
            fillMode: root.imageFill
        }
    }
    Component {
        id: imageComponent
        Image {
            source: root.source
            asynchronous: true
            cache: false
            // Never decode beyond what the display needs unless it is shown 1:1.
            sourceSize.width: root.mode === "center" || root.mode === "tile" ? 0 : root.width * 2
            fillMode: root.imageFill
        }
    }
}
