import QtQuick
import QtQuick.Controls
import OWStyle
import "EqualizerLogic.js" as L

// Pick the kind of line to insert; `picked(kind)` fires once.
Menu {
    id: menu
    signal picked(string kind)
    property EqLabels labels: EqLabels {}

    Repeater {
        model: L.ADDABLE
        delegate: MenuItem {
            required property string modelData
            text: menu.labels.kind(modelData)
            onTriggered: menu.picked(modelData)
        }
    }
}
