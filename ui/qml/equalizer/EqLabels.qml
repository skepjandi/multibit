import QtQuick

// Translated names for editor item kinds (qsTr needs literals, so they live here, not in the JS).
QtObject {
    function kind(k) {
        switch (k) {
        case "preamp": return qsTr("Preamp")
        case "filter": return qsTr("Filter")
        case "graphic_eq": return qsTr("Graphic EQ")
        case "delay": return qsTr("Delay")
        case "copy": return qsTr("Copy")
        case "convolution": return qsTr("Convolution")
        case "include": return qsTr("Include")
        case "device": return qsTr("Device")
        case "channel": return qsTr("Channel")
        case "stage": return qsTr("Stage")
        case "eval": return qsTr("Eval")
        case "if": return qsTr("If")
        case "else_if": return qsTr("Else if")
        case "else": return qsTr("Else")
        case "end_if": return qsTr("End if")
        case "vst": return qsTr("VST plugin")
        case "loudness": return qsTr("Loudness")
        case "comment": return qsTr("Comment")
        default: return qsTr("Raw line")
        }
    }
}
