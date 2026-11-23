import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Layouts
import "Format.js" as Format

ColumnLayout {
    id: page
    spacing: 0

    property string sortKey: "cpu"
    property int pendingPid: 0
    property string pendingName: ""
    property int selectedPid: -1
    readonly property var rows: poll.result || []

    readonly property int colPid: 70
    readonly property int colCpu: 150
    readonly property int colMem: 90
    readonly property int colUser: 110
    readonly property int colStatus: 80
    readonly property int colAct: 32

    DaemonPoll {
        id: poll
        method: "processes.list"
        params: ({ sort: page.sortKey, limit: 300, filter: filter.text })
        interval: 2000
        active: page.visible
    }

    PageHeader {
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        title: qsTr("Processes")
        subtitle: poll.loaded
            ? qsTr("%1 shown  \u00b7  sorted by %2  \u00b7  refreshes every 2 s").arg(page.rows.length).arg(page.sortKey)
            : (daemon.connected ? qsTr("waiting for the daemon\u2026") : qsTr("the daemon is not running"))
        Button { text: qsTr("Refresh"); highlighted: true; onClicked: poll.refresh() }
    }

    ColumnLayout {
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        Layout.topMargin: 18
        Layout.bottomMargin: 28
        spacing: 14

        TextField {
            id: filter
            placeholderText: qsTr("Filter by name")
            Layout.fillWidth: true
            Accessible.name: qsTr("Filter processes")
        }
        ErrorNote { message: poll.error; Layout.fillWidth: true }

        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            color: Theme.bg1
            border.width: 1
            border.color: Theme.line
            radius: Theme.radius

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 1
                spacing: 0

                // Sort header
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: 32
                    color: Theme.bg2
                    Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 16
                        anchors.rightMargin: 16
                        spacing: 12
                        Repeater {
                            model: [
                                { key: "pid", title: qsTr("PID"), w: page.colPid, right: true },
                                { key: "name", title: qsTr("Name"), w: -1, right: false },
                                { key: "cpu", title: qsTr("CPU"), w: page.colCpu, right: true },
                                { key: "memory", title: qsTr("Memory"), w: page.colMem, right: true },
                                { key: "", title: qsTr("User"), w: page.colUser, right: false },
                                { key: "", title: qsTr("Status"), w: page.colStatus, right: false }
                            ]
                            delegate: AbstractButton {
                                id: head
                                readonly property bool current: page.sortKey === modelData.key
                                Layout.preferredWidth: modelData.w > 0 ? modelData.w : -1
                                Layout.fillWidth: modelData.w < 0
                                Layout.fillHeight: true
                                enabled: modelData.key !== ""
                                focusPolicy: modelData.key !== "" ? Qt.TabFocus : Qt.NoFocus
                                Accessible.name: qsTr("Sort by %1").arg(modelData.title)
                                contentItem: Text {
                                    text: modelData.title + (head.current ? (modelData.key === "name" || modelData.key === "pid" ? " \u25b2" : " \u25bc") : "")
                                    font.family: Theme.mono
                                    font.pixelSize: 11
                                    font.letterSpacing: 1
                                    font.capitalization: Font.AllUppercase
                                    color: head.current ? Theme.accent : (head.hovered && head.enabled ? Theme.text : Theme.faint)
                                    elide: Text.ElideRight
                                    verticalAlignment: Text.AlignVCenter
                                    horizontalAlignment: modelData.right ? Text.AlignRight : Text.AlignLeft
                                }
                                background: null
                                onClicked: page.sortKey = modelData.key
                            }
                        }
                        Item { Layout.preferredWidth: page.colAct }
                    }
                }

                ListView {
                    id: list
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: page.rows
                    reuseItems: true
                    currentIndex: -1
                    boundsBehavior: Flickable.StopAtBounds
                    ScrollBar.vertical: ScrollBar {}

                    Column {
                        anchors.centerIn: parent
                        spacing: 6
                        visible: list.count === 0 && poll.error === ""
                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: poll.loaded ? qsTr("No matching processes") : (daemon.connected ? qsTr("Loading\u2026") : qsTr("The daemon is not running"))
                            font.family: Theme.mono
                            font.pixelSize: 13
                            color: Theme.dim
                        }
                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            visible: poll.loaded
                            text: qsTr("Try a different filter.")
                            font.family: Theme.mono
                            font.pixelSize: 11
                            color: Theme.faint
                        }
                    }

                    delegate: ItemDelegate {
                        id: row
                        width: ListView.view.width
                        height: 36
                        padding: 0
                        leftPadding: 16
                        rightPadding: 16
                        readonly property int pid: modelData.pid
                        readonly property bool selected: page.selectedPid === modelData.pid
                        Accessible.name: qsTr("%1, pid %2").arg(modelData.name).arg(modelData.pid)
                        background: Rectangle {
                            color: row.selected || row.hovered || row.visualFocus ? Theme.bg2 : "transparent"
                            Rectangle { visible: row.selected; width: 2; height: parent.height; color: Theme.accent }
                            Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line; opacity: 0.5 }
                        }
                        contentItem: RowLayout {
                            spacing: 12
                            Text { text: modelData.pid; font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim; Layout.preferredWidth: page.colPid; horizontalAlignment: Text.AlignRight }
                            Text { text: modelData.name; font.family: Theme.sans; font.pixelSize: 13; color: Theme.text; Layout.fillWidth: true; elide: Text.ElideRight }
                            RowLayout {
                                Layout.preferredWidth: page.colCpu
                                Layout.minimumWidth: page.colCpu
                                Layout.maximumWidth: page.colCpu
                                spacing: 10
                                Rectangle {
                                    Layout.preferredWidth: page.colCpu - 62
                                    Layout.minimumWidth: page.colCpu - 62
                                    Layout.maximumWidth: page.colCpu - 62
                                    height: 4
                                    color: Theme.line
                                    Rectangle {
                                        width: parent.width * Math.min(1, (modelData.cpu_percent || 0) / 100)
                                        height: parent.height
                                        color: Theme.level(modelData.cpu_percent || 0, 40, 80)
                                    }
                                }
                                Text { text: Format.percent(modelData.cpu_percent); font.family: Theme.mono; font.pixelSize: 12; color: Theme.text; Layout.preferredWidth: 52; horizontalAlignment: Text.AlignRight }
                            }
                            Text { text: Format.bytes(modelData.memory); font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim; Layout.preferredWidth: page.colMem; horizontalAlignment: Text.AlignRight }
                            Text { text: modelData.user || ""; font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim; Layout.preferredWidth: page.colUser; elide: Text.ElideRight }
                            Text { text: modelData.status || ""; font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint; Layout.preferredWidth: page.colStatus; elide: Text.ElideRight }
                            ToolButton {
                                text: "\u22ef"
                                Layout.preferredWidth: page.colAct
                                Layout.preferredHeight: 28
                                Accessible.name: qsTr("Actions for %1").arg(modelData.name)
                                onClicked: { page.selectedPid = row.pid; menu.popup() }
                            }
                        }
                        onClicked: page.selectedPid = row.pid
                        TapHandler { acceptedButtons: Qt.RightButton; onTapped: { page.selectedPid = row.pid; menu.popup() } }
                        Keys.onReturnPressed: menu.popup()

                        Menu {
                            id: menu
                            MenuItem {
                                text: qsTr("Terminate...")
                                onTriggered: page.askKill(modelData, false)
                            }
                            MenuItem {
                                text: qsTr("Force kill...")
                                onTriggered: page.askKill(modelData, true)
                            }
                            MenuSeparator {}
                            Menu {
                                title: qsTr("Priority")
                                Repeater {
                                    model: [
                                        { id: "low", title: qsTr("Low") },
                                        { id: "normal", title: qsTr("Normal") },
                                        { id: "high", title: qsTr("High") }
                                    ]
                                    delegate: MenuItem {
                                        text: modelData.title
                                        onTriggered: Api.call("processes.set_priority", { pid: row.pid, priority: modelData.id })
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    function askKill(proc, force) {
        pendingPid = proc.pid
        pendingName = proc.name
        forceBox.checked = force
        confirm.open()
    }

    Dialog {
        id: confirm
        title: qsTr("Terminate process?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        ColumnLayout {
            spacing: 10
            Text {
                text: qsTr("Terminate %1 (pid %2)?").arg(page.pendingName).arg(page.pendingPid)
                font.family: Theme.sans
                font.pixelSize: 13
                color: Theme.text
            }
            CheckBox { id: forceBox; text: qsTr("Force (kill immediately)") }
        }
        onAccepted: Api.call("processes.kill", { pid: page.pendingPid, force: forceBox.checked }, () => poll.refresh())
    }
}
