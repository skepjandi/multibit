import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// GraphicEQ points: one vertical slider per point (up to 48) and the points as editable text.
ColumnLayout {
    id: fields
    property var item: ({})
    property string pointsError: ""
    signal patch(var values)

    readonly property var points: item.points || []
    readonly property real range: L.bandRange(points)
    spacing: 8

    ScrollView {
        id: bands
        visible: fields.points.length > 0 && fields.points.length <= 48
        Layout.fillWidth: true
        implicitHeight: 160
        contentWidth: bandRow.implicitWidth
        clip: true
        ScrollBar.vertical.policy: ScrollBar.AlwaysOff

        Row {
            id: bandRow
            spacing: 2
            Repeater {
                model: fields.points.length
                delegate: Item {
                    id: band
                    required property int index
                    readonly property var point: fields.points[index] || [0, 0]
                    width: 40
                    height: 150
                    Text {
                        id: gainText
                        anchors.top: parent.top
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: L.dbLabel(band.point[1], 1)
                        font.family: Theme.mono
                        font.pixelSize: 9
                        color: Theme.dim
                    }
                    EqBandSlider {
                        anchors.top: gainText.bottom
                        anchors.bottom: freqText.top
                        anchors.horizontalCenter: parent.horizontalCenter
                        from: -fields.range
                        to: fields.range
                        source: band.point[1]
                        name: qsTr("Gain at %1 Hz").arg(L.fmt(band.point[0]))
                        onMoved: fields.patch({ points: L.setBandGain(fields.points, band.index, value) })
                    }
                    Text {
                        id: freqText
                        anchors.bottom: parent.bottom
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: L.freqLabel(band.point[0])
                        font.family: Theme.mono
                        font.pixelSize: 9
                        color: Theme.faint
                    }
                }
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 8
        EqTextField {
            Layout.fillWidth: true
            label: qsTr("Points")
            value: L.pointsText(fields.points)
            placeholder: qsTr("25 6; 1000 0; 16000 -3")
            tip: qsTr("Frequency in Hz and gain in dB, pairs separated by semicolons")
            onEdited: text => {
                const parsed = L.parsePoints(text)
                fields.pointsError = parsed.error
                if (parsed.error === "" && parsed.points.length > 0)
                    fields.patch({ points: parsed.points })
            }
        }
        Button {
            text: qsTr("31 bands")
            Accessible.name: qsTr("Resample to 31 one-third-octave bands")
            onClicked: fields.patch({ points: L.resampleIso(fields.points) })
        }
    }
    ErrorNote { message: fields.pointsError; Layout.fillWidth: true }
}
