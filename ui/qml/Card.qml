import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// A bordered instrument panel: tiny mono caption with an accent pip, optional right-aligned
// `meta` text, then the content.
Frame {
    id: card
    property string title
    property string meta
    default property alias content: body.data
    padding: 0
    Accessible.role: Accessible.Grouping
    Accessible.name: card.title

    contentItem: ColumnLayout {
        spacing: 0
        Rectangle {
            visible: card.title !== ""
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignTop
            implicitHeight: 34
            color: Theme.bg2
            Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 14
                anchors.rightMargin: 14
                spacing: 8
                Rectangle { width: 6; height: 6; color: Theme.accent }
                Text {
                    text: card.title
                    font.family: Theme.mono
                    font.pixelSize: 11
                    font.weight: Font.Medium
                    font.letterSpacing: 1.2
                    font.capitalization: Font.AllUppercase
                    color: Theme.dim
                    elide: Text.ElideRight
                    Layout.fillWidth: true
                }
                Text {
                    visible: card.meta !== ""
                    text: card.meta
                    font.family: Theme.mono
                    font.pixelSize: 11
                    color: Theme.faint
                }
            }
        }
        // The spacer after the content soaks up spare height so a stretched card keeps its
        // header and content pinned to the top instead of centering them.
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.margins: 14
            spacing: 8
            ColumnLayout {
                id: body
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                spacing: 8
            }
            Item { Layout.fillHeight: true; Layout.fillWidth: true }
        }
    }
}
