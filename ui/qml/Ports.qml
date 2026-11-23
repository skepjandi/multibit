import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: page
    spacing: 0

    property int pendingPid: 0
    property int pendingPort: 0
    property string pendingName: ""
    property bool pendingPortMode: false
    property var found: []
    property string findError: ""
    property bool findDone: false

    readonly property int colPort: 70
    readonly property int colProto: 56
    readonly property int colAddr: 190
    readonly property int colPid: 70
    readonly property int colAct: 64

    readonly property var rows: {
        const q = filter.text.trim().toLowerCase()
        const all = poll.result || []
        if (q === "")
            return all
        return all.filter(p => String(p.port).indexOf(q) >= 0
            || String(p.pid).indexOf(q) >= 0
            || (p.process_name || "").toLowerCase().indexOf(q) >= 0
            || (p.address || "").toLowerCase().indexOf(q) >= 0)
    }

    DaemonPoll { id: poll; method: "ports.list"; interval: 2000; active: page.visible }

    function find() {
        const port = parseInt(portField.text)
        if (isNaN(port) || port <= 0 || port > 65535) {
            findError = qsTr("Enter a port between 1 and 65535.")
            findDone = false
            return
        }
        findError = ""
        Api.call("ports.find", { port: port }, function (result, error) {
            findError = error
            found = error === "" && Array.isArray(result) ? result : []
            findDone = error === ""
        })
    }

    PageHeader {
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        title: qsTr("Ports")
        subtitle: poll.loaded
            ? qsTr("%1 listening sockets  \u00b7  refreshes every 2 s").arg((poll.result || []).length)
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

        Card {
            title: qsTr("Find by port")
            meta: qsTr("who is listening on a specific port")
            Layout.fillWidth: true
            RowLayout {
                Layout.fillWidth: true
                spacing: 10
                TextField {
                    id: portField
                    Layout.preferredWidth: 120
                    inputMethodHints: Qt.ImhDigitsOnly
                    validator: IntValidator { bottom: 1; top: 65535 }
                    placeholderText: qsTr("e.g. 8080")
                    Accessible.name: qsTr("Port number")
                    onAccepted: page.find()
                }
                Button { text: qsTr("Find"); onClicked: page.find() }
                Button {
                    text: qsTr("Kill everything on this port...")
                    visible: page.findDone && page.found.length > 0
                    onClicked: {
                        page.pendingPortMode = true
                        page.pendingPort = parseInt(portField.text)
                        confirm.open()
                    }
                }
                Text {
                    visible: page.findDone && page.found.length === 0
                    text: qsTr("Nothing is listening on port %1.").arg(portField.text)
                    font.family: Theme.mono
                    font.pixelSize: 12
                    color: Theme.dim
                }
                Item { Layout.fillWidth: true }
            }
            Repeater {
                model: page.findDone ? page.found : []
                delegate: Text {
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    font.family: Theme.mono
                    font.pixelSize: 12
                    color: Theme.text
                    text: qsTr("%1 %2:%3 - %4 (pid %5)").arg(modelData.protocol).arg(modelData.address)
                        .arg(modelData.port).arg(modelData.process_name).arg(modelData.pid)
                }
            }
            ErrorNote { message: page.findError; Layout.fillWidth: true }
        }

        TextField {
            id: filter
            placeholderText: qsTr("Filter by port, process, pid or address")
            Layout.fillWidth: true
            Accessible.name: qsTr("Filter ports")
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
                                { title: qsTr("Port"), w: page.colPort, right: true },
                                { title: qsTr("Proto"), w: page.colProto, right: false },
                                { title: qsTr("Address"), w: page.colAddr, right: false },
                                { title: qsTr("Process"), w: -1, right: false },
                                { title: qsTr("PID"), w: page.colPid, right: true },
                                { title: "", w: page.colAct, right: false }
                            ]
                            delegate: Text {
                                Layout.preferredWidth: modelData.w > 0 ? modelData.w : -1
                                Layout.fillWidth: modelData.w < 0
                                text: modelData.title
                                font.family: Theme.mono
                                font.pixelSize: 11
                                font.letterSpacing: 1
                                font.capitalization: Font.AllUppercase
                                color: Theme.faint
                                horizontalAlignment: modelData.right ? Text.AlignRight : Text.AlignLeft
                            }
                        }
                    }
                }

                ListView {
                    id: list
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: page.rows
                    boundsBehavior: Flickable.StopAtBounds
                    ScrollBar.vertical: ScrollBar {}

                    Column {
                        anchors.centerIn: parent
                        spacing: 6
                        visible: list.count === 0 && poll.error === ""
                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: poll.loaded ? qsTr("No listening sockets") : (daemon.connected ? qsTr("Loading\u2026") : qsTr("The daemon is not running"))
                            font.family: Theme.mono
                            font.pixelSize: 13
                            color: Theme.dim
                        }
                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            visible: poll.loaded && filter.text !== ""
                            text: qsTr("Try a different filter.")
                            font.family: Theme.mono
                            font.pixelSize: 11
                            color: Theme.faint
                        }
                    }

                    delegate: ItemDelegate {
                        id: row
                        width: ListView.view.width
                        height: 38
                        padding: 0
                        leftPadding: 16
                        rightPadding: 16
                        Accessible.name: qsTr("Port %1, %2").arg(modelData.port).arg(modelData.process_name)
                        background: Rectangle {
                            color: row.hovered || row.visualFocus ? Theme.bg2 : "transparent"
                            Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line; opacity: 0.5 }
                        }
                        contentItem: RowLayout {
                            spacing: 12
                            Text { text: modelData.port; font.family: Theme.mono; font.pixelSize: 13; font.weight: Font.Medium; color: Theme.text; Layout.preferredWidth: page.colPort; horizontalAlignment: Text.AlignRight }
                            Item {
                                Layout.preferredWidth: page.colProto
                                implicitHeight: 20
                                Badge {
                                    text: modelData.protocol
                                    tone: String(modelData.protocol).toLowerCase().indexOf("udp") === 0 ? Theme.accent : Theme.ok
                                }
                            }
                            Text { text: modelData.address; font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim; Layout.preferredWidth: page.colAddr; elide: Text.ElideRight }
                            Text { text: modelData.process_name; font.family: Theme.sans; font.pixelSize: 13; color: Theme.text; Layout.fillWidth: true; elide: Text.ElideRight }
                            Text { text: modelData.pid; font.family: Theme.mono; font.pixelSize: 12; color: Theme.dim; Layout.preferredWidth: page.colPid; horizontalAlignment: Text.AlignRight }
                            Button {
                                text: qsTr("Kill")
                                flat: true
                                Layout.preferredWidth: page.colAct
                                Layout.preferredHeight: 28
                                Accessible.name: qsTr("Kill %1").arg(modelData.process_name)
                                onClicked: {
                                    page.pendingPortMode = false
                                    page.pendingPid = modelData.pid
                                    page.pendingName = modelData.process_name
                                    confirm.open()
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Dialog {
        id: confirm
        title: qsTr("Terminate?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        ColumnLayout {
            spacing: 10
            Text {
                text: page.pendingPortMode
                    ? qsTr("Terminate every process listening on port %1?").arg(page.pendingPort)
                    : qsTr("Terminate %1 (pid %2)?").arg(page.pendingName).arg(page.pendingPid)
                font.family: Theme.sans
                font.pixelSize: 13
                color: Theme.text
            }
            CheckBox { id: forceBox; visible: page.pendingPortMode; text: qsTr("Force (kill immediately)") }
        }
        onAccepted: {
            const done = () => { poll.refresh(); if (page.pendingPortMode) page.find() }
            if (page.pendingPortMode)
                Api.call("ports.kill_port", { port: page.pendingPort, force: forceBox.checked }, done)
            else
                Api.call("ports.kill", { pid: page.pendingPid }, done)
        }
    }
}
