import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: page
    spacing: 0

    readonly property var status: statusPoll.result || ({})
    readonly property var simple: simplePoll.result || ({})
    readonly property var rules: rulesPoll.result || []
    readonly property var profiles: profilesPoll.result || []
    readonly property var warnings: status.warnings || []
    property string actionError: ""

    DaemonPoll { id: statusPoll; method: "keyboard.status"; interval: 1500; active: page.visible }
    DaemonPoll { id: simplePoll; method: "keyboard.simple.list"; interval: 2500; active: page.visible && tabs.currentIndex === 0 }
    DaemonPoll { id: rulesPoll; method: "keyboard.rules.list"; interval: 2500; active: page.visible && tabs.currentIndex === 1 }
    DaemonPoll { id: profilesPoll; method: "keyboard.profiles.list"; interval: 2500; active: page.visible && tabs.currentIndex === 2 }
    DaemonPoll { id: keyNames; method: "keyboard.keys.list"; params: ({ field: "key_code" }); interval: 0; active: page.visible }
    DaemonPoll { id: viewerPoll; method: "keyboard.viewer.events"; params: ({ since: 0 }); interval: 400; active: page.visible && tabs.currentIndex === 3 && !!page.status.viewer }

    function refreshAll() { statusPoll.refresh(); simplePoll.refresh(); rulesPoll.refresh(); profilesPoll.refresh(); viewerPoll.refresh() }
    function act(method, params) {
        page.actionError = ""
        Api.call(method, params, (result, error) => { page.actionError = error; page.refreshAll() })
    }

    function entryText(list) {
        if (!list || list.length === 0) return qsTr("nothing")
        return list.map(e => Object.keys(e).map(k => e[k]).join("+")).join(", ")
    }

    PageHeader {
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        title: qsTr("Keyboard")
        subtitle: !daemon.connected ? qsTr("the daemon is not running")
            : page.status.running ? qsTr("remapping  \u00b7  profile %1").arg(page.status.profile || "")
            : page.status.enabled ? qsTr("enabled but not running")
            : qsTr("off  \u00b7  keys are not intercepted")
        Button {
            text: page.status.enabled ? qsTr("Disable") : qsTr("Enable")
            highlighted: !page.status.enabled
            Accessible.name: page.status.enabled ? qsTr("Stop remapping keys") : qsTr("Start remapping keys")
            onClicked: page.act("keyboard.enable", { enabled: !page.status.enabled })
        }
        Button {
            text: qsTr("Reload")
            Accessible.name: qsTr("Reload keyboard.json")
            onClicked: page.act("keyboard.reload", {})
        }
    }

    ColumnLayout {
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.leftMargin: 28
        Layout.rightMargin: 28
        Layout.topMargin: 18
        Layout.bottomMargin: 28
        spacing: 12

        ErrorNote { message: page.status.error || page.status.config_error || page.status.host_error || page.actionError; Layout.fillWidth: true }
        Text {
            Layout.fillWidth: true
            visible: !page.status.permission_ok
            wrapMode: Text.WordWrap
            text: qsTr("Grant Accessibility and Input Monitoring to the process running openwindowd, then press Reload.")
            font.family: Theme.sans
            font.pixelSize: 13
            color: Theme.dim
        }
        Text {
            Layout.fillWidth: true
            visible: page.warnings.length > 0
            wrapMode: Text.WordWrap
            text: qsTr("Not applied: %1").arg(page.warnings.join("  \u00b7  "))
            font.family: Theme.mono
            font.pixelSize: 11
            color: Theme.dim
        }
        Text {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            text: qsTr("Emergency stop: hold Left Shift + Right Shift + Left Control + Right Control for 3 seconds.")
            font.family: Theme.mono
            font.pixelSize: 11
            color: Theme.faint
        }

        TabBar {
            id: tabs
            Layout.fillWidth: true
            TabButton { text: qsTr("Simple") }
            TabButton { text: qsTr("Rules") }
            TabButton { text: qsTr("Profiles") }
            TabButton { text: qsTr("Viewer") }
        }

        StackLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            currentIndex: tabs.currentIndex

            // ---- Simple modifications ------------------------------------------------
            ColumnLayout {
                spacing: 10
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    ComboBox { id: fromKey; Layout.fillWidth: true; editable: true; model: keyNames.result || []; Accessible.name: qsTr("From key") }
                    Text { text: "\u2192"; color: Theme.dim; font.pixelSize: 16 }
                    ComboBox { id: toKey; Layout.fillWidth: true; editable: true; model: keyNames.result || []; Accessible.name: qsTr("To key") }
                    CheckBox { id: fnList; text: qsTr("Fn function key") }
                    Button {
                        text: qsTr("Add")
                        highlighted: true
                        enabled: fromKey.editText !== "" && toKey.editText !== ""
                        Accessible.name: qsTr("Add key mapping")
                        onClicked: page.act("keyboard.simple.set", {
                            list: fnList.checked ? "fn_function_keys" : "simple_modifications",
                            from: { key_code: fromKey.editText },
                            to: [{ key_code: toKey.editText }]
                        })
                    }
                }
                Frame {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    padding: 0
                    ListView {
                        id: simpleList
                        anchors.fill: parent
                        anchors.margins: 1
                        clip: true
                        ScrollBar.vertical: ScrollBar {}
                        model: (page.simple.simple_modifications || []).map(e => ({ list: "simple_modifications", e: e }))
                            .concat((page.simple.fn_function_keys || []).map(e => ({ list: "fn_function_keys", e: e })))
                        Text {
                            anchors.centerIn: parent
                            visible: simpleList.count === 0
                            text: qsTr("NO KEY MAPPINGS")
                            font.family: Theme.mono; font.pixelSize: 14; font.letterSpacing: 1.5; color: Theme.dim
                        }
                        delegate: ItemDelegate {
                            id: row
                            width: ListView.view.width
                            implicitHeight: 44
                            padding: 0; leftPadding: 16; rightPadding: 16
                            background: Rectangle {
                                color: row.hovered ? Theme.bg2 : "transparent"
                                Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
                            }
                            contentItem: RowLayout {
                                spacing: 10
                                Badge { visible: modelData.list === "fn_function_keys"; text: qsTr("fn"); tone: Theme.accent }
                                Text {
                                    Layout.fillWidth: true
                                    text: page.entryText([modelData.e.from]) + "  \u2192  " + page.entryText(modelData.e.to)
                                    font.family: Theme.mono; font.pixelSize: 13; color: Theme.text; elide: Text.ElideRight
                                }
                                Button {
                                    text: qsTr("Remove"); flat: true
                                    Accessible.name: qsTr("Remove key mapping")
                                    onClicked: page.act("keyboard.simple.remove", { list: modelData.list, from: modelData.e.from })
                                }
                            }
                        }
                    }
                }
            }

            // ---- Complex rules -------------------------------------------------------
            ColumnLayout {
                spacing: 10
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    TextField { id: importSource; Layout.fillWidth: true; placeholderText: qsTr("Karabiner rule set: https:// URL or file path"); Accessible.name: qsTr("Rule set source") }
                    Button {
                        text: qsTr("Import")
                        enabled: importSource.text.trim() !== ""
                        Accessible.name: qsTr("Import rule set")
                        onClicked: {
                            const s = importSource.text.trim()
                            page.act("keyboard.rules.import", s.startsWith("https://") ? { url: s } : { path: s })
                        }
                    }
                    Button { text: qsTr("New rule"); highlighted: true; Accessible.name: qsTr("Write a new rule as JSON"); onClicked: { ruleText.text = '{\n  "description": "",\n  "manipulators": [\n    {\n      "type": "basic",\n      "from": { "key_code": "caps_lock", "modifiers": { "optional": ["any"] } },\n      "to": [{ "key_code": "left_control" }],\n      "to_if_alone": [{ "key_code": "escape" }]\n    }\n  ]\n}'; ruleDialog.editIndex = -1; ruleDialog.open() } }
                }
                Frame {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    padding: 0
                    ListView {
                        id: ruleList
                        anchors.fill: parent
                        anchors.margins: 1
                        clip: true
                        ScrollBar.vertical: ScrollBar {}
                        model: page.rules
                        Text {
                            anchors.centerIn: parent
                            visible: ruleList.count === 0
                            text: qsTr("NO RULES  \u00b7  IMPORT ONE OR WRITE ONE")
                            font.family: Theme.mono; font.pixelSize: 14; font.letterSpacing: 1.5; color: Theme.dim
                        }
                        delegate: ItemDelegate {
                            id: rrow
                            width: ListView.view.width
                            implicitHeight: 52
                            padding: 0; leftPadding: 16; rightPadding: 16
                            background: Rectangle {
                                color: rrow.hovered ? Theme.bg2 : "transparent"
                                Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
                            }
                            onClicked: Api.call("keyboard.rules.get", { index: modelData.index }, (rule, error) => {
                                if (error !== "") return
                                ruleText.text = JSON.stringify(rule, null, 2); ruleDialog.editIndex = modelData.index; ruleDialog.open()
                            })
                            contentItem: RowLayout {
                                spacing: 10
                                Switch {
                                    checked: modelData.enabled
                                    Accessible.name: qsTr("Rule enabled")
                                    onToggled: page.act("keyboard.rules.set_enabled", { index: modelData.index, enabled: checked })
                                }
                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 2
                                    Text { Layout.fillWidth: true; text: modelData.description || qsTr("(no description)"); elide: Text.ElideRight; font.family: Theme.sans; font.pixelSize: 13; color: modelData.enabled ? Theme.text : Theme.dim }
                                    Text { text: qsTr("%1 manipulators").arg(modelData.manipulators); font.family: Theme.mono; font.pixelSize: 11; color: Theme.faint }
                                }
                                Button { text: "\u2191"; flat: true; enabled: modelData.index > 0; Accessible.name: qsTr("Move rule up"); onClicked: page.act("keyboard.rules.move", { from: modelData.index, to: modelData.index - 1 }) }
                                Button { text: "\u2193"; flat: true; enabled: modelData.index < ruleList.count - 1; Accessible.name: qsTr("Move rule down"); onClicked: page.act("keyboard.rules.move", { from: modelData.index, to: modelData.index + 1 }) }
                                Button { text: qsTr("Delete"); flat: true; Accessible.name: qsTr("Delete rule"); onClicked: page.act("keyboard.rules.remove", { index: modelData.index }) }
                            }
                        }
                    }
                }
            }

            // ---- Profiles ------------------------------------------------------------
            ColumnLayout {
                spacing: 10
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    TextField { id: newProfile; Layout.fillWidth: true; placeholderText: qsTr("New profile name"); Accessible.name: qsTr("New profile name") }
                    Button {
                        text: qsTr("Add"); highlighted: true
                        enabled: newProfile.text.trim() !== ""
                        Accessible.name: qsTr("Add profile")
                        onClicked: { page.act("keyboard.profiles.add", { name: newProfile.text.trim() }); newProfile.text = "" }
                    }
                    Button {
                        text: qsTr("Duplicate selected")
                        enabled: newProfile.text.trim() !== "" && !!page.status.profile
                        Accessible.name: qsTr("Add a copy of the selected profile")
                        onClicked: { page.act("keyboard.profiles.add", { name: newProfile.text.trim(), copy_from: page.status.profile }); newProfile.text = "" }
                    }
                }
                Frame {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    padding: 0
                    ListView {
                        anchors.fill: parent
                        anchors.margins: 1
                        clip: true
                        model: page.profiles
                        delegate: ItemDelegate {
                            id: prow
                            width: ListView.view.width
                            implicitHeight: 48
                            padding: 0; leftPadding: 16; rightPadding: 16
                            background: Rectangle {
                                color: prow.hovered ? Theme.bg2 : "transparent"
                                Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
                            }
                            contentItem: RowLayout {
                                spacing: 10
                                Badge { visible: modelData.selected; text: qsTr("selected"); tone: Theme.accent }
                                Text { Layout.fillWidth: true; text: modelData.name; font.family: Theme.sans; font.pixelSize: 13; color: Theme.text; elide: Text.ElideRight }
                                Button { text: qsTr("Select"); flat: true; visible: !modelData.selected; Accessible.name: qsTr("Select profile"); onClicked: page.act("keyboard.profiles.select", { name: modelData.name }) }
                                Button { text: qsTr("Delete"); flat: true; visible: !modelData.selected; Accessible.name: qsTr("Delete profile"); onClicked: page.act("keyboard.profiles.remove", { name: modelData.name }) }
                            }
                        }
                    }
                }
            }

            // ---- Event viewer --------------------------------------------------------
            ColumnLayout {
                spacing: 10
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Text {
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        text: qsTr("Shows every key the daemon sees and what it became. While on, typed text is recorded in memory; turn it off when you are done.")
                        font.family: Theme.sans; font.pixelSize: 13; color: Theme.dim
                    }
                    Button {
                        text: page.status.viewer ? qsTr("Stop") : qsTr("Start")
                        highlighted: !page.status.viewer
                        enabled: !!page.status.running
                        Accessible.name: page.status.viewer ? qsTr("Stop the event viewer") : qsTr("Start the event viewer")
                        onClicked: page.act("keyboard.viewer.enable", { enabled: !page.status.viewer })
                    }
                    Button { text: qsTr("Clear"); Accessible.name: qsTr("Clear recorded events"); onClicked: page.act("keyboard.viewer.clear", {}) }
                }
                Frame {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    padding: 0
                    ListView {
                        id: viewerList
                        anchors.fill: parent
                        anchors.margins: 1
                        clip: true
                        verticalLayoutDirection: ListView.BottomToTop
                        ScrollBar.vertical: ScrollBar {}
                        model: (viewerPoll.result || []).slice().reverse()
                        Text {
                            anchors.centerIn: parent
                            visible: viewerList.count === 0
                            text: page.status.viewer ? qsTr("PRESS A KEY") : qsTr("VIEWER IS OFF")
                            font.family: Theme.mono; font.pixelSize: 14; font.letterSpacing: 1.5; color: Theme.dim
                        }
                        delegate: Text {
                            width: ListView.view.width
                            leftPadding: 16
                            topPadding: 4
                            bottomPadding: 4
                            text: (modelData.down ? "\u25bc " : "\u25b2 ") + modelData.key + (modelData.repeat ? " (repeat)" : "")
                                + (modelData.passed ? "   passed through"
                                    : "   \u2192  " + (modelData.output.length === 0 ? qsTr("swallowed")
                                        : modelData.output.map(o => (o.down ? "+" : "-") + o.key).join(" ")))
                            font.family: Theme.mono; font.pixelSize: 12; color: Theme.text
                        }
                    }
                }
            }
        }
    }

    Dialog {
        id: ruleDialog
        property int editIndex: -1
        title: editIndex < 0 ? qsTr("New rule") : qsTr("Edit rule")
        anchors.centerIn: Overlay.overlay
        width: Math.min(720, page.width - 80)
        height: Math.min(560, page.height - 80)
        modal: true
        standardButtons: Dialog.Save | Dialog.Cancel
        ScrollView {
            anchors.fill: parent
            TextArea {
                id: ruleText
                font.family: Theme.mono
                font.pixelSize: 12
                wrapMode: TextEdit.NoWrap
                selectByMouse: true
                Accessible.name: qsTr("Rule JSON")
            }
        }
        onAccepted: {
            let rule
            try { rule = JSON.parse(ruleText.text) } catch (e) { page.actionError = qsTr("The rule is not valid JSON: %1").arg(e.message); return }
            if (editIndex < 0) page.act("keyboard.rules.add", { rule: rule })
            else page.act("keyboard.rules.replace", { index: editIndex, rule: rule })
        }
    }
}
