import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import "Format.js" as Format

ColumnLayout {
    id: page
    spacing: 0

    property string stateFilter: ""
    property string addError: ""
    property var pendingRemove: null
    readonly property var settings: settingsPoll.result || ({})
    readonly property var rows: {
        const all = (poll.result || []).slice()
        all.sort((a, b) => b.created_at - a.created_at)
        return stateFilter === "" ? all : all.filter(d => d.state === stateFilter)
    }
    readonly property real totalSpeed: (poll.result || []).reduce((acc, d) => acc + (d.state === "downloading" || d.state === "seeding" ? d.speed : 0), 0)

    DaemonPoll { id: poll; method: "downloads.list"; interval: 1000; active: page.visible }
    DaemonPoll { id: settingsPoll; method: "downloads.settings"; interval: 5000; active: page.visible }

    function refreshAll() { poll.refresh(); settingsPoll.refresh() }
    function act(method, id) { Api.call(method, { id: id }, () => poll.refresh()) }

    function stateColor(state) {
        switch (state) {
        case "completed": return Theme.ok
        case "seeding": return Theme.ok
        case "failed": return Theme.bad
        case "paused": return Theme.warn
        default: return Theme.accent
        }
    }
    function stateText(state) {
        switch (state) {
        case "queued": return qsTr("Queued")
        case "downloading": return qsTr("Downloading")
        case "paused": return qsTr("Paused")
        case "completed": return qsTr("Completed")
        case "failed": return qsTr("Failed")
        case "seeding": return qsTr("Seeding")
        default: return state
        }
    }

    // Compact mono caption.
    component Caption: Text {
        font.family: Theme.mono
        font.pixelSize: 11
        font.weight: Font.Medium
        font.letterSpacing: 1.2
        font.capitalization: Font.AllUppercase
        color: Theme.dim
    }
    component Mono: Text {
        font.family: Theme.mono
        font.pixelSize: 12
        color: Theme.dim
    }

    readonly property var filterKeys: ["", "downloading", "paused", "completed", "failed", "seeding"]
    readonly property var filterNames: [qsTr("All"), qsTr("Downloading"), qsTr("Paused"), qsTr("Completed"), qsTr("Failed"), qsTr("Seeding")]
    property bool seeded: false

    // Fill the settings editors once the daemon reports them (and after Apply).
    function seedSettings() {
        const lim = page.settings.limit
        limitBox.checked = lim == null
        limitField.value = lim == null ? 1024 : Math.max(1, Math.round(lim / 1024))
        activeBox.value = page.settings.max_active || 3
    }
    Connections {
        target: settingsPoll
        function onUpdated() { if (!page.seeded) { page.seeded = true; page.seedSettings() } }
    }

    PageHeader {
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        title: qsTr("Downloads")
        subtitle: !daemon.connected ? qsTr("the daemon is not running")
            : qsTr("%1 shown  \u00b7  %2 total  \u00b7  \u2193 %3").arg(page.rows.length).arg((poll.result || []).length).arg(Format.rate(page.totalSpeed))
        Button {
            text: qsTr("Open folder")
            enabled: !!page.settings.default_dir
            Accessible.name: qsTr("Open downloads folder")
            onClicked: desktop.openFolder(page.settings.default_dir)
        }
        Button {
            text: qsTr("Add download")
            highlighted: true
            Accessible.name: qsTr("Add download")
            onClicked: { page.addError = ""; addDialog.open() }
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

        Card {
            title: qsTr("Limits")
            meta: page.settings.default_dir || ""
            Layout.fillWidth: true
            RowLayout {
                Layout.fillWidth: true
                spacing: 18
                Caption { text: qsTr("Speed") }
                CheckBox { id: limitBox; text: qsTr("Unlimited"); Accessible.name: qsTr("Unlimited speed") }
                SpinBox {
                    id: limitField
                    from: 1; to: 10000000; stepSize: 64; editable: true
                    enabled: !limitBox.checked
                    Accessible.name: qsTr("Speed limit in kilobytes per second")
                }
                Mono { text: qsTr("KB/s") }
                Rectangle { width: 1; Layout.preferredHeight: 22; color: Theme.line }
                Caption { text: qsTr("Max active") }
                SpinBox { id: activeBox; from: 1; to: 64; editable: true; Accessible.name: qsTr("Max active downloads") }
                Item { Layout.fillWidth: true }
                Button {
                    text: qsTr("Apply")
                    Accessible.name: qsTr("Apply download limits")
                    onClicked: {
                        Api.call("downloads.set_limit", { bytes_per_sec: limitBox.checked ? null : limitField.value * 1024 },
                                 () => Api.call("downloads.set_max_active", { count: activeBox.value }, () => page.refreshAll()))
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 14
            Caption { text: qsTr("Filter") }
            RowLayout {
                spacing: -1
                Accessible.name: qsTr("Filter by state")
                Repeater {
                    model: page.filterNames
                    delegate: Button {
                        id: seg
                        readonly property bool isCurrent: page.stateFilter === page.filterKeys[index]
                        text: modelData
                        implicitWidth: 100
                        Accessible.name: qsTr("Show %1").arg(modelData)
                        Accessible.checked: isCurrent
                        onClicked: page.stateFilter = page.filterKeys[index]
                        background: Rectangle {
                            implicitHeight: 28
                            radius: Theme.radius
                            color: seg.isCurrent ? Qt.alpha(Theme.accent, 0.14) : seg.hovered ? Theme.bg2 : "transparent"
                            border.width: 1
                            border.color: seg.visualFocus || seg.isCurrent ? Theme.accent : Theme.line2
                            z: seg.isCurrent ? 1 : 0
                        }
                        contentItem: Text {
                            text: seg.text
                            font: seg.font
                            color: seg.isCurrent ? Theme.accent : Theme.text
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                    }
                }
            }
            Item { Layout.fillWidth: true }
        }

        ErrorNote { message: poll.error; Layout.fillWidth: true }

        Frame {
            Layout.fillWidth: true
            Layout.fillHeight: true
            padding: 0
            ListView {
                id: list
                anchors.fill: parent
                anchors.margins: 1
                clip: true
                spacing: 0
                model: page.rows
                ScrollBar.vertical: ScrollBar {}

                ColumnLayout {
                    anchors.centerIn: parent
                    visible: list.count === 0 && poll.error === ""
                    spacing: 8
                    Text {
                        Layout.alignment: Qt.AlignHCenter
                        text: !daemon.connected ? qsTr("THE DAEMON IS NOT RUNNING")
                            : !poll.loaded ? qsTr("LOADING\u2026")
                            : page.stateFilter !== "" ? qsTr("NOTHING MATCHES THIS FILTER")
                            : qsTr("NO DOWNLOADS YET")
                        font.family: Theme.mono
                        font.pixelSize: 14
                        font.letterSpacing: 1.5
                        color: Theme.dim
                    }
                    Text {
                        visible: poll.loaded && page.stateFilter === ""
                        Layout.alignment: Qt.AlignHCenter
                        text: qsTr("Paste a link, magnet or .torrent path with Add download.")
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: Theme.faint
                    }
                    Button {
                        visible: poll.loaded && page.stateFilter === ""
                        Layout.alignment: Qt.AlignHCenter
                        text: qsTr("Add download")
                        onClicked: { page.addError = ""; addDialog.open() }
                    }
                }

                delegate: ItemDelegate {
                    id: item
                    readonly property var d: modelData
                    readonly property real frac: Format.fraction(d.downloaded, d.total)
                    readonly property real eta: Format.etaSeconds(d.total, d.downloaded, d.speed)
                    readonly property bool live: d.state === "downloading" || d.state === "seeding"
                    readonly property bool active: d.state === "downloading" || d.state === "queued"
                    property bool showFiles: false
                    width: ListView.view.width
                    implicitHeight: rowCol.implicitHeight + 24
                    padding: 0
                    leftPadding: 16
                    rightPadding: 16
                    hoverEnabled: true
                    Accessible.name: qsTr("%1, %2").arg(d.filename).arg(page.stateText(d.state))
                    onClicked: showFiles = !showFiles
                    background: Rectangle {
                        color: item.hovered || item.visualFocus ? Theme.bg2 : "transparent"
                        Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
                    }
                    contentItem: ColumnLayout {
                        id: rowCol
                        spacing: 8
                        RowLayout {
                            spacing: 10
                            Text {
                                text: item.d.filename || item.d.url
                                font.family: Theme.sans
                                font.pixelSize: 14
                                font.weight: Font.Medium
                                color: Theme.text
                                elide: Text.ElideMiddle
                                Layout.fillWidth: true
                            }
                            Badge { text: item.d.kind === "torrent" ? qsTr("torrent") : qsTr("http"); tone: Theme.dim }
                            Badge { text: page.stateText(item.d.state); tone: page.stateColor(item.d.state) }
                            Button {
                                visible: item.d.state === "downloading" || item.d.state === "queued" || item.d.state === "seeding"
                                text: qsTr("Pause")
                                Accessible.name: qsTr("Pause %1").arg(item.d.filename)
                                onClicked: page.act("downloads.pause", item.d.id)
                            }
                            Button {
                                visible: item.d.state === "paused" || item.d.state === "failed"
                                text: qsTr("Resume")
                                Accessible.name: qsTr("Resume %1").arg(item.d.filename)
                                onClicked: page.act("downloads.resume", item.d.id)
                            }
                            Button {
                                visible: item.d.state !== "completed" && item.d.state !== "failed" && item.d.state !== "seeding"
                                text: qsTr("Cancel")
                                Accessible.name: qsTr("Cancel %1").arg(item.d.filename)
                                onClicked: page.act("downloads.cancel", item.d.id)
                            }
                            Button {
                                visible: !!item.d.path
                                text: qsTr("Folder")
                                Accessible.name: qsTr("Open folder of %1").arg(item.d.filename)
                                onClicked: desktop.openFolder(item.d.path)
                            }
                            Button {
                                text: qsTr("Remove")
                                Accessible.name: qsTr("Remove %1").arg(item.d.filename)
                                onClicked: { page.pendingRemove = item.d; deleteBox.checked = false; removeDialog.open() }
                            }
                        }
                        RowLayout {
                            spacing: 12
                            ProgressBar {
                                Layout.fillWidth: true
                                implicitHeight: 12
                                indeterminate: item.frac < 0 && item.d.state === "downloading"
                                value: item.d.state === "completed" ? 1 : Math.max(0, item.frac)
                                tone: item.d.state === "failed" ? Theme.bad
                                    : item.d.state === "completed" || item.d.state === "seeding" ? Theme.ok
                                    : item.d.state === "paused" ? Theme.warn : Theme.accent
                                Accessible.name: qsTr("Progress")
                            }
                            Mono {
                                text: item.d.state === "completed" ? "100%" : item.frac >= 0 ? Math.round(item.frac * 100) + "%" : "\u2013"
                                color: Theme.text
                                horizontalAlignment: Text.AlignRight
                                Layout.preferredWidth: 40
                            }
                        }
                        RowLayout {
                            spacing: 18
                            Mono {
                                text: item.d.total != null
                                    ? qsTr("%1 / %2").arg(Format.bytes(item.d.downloaded)).arg(Format.bytes(item.d.total))
                                    : Format.bytes(item.d.downloaded)
                            }
                            Mono {
                                visible: item.active && item.d.connections > 0
                                text: qsTr("%1 conn").arg(item.d.connections)
                                color: Theme.faint
                            }
                            Item { Layout.fillWidth: true }
                            Mono {
                                visible: item.live
                                text: "\u2193 " + Format.rate(item.d.speed)
                                color: Theme.text
                            }
                            Mono {
                                visible: item.d.state === "downloading" && item.eta >= 0
                                text: qsTr("ETA %1").arg(Format.duration(item.eta))
                            }
                        }
                        ErrorNote { message: item.d.error || ""; Layout.fillWidth: true }
                        Mono {
                            visible: !!item.d.files && item.d.files.length > 0 && !item.showFiles
                            text: qsTr("%1 files \u2013 click to show").arg(item.d.files ? item.d.files.length : 0)
                            color: Theme.faint
                            font.pixelSize: 11
                        }
                        Repeater {
                            model: item.showFiles && item.d.files ? item.d.files : []
                            delegate: RowLayout {
                                Layout.fillWidth: true
                                Layout.leftMargin: 12
                                Mono { text: modelData.path; elide: Text.ElideMiddle; Layout.fillWidth: true }
                                Mono { text: Format.bytes(modelData.size) }
                            }
                        }
                    }
                }
            }
        }
    }

    Dialog {
        id: addDialog
        title: qsTr("Add download")
        anchors.centerIn: Overlay.overlay
        modal: true
        width: Math.min(560, page.width - 32)
        standardButtons: Dialog.Ok | Dialog.Cancel
        onOpened: urlField.forceActiveFocus()
        onAccepted: {
            const url = urlField.text.trim()
            if (url === "")
                return
            const params = { url: url, connections: connBox.value }
            if (dirField.text.trim() !== "") params.dir = dirField.text.trim()
            if (nameField.text.trim() !== "") params.filename = nameField.text.trim()
            Api.call("downloads.add", params, function (result, error) {
                if (error === "") {
                    urlField.text = ""
                    nameField.text = ""
                    poll.refresh()
                }
            })
        }
        ColumnLayout {
            anchors.fill: parent
            spacing: 6
            Mono {
                text: qsTr("Paste a link, a magnet or a .torrent path.")
                color: Theme.faint
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                Layout.bottomMargin: 6
            }
            Caption { text: qsTr("URL, magnet link or .torrent path") }
            RowLayout {
                spacing: 8
                TextField {
                    id: urlField
                    Layout.fillWidth: true
                    placeholderText: "https://... / magnet:?xt=... / /path/file.torrent"
                    Accessible.name: qsTr("Download URL")
                }
                Button { text: qsTr("Torrent file..."); onClicked: torrentDialog.open() }
            }
            Caption { text: qsTr("Folder (optional)"); Layout.topMargin: 8 }
            TextField { id: dirField; Layout.fillWidth: true; placeholderText: page.settings.default_dir || ""; Accessible.name: qsTr("Folder") }
            Caption { text: qsTr("File name (optional)"); Layout.topMargin: 8 }
            TextField { id: nameField; Layout.fillWidth: true; Accessible.name: qsTr("File name") }
            RowLayout {
                Layout.topMargin: 8
                spacing: 12
                Caption { text: qsTr("Connections") }
                SpinBox { id: connBox; from: 1; to: 32; value: 8; editable: true; Accessible.name: qsTr("Connections") }
            }
        }
    }

    FileDialog {
        id: torrentDialog
        title: qsTr("Choose a .torrent file")
        nameFilters: [qsTr("Torrent files (*.torrent)"), qsTr("All files (*)")]
        onAccepted: urlField.text = decodeURIComponent(selectedFile.toString().replace(/^file:\/\/(\/(?=[A-Za-z]:))?/, ""))
    }

    Dialog {
        id: removeDialog
        title: qsTr("Remove download?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        ColumnLayout {
            Text {
                text: page.pendingRemove ? qsTr("Remove %1 from the list?").arg(page.pendingRemove.filename) : ""
                font.family: Theme.sans
                font.pixelSize: 14
                color: Theme.text
            }
            CheckBox { id: deleteBox; text: qsTr("Also delete the downloaded file") }
        }
        onAccepted: if (page.pendingRemove)
            Api.call("downloads.remove", { id: page.pendingRemove.id, delete_file: deleteBox.checked }, () => poll.refresh())
    }
}
