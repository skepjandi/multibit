import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// One configuration line in the list editor: indent, on/off, kind, the fields for that kind and
// the row actions. Edits go out as `patch(values)`; the document owns the data.
Rectangle {
    id: row

    property var item: ({})
    property int index: 0
    property int count: 0
    property int depth: 0
    property var diag: null            // { severity, message } for this line, or null
    property var catalog: ({})
    property var deviceNames: []
    property EqLabels labels: EqLabels {}

    signal patch(var values)
    signal move(int delta)
    signal remove()
    signal addBelow()

    readonly property string kind: L.normKind(item.kind || "raw")
    readonly property bool off: item.enabled === false
    readonly property var expressionTip: qsTr("Constants: %1\nFunctions: %2")
        .arg((catalog.constants || []).join(", ")).arg((catalog.functions || []).join(", "))

    implicitHeight: lay.implicitHeight + 14
    color: row.diag && row.diag.severity === "error" ? Qt.alpha(Theme.bad, 0.07) : "transparent"

    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.line }
    Rectangle {
        visible: row.diag !== null
        width: 2
        height: parent.height
        color: row.diag && row.diag.severity === "error" ? Theme.bad : Theme.warn
    }

    RowLayout {
        id: lay
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: 8
        anchors.rightMargin: 6
        spacing: 8

        Item { Layout.preferredWidth: row.depth * 20; Layout.preferredHeight: 1 }

        Item {
            Layout.preferredWidth: 46
            Layout.preferredHeight: 24
            Layout.alignment: Qt.AlignTop
            Switch {
                visible: L.isSwitchable(row.kind)
                anchors.centerIn: parent
                padding: 0
                checked: !row.off
                Accessible.name: qsTr("%1 enabled").arg(row.labels.kind(row.kind))
                onToggled: row.patch({ enabled: checked })
            }
        }

        Text {
            Layout.preferredWidth: 84
            Layout.alignment: Qt.AlignTop
            Layout.topMargin: 5
            text: row.labels.kind(row.kind)
            font.family: Theme.mono
            font.pixelSize: 10
            font.weight: Font.Medium
            font.letterSpacing: 1
            font.capitalization: Font.AllUppercase
            color: row.kind === "comment" || row.kind === "raw" ? Theme.faint : row.off ? Theme.faint : Theme.dim
            elide: Text.ElideRight
        }

        Loader {
            id: body
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignTop
            Layout.preferredHeight: item ? item.implicitHeight : 0
            Layout.minimumWidth: 160
            opacity: row.off ? 0.5 : 1
            sourceComponent: {
                switch (row.kind) {
                case "filter": return filterC
                case "graphic_eq": return graphicC
                case "vst": return vstC
                case "preamp": return preampC
                case "delay": return delayC
                case "loudness": return loudnessC
                case "copy": return copyC
                case "convolution":
                case "include": return pathC
                case "device": return deviceC
                case "channel": return channelC
                case "stage": return stageC
                case "eval":
                case "if":
                case "else_if": return expressionC
                case "else":
                case "end_if": return blockC
                case "comment": return commentC
                default: return rawC
                }
            }
        }

        RowLayout {
            Layout.alignment: Qt.AlignTop
            spacing: 0
            ToolButton { text: "\u2191"; enabled: row.index > 0; Accessible.name: qsTr("Move up"); onClicked: row.move(-1) }
            ToolButton { text: "\u2193"; enabled: row.index < row.count - 1; Accessible.name: qsTr("Move down"); onClicked: row.move(1) }
            ToolButton { text: "+"; Accessible.name: qsTr("Add a line below"); onClicked: row.addBelow() }
            ToolButton { text: "\u00d7"; Accessible.name: qsTr("Remove this line"); onClicked: row.remove() }
        }
    }

    Component {
        id: filterC
        EqFilterFields {
            width: body.width
            item: row.item
            catalog: row.catalog
            onPatch: values => row.patch(values)
        }
    }
    Component {
        id: graphicC
        EqGraphicFields {
            width: body.width
            item: row.item
            onPatch: values => row.patch(values)
        }
    }
    Component {
        id: vstC
        EqVstFields {
            width: body.width
            item: row.item
            onPatch: values => row.patch(values)
        }
    }
    Component {
        id: preampC
        EqNumField {
            label: qsTr("Gain"); unit: qsTr("dB")
            value: row.item.gain_db
            onEdited: v => row.patch({ gain_db: v })
        }
    }
    Component {
        id: delayC
        RowLayout {
            spacing: 10
            EqNumField {
                label: qsTr("Delay")
                value: row.item.value
                onEdited: v => row.patch({ value: v })
            }
            ComboBox {
                model: [qsTr("ms"), qsTr("samples")]
                currentIndex: row.item.unit === "samples" ? 1 : 0
                Accessible.name: qsTr("Delay unit")
                onActivated: index => row.patch({ unit: index === 1 ? "samples" : "ms" })
            }
            Item { Layout.fillWidth: true }
        }
    }
    Component {
        id: loudnessC
        Flow {
            spacing: 14
            EqNumField {
                label: qsTr("Reference"); unit: qsTr("phon")
                value: row.item.reference_phon
                onEdited: v => row.patch({ reference_phon: v })
            }
            EqNumField {
                label: qsTr("Strength"); unit: "%"
                value: row.item.strength_percent
                onEdited: v => row.patch({ strength_percent: v })
            }
        }
    }
    Component {
        id: copyC
        EqTextField {
            value: row.item.assignments || ""
            placeholder: qsTr("L=L+0.5*R R=0.0")
            tip: qsTr("Channel assignments, for example L=L+0.5*R R=0.0.\nChannels: %1").arg(L.channelNames(row.catalog).join(", "))
            onEdited: text => row.patch({ assignments: text })
        }
    }
    Component {
        id: pathC
        EqTextField {
            label: qsTr("Path")
            value: row.item.path || ""
            placeholder: row.kind === "include" ? qsTr("other-config.txt") : qsTr("impulse.wav")
            tip: qsTr("Relative paths are resolved against the configuration folder")
            onEdited: text => row.patch({ path: text })
        }
    }
    Component {
        id: deviceC
        EqTextField {
            value: row.item.patterns || ""
            placeholder: qsTr("all")
            separator: "; "
            hints: ["all"].concat(row.deviceNames)
            tip: qsTr("Device name patterns separated by semicolons; \"all\" matches every device")
            onEdited: text => row.patch({ patterns: text })
        }
    }
    Component {
        id: channelC
        EqTextField {
            value: row.item.channels || ""
            placeholder: qsTr("all")
            hints: L.channelNames(row.catalog)
            onEdited: text => row.patch({ channels: text })
        }
    }
    Component {
        id: stageC
        EqTextField {
            value: row.item.stages || ""
            placeholder: qsTr("post-mix")
            hints: row.catalog.stages || []
            onEdited: text => row.patch({ stages: text })
        }
    }
    Component {
        id: expressionC
        EqTextField {
            value: row.item.expression || ""
            placeholder: row.kind === "eval" ? qsTr("a = sampleRate / 2") : qsTr("sampleRate == 48000")
            tip: row.expressionTip
            onEdited: text => row.patch({ expression: text })
        }
    }
    Component {
        id: blockC
        Text {
            height: 24
            verticalAlignment: Text.AlignVCenter
            text: row.kind === "else" ? qsTr("otherwise") : qsTr("end of the block")
            font.family: Theme.mono
            font.pixelSize: 11
            color: Theme.faint
        }
    }
    Component {
        id: commentC
        EqTextField {
            label: "#"
            value: row.item.text || ""
            onEdited: text => row.patch({ text: text })
        }
    }
    Component {
        id: rawC
        EqTextField {
            value: row.item.text || ""
            placeholder: qsTr("blank line or text the editor does not understand")
            onEdited: text => row.patch({ text: text })
        }
    }
}
