import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: page
    spacing: 0

    readonly property var status: statusPoll.result || ({})
    readonly property var rows: poll.result || []
    property bool seeded: false

    DaemonPoll { id: poll; method: "clipboard.list"; params: ({ query: filter.text.trim(), limit: 500 }); interval: 1000; active: page.visible }
    DaemonPoll { id: statusPoll; method: "clipboard.status"; interval: 2000; active: page.visible }

    function refreshAll() { poll.refresh(); statusPoll.refresh() }
    function act(method, params) { Api.call(method, params, () => page.refreshAll()) }

    Connections {
        target: statusPoll
        function onUpdated() {
            if (!page.seeded) { page.seeded = true; limitBox.value = page.status.max_items || 200 }
        }
    }

    function age(ms) {
        const s = Math.max(0, Math.round((Date.now() - ms) / 1000))
        if (s < 60) return qsTr("%1 s ago").arg(s)
        if (s < 3600) return qsTr("%1 min ago").arg(Math.floor(s / 60))
        if (s < 86400) return qsTr("%1 h ago").arg(Math.floor(s / 3600))
        return qsTr("%1 d ago").arg(Math.floor(s / 86400))
    }

    PageHeader {
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        title: qsTr("Clipboard")
        subtitle: !daemon.connected ? qsTr("the daemon is not running")
            : page.status.paused ? qsTr("paused  \u00b7  %1 entries").arg(page.status.count || 0)
            : qsTr("recording  \u00b7  %1 entries  \u00b7  %2 pinned").arg(page.status.count || 0).arg(page.status.pinned || 0)
        Button {
            text: page.status.paused ? qsTr("Resume") : qsTr("Pause")
            Accessible.name: page.status.paused ? qsTr("Resume recording the clipboard") : qsTr("Pause recording the clipboard")
            onClicked: page.act("clipboard.pause", { paused: !page.status.paused })
        }
        Button {
            text: qsTr("Clear")
            Accessible.name: qsTr("Clear clipboard history")
            enabled: (page.status.count || 0) > (page.status.pinned || 0)
            onClicked: clearDialog.open()
        }
    }

    ColumnLayout {
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        Layout.topMargin: 22
        Layout.bottomMargin: 28
        spacing: 14

        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            TextField {
                id: filter
                Layout.fillWidth: true
                placeholderText: qsTr("Search copied text")
                Accessible.name: qsTr("Search clipboard history")
            }
            Text { text: qsTr("KEEP"); font.family: Theme.mono; font.pixelSize: 11; font.letterSpacing: 1.2; color: Theme.dim }
            SpinBox { id: limitBox; from: 1; to: 5000; editable: true; Accessible.name: qsTr("Maximum unpinned entries") }
            Button {
                text: qsTr("Apply")
                Accessible.name: qsTr("Apply history size")
                onClicked: page.act("clipboard.set_limit", { max_items: limitBox.value })
            }
        }

        ErrorNote { message: page.status.backend_error || page.status.store_error || poll.error; Layout.fillWidth: true }

        Frame {
            Layout.fillWidth: true
            Layout.fillHeight: true
            padding: 0
            ListView {
                id: list
                anchors.fill: parent
                anchors.margins: 1
                clip: true
                model: page.rows
                ScrollBar.vertical: ScrollBar {}

                Text {
                    anchors.centerIn: parent
                    visible: list.count === 0 && poll.error === ""
                    text: !daemon.connected ? qsTr("THE DAEMON IS NOT RUNNING")
                        : !poll.loaded ? qsTr("LOADING\u2026")
                        : filter.text !== "" ? qsTr("NOTHING MATCHES")
                        : qsTr("COPY SOMETHING AND IT SHOWS UP HERE")
                    font.family: Theme.mono
                    font.pixelSize: 14
                    font.letterSpacing: 1.5
                    color: Theme.dim
                }

                delegate: ItemDelegate {
                    id: item
                    readonly property var e: modelData
                    width: ListView.view.width
                    implicitHeight: 52
                    padding: 0
                    leftPadding: 16
                    rightPadding: 16
                    hoverEnabled: true
                    Accessible.name: qsTr("Copy: %1").arg(e.preview)
                    onClicked: page.act("clipboard.copy", { id: e.id })
                    background: Rectangle {
                        color: item.hovered || item.visualFocus ? Theme.bg2 : "transparent"
                        Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
                    }
                    contentItem: RowLayout {
                        spacing: 10
                        Badge { visible: item.e.pinned; text: qsTr("pinned"); tone: Theme.accent }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Text {
                                Layout.fillWidth: true
                                // One line: collapse whitespace so multi-line copies stay readable.
                                text: item.e.preview.replace(/\s+/g, " ")
                                elide: Text.ElideRight
                                font.family: Theme.mono
                                font.pixelSize: 13
                                color: Theme.text
                            }
                            Text {
                                text: qsTr("%1 chars  \u00b7  %2").arg(item.e.length).arg(page.age(item.e.copied_at))
                                font.family: Theme.mono
                                font.pixelSize: 11
                                color: Theme.faint
                            }
                        }
                        Button {
                            text: item.e.pinned ? qsTr("Unpin") : qsTr("Pin")
                            flat: true
                            Accessible.name: item.e.pinned ? qsTr("Unpin entry") : qsTr("Pin entry")
                            onClicked: page.act("clipboard.pin", { id: item.e.id, pinned: !item.e.pinned })
                        }
                        Button {
                            text: qsTr("Delete")
                            flat: true
                            Accessible.name: qsTr("Delete entry")
                            onClicked: page.act("clipboard.remove", { id: item.e.id })
                        }
                    }
                }
            }
        }
    }

    Dialog {
        id: clearDialog
        title: qsTr("Clear clipboard history?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        ColumnLayout {
            spacing: 10
            Text {
                text: qsTr("Every entry is deleted.")
                font.family: Theme.sans
                font.pixelSize: 13
                color: Theme.text
            }
            CheckBox { id: keepPinned; checked: true; text: qsTr("Keep pinned entries") }
        }
        onAccepted: page.act("clipboard.clear", { keep_pinned: keepPinned.checked })
    }
}
