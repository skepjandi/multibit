import QtQuick
import OWStyle

// Glue between the C++ tray (context property `tray`) and the window / daemon.
Item {
    id: glue
    property var window
    property bool tilingEnabled: false

    onTilingEnabledChanged: tray.tilingEnabled = tilingEnabled

    Connections {
        target: tray
        function onToggleTilingRequested() { Api.call("tiling.enable", { enabled: !glue.tilingEnabled }) }
        function onShowRequested() { glue.window.show(); glue.window.raise(); glue.window.requestActivate() }
        function onQuitRequested() { Qt.quit() }
    }
}
