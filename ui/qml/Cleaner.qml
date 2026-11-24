import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Layouts
import "Format.js" as Format

ColumnLayout {
    id: page
    spacing: 0

    property var items: []
    property var selected: ({})
    property bool scanning: false
    property bool scanned: false
    property bool cleaning: false
    property string scanError: ""
    property string result: ""
    property var analysis: null
    property string analyzeError: ""
    property bool analyzing: false

    readonly property var groupKeys: ["", "system", "browser", "developer", "project", "installer"]
    readonly property var groupNames: [qsTr("Everyday (system, browser, developer)"), qsTr("System"), qsTr("Browser"),
        qsTr("Developer caches"), qsTr("Project build output"), qsTr("Installers")]
    readonly property int selectedCount: Object.keys(selected).filter(k => selected[k]).length
    readonly property real selectedBytes: items.reduce((sum, i) => sum + (selected[i.id] ? i.bytes : 0), 0)
    readonly property real totalBytes: items.reduce((sum, i) => sum + i.bytes, 0)

    function scan() {
        const key = groupKeys[groupBox.currentIndex]
        const groups = key === "" ? ["system", "browser", "developer"] : [key]
        scanning = true
        scanError = ""
        result = ""
        Api.call("clean.scan", { groups: groups }, function (r, error) {
            scanning = false
            scanError = error
            scanned = error === ""
            items = error === "" && Array.isArray(r) ? r : []
            // Project output and installers are never pre-selected: review them first.
            const sel = {}
            for (const i of items)
                sel[i.id] = i.group !== "project" && i.group !== "installer"
            selected = sel
        })
    }

    function toggle(id, on) {
        const sel = Object.assign({}, selected)
        sel[id] = on
        selected = sel
    }

    function clean() {
        const ids = items.filter(i => selected[i.id]).map(i => i.id)
        cleaning = true
        Api.call("clean.run", { ids: ids, dry_run: false }, function (r, error) {
            cleaning = false
            if (error !== "") {
                scanError = error
                return
            }
            const failures = r.items.reduce((n, i) => n + i.failures, 0)
            result = qsTr("Freed %1.").arg(Format.bytes(r.freed_bytes))
                + (failures > 0 ? " " + qsTr("%1 entries were in use or protected and were kept.").arg(failures) : "")
            scan()
        })
    }

    function analyze() {
        analyzing = true
        analyzeError = ""
        const params = pathField.text.trim() === "" ? {} : { path: pathField.text.trim() }
        Api.call("disk.analyze", params, function (r, error) {
            analyzing = false
            analyzeError = error
            analysis = error === "" ? r : null
        })
    }

    PageHeader {
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        title: qsTr("Cleaner")
        subtitle: !daemon.connected ? qsTr("the daemon is not running")
            : scanned ? qsTr("%1 items  \u00b7  %2 reclaimable").arg(items.length).arg(Format.bytes(totalBytes))
            : qsTr("scan first; nothing is deleted until you confirm")
        ComboBox { id: groupBox; model: page.groupNames; enabled: !page.scanning; Accessible.name: qsTr("What to scan") }
        Button {
            text: page.scanning ? qsTr("Scanning\u2026") : qsTr("Scan")
            highlighted: true
            enabled: daemon.connected && !page.scanning && !page.cleaning
            onClicked: page.scan()
        }
    }

    ColumnLayout {
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        Layout.topMargin: 18
        Layout.bottomMargin: 28
        spacing: 14

        ErrorNote { message: page.scanError; Layout.fillWidth: true }
        Text {
            visible: page.result !== ""
            text: page.result
            font.family: Theme.mono
            font.pixelSize: 12
            color: Theme.ok
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.minimumHeight: 160
            color: Theme.bg1
            border.width: 1
            border.color: Theme.line
            radius: Theme.radius

            ListView {
                id: list
                anchors.fill: parent
                anchors.margins: 1
                clip: true
                model: page.items
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: ScrollBar {}

                Text {
                    anchors.centerIn: parent
                    visible: list.count === 0
                    text: page.scanning ? qsTr("Scanning\u2026") : (page.scanned ? qsTr("Nothing to clean") : qsTr("Press Scan"))
                    font.family: Theme.mono
                    font.pixelSize: 13
                    color: Theme.dim
                }

                delegate: Rectangle {
                    width: list.width
                    height: 40
                    color: index % 2 ? Theme.bg1 : "transparent"
                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        anchors.rightMargin: 16
                        spacing: 12
                        CheckBox {
                            checked: !!page.selected[modelData.id]
                            onToggled: page.toggle(modelData.id, checked)
                            Accessible.name: modelData.label
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0
                            Text {
                                Layout.fillWidth: true
                                text: modelData.label
                                elide: Text.ElideRight
                                font.family: Theme.sans
                                font.pixelSize: 13
                                color: Theme.text
                            }
                            Text {
                                Layout.fillWidth: true
                                text: modelData.path
                                elide: Text.ElideMiddle
                                font.family: Theme.mono
                                font.pixelSize: 10
                                color: Theme.faint
                            }
                        }
                        Badge { text: modelData.group }
                        Text {
                            Layout.preferredWidth: 80
                            horizontalAlignment: Text.AlignRight
                            text: Format.bytes(modelData.bytes)
                            font.family: Theme.mono
                            font.pixelSize: 12
                            color: Theme.text
                        }
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Text {
                text: qsTr("%1 selected  \u00b7  %2").arg(page.selectedCount).arg(Format.bytes(page.selectedBytes))
                font.family: Theme.mono
                font.pixelSize: 12
                color: Theme.dim
            }
            Item { Layout.fillWidth: true }
            Button {
                text: page.cleaning ? qsTr("Cleaning\u2026") : qsTr("Clean selected\u2026")
                enabled: page.selectedCount > 0 && !page.cleaning && !page.scanning
                onClicked: confirm.open()
            }
        }

        Card {
            title: qsTr("Disk usage")
            meta: qsTr("largest items under a folder; read-only")
            Layout.fillWidth: true
            RowLayout {
                Layout.fillWidth: true
                spacing: 10
                TextField {
                    id: pathField
                    Layout.fillWidth: true
                    placeholderText: qsTr("Absolute folder path (empty = home folder)")
                    Accessible.name: qsTr("Folder to analyze")
                    onAccepted: page.analyze()
                }
                Button {
                    text: page.analyzing ? qsTr("Analyzing\u2026") : qsTr("Analyze")
                    enabled: daemon.connected && !page.analyzing
                    onClicked: page.analyze()
                }
            }
            ErrorNote { message: page.analyzeError; Layout.fillWidth: true }
            Text {
                visible: page.analysis !== null
                text: page.analysis ? qsTr("%1  \u00b7  %2 in %3 files%4").arg(page.analysis.path)
                    .arg(Format.bytes(page.analysis.total_bytes)).arg(page.analysis.files)
                    .arg(page.analysis.truncated ? qsTr(" (partial: entry limit reached)") : "") : ""
                font.family: Theme.mono
                font.pixelSize: 11
                color: Theme.dim
                elide: Text.ElideMiddle
                Layout.fillWidth: true
            }
            Repeater {
                model: page.analysis ? page.analysis.entries.slice(0, 8) : []
                delegate: RowLayout {
                    Layout.fillWidth: true
                    Text {
                        Layout.fillWidth: true
                        text: modelData.name + (modelData.is_dir ? "/" : "")
                        elide: Text.ElideRight
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: Theme.text
                    }
                    Text {
                        text: Format.bytes(modelData.bytes)
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: Theme.dim
                    }
                }
            }
        }
    }

    Dialog {
        id: confirm
        title: qsTr("Delete permanently?")
        anchors.centerIn: Overlay.overlay
        modal: true
        standardButtons: Dialog.Yes | Dialog.Cancel
        Text {
            text: qsTr("Delete %1 selected items (%2)? This cannot be undone.").arg(page.selectedCount).arg(Format.bytes(page.selectedBytes))
            font.family: Theme.sans
            font.pixelSize: 13
            color: Theme.text
        }
        onAccepted: page.clean()
    }
}
