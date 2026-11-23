import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Layouts
import "Format.js" as Format

ScrollView {
    id: page
    contentWidth: availableWidth
    clip: true

    readonly property var status: tiling.result || ({})
    readonly property bool tilingOn: status.enabled === true
    readonly property var displays: status.displays || []
    readonly property var workspaces: status.workspaces || []
    readonly property var floating: status.floating || []
    readonly property var windowRows: wins.result || []
    readonly property var hotkeyRows: hotkeys.result || []
    readonly property var hotkeyState: hotkeyStatus.result || ({})
    readonly property var floatRules: (config.result && config.result.float_rules) || []
    readonly property var layouts: ["dwindle", "bsp", "tall", "wide", "fullscreen"]
    readonly property var activeWs: workspaces.find(w => w.index === status.active_workspace)
    readonly property string activeLayout: activeWs ? (activeWs.layout || "") : ""

    function winCount(ws) {
        const w = ws.windows
        return (w && typeof w === "object") ? (w.length || 0) : (w || 0)
    }
    function setEnabled(on) {
        Api.call("tiling.enable", { enabled: on }, () => tiling.refresh())
    }
    function act(method, params) {
        Api.call(method, params || ({}), () => { tiling.refresh(); wins.refresh() })
    }

    DaemonPoll { id: tiling; method: "tiling.status"; interval: 1500; active: page.visible }
    DaemonPoll { id: wins; method: "windows.list"; interval: 3000; active: page.visible }
    DaemonPoll { id: hotkeys; method: "hotkeys.list"; interval: 5000; active: page.visible }
    DaemonPoll { id: hotkeyStatus; method: "hotkeys.status"; interval: 5000; active: page.visible }
    DaemonPoll { id: config; method: "config.get"; interval: 5000; active: page.visible }

    // Small mono caption used for sub-sections inside cards.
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
        color: Theme.text
        elide: Text.ElideRight
    }
    component ColHead: Text {
        font.family: Theme.mono
        font.pixelSize: 11
        font.letterSpacing: 1
        font.capitalization: Font.AllUppercase
        color: Theme.faint
    }

    ColumnLayout {
        width: page.availableWidth
        spacing: 0

        PageHeader {
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            title: qsTr("Windows & Tiling")
            subtitle: !daemon.connected ? qsTr("the daemon is not running")
                : !tiling.loaded ? qsTr("waiting for the daemon\u2026")
                : qsTr("%1 windows  \u00b7  %2 displays  \u00b7  workspace %3  \u00b7  layout %4")
                    .arg(page.windowRows.length).arg(page.displays.length)
                    .arg(page.status.active_workspace !== undefined ? page.status.active_workspace : "\u2013")
                    .arg(page.activeLayout || "\u2013")
            Badge {
                text: page.tilingOn ? qsTr("tiling on") : qsTr("tiling off")
                tone: page.tilingOn ? Theme.ok : Theme.dim
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 22
            Layout.bottomMargin: 28
            spacing: 14

            ErrorNote { message: tiling.error; Layout.fillWidth: true }
            ErrorNote { message: page.status.last_error || ""; Layout.fillWidth: true }

            // ---- Hero: tiling state + switch + hotkey permission ----
            Card {
                title: qsTr("Tiling")
                meta: page.tilingOn ? qsTr("engine running") : qsTr("engine idle")
                Layout.fillWidth: true
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 24
                    ColumnLayout {
                        spacing: 4
                        Text {
                            text: page.tilingOn ? qsTr("TILING ON") : qsTr("TILING OFF")
                            font.family: Theme.mono
                            font.pixelSize: 44
                            font.weight: Font.Medium
                            font.letterSpacing: 1
                            color: page.tilingOn ? Theme.ok : Theme.faint
                            Accessible.role: Accessible.StaticText
                            Accessible.name: text
                        }
                        Text {
                            text: !daemon.connected ? qsTr("The daemon is not running.")
                                : page.tilingOn ? qsTr("Windows are arranged automatically. Active workspace %1.").arg(page.status.active_workspace)
                                : qsTr("Windows stay where you put them. Turn tiling on to arrange them.")
                            font.family: Theme.sans
                            font.pixelSize: 13
                            color: Theme.dim
                        }
                    }
                    Item { Layout.fillWidth: true }
                    ColumnLayout {
                        spacing: 8
                        Layout.alignment: Qt.AlignVCenter
                        Switch {
                            id: enableSwitch
                            text: page.tilingOn ? qsTr("Enabled") : qsTr("Disabled")
                            checked: page.tilingOn
                            enabled: tiling.loaded
                            Layout.alignment: Qt.AlignRight
                            Accessible.name: qsTr("Enable tiling")
                            onToggled: page.setEnabled(checked)
                            Binding { target: enableSwitch; property: "checked"; value: page.tilingOn; when: !enableSwitch.pressed }
                        }
                    }
                }
                Rectangle { Layout.fillWidth: true; height: 1; color: Theme.line; visible: hotkeyStatus.loaded }
                RowLayout {
                    visible: hotkeyStatus.loaded
                    Layout.fillWidth: true
                    spacing: 12
                    Caption { text: qsTr("Hotkeys") }
                    Badge {
                        text: !page.hotkeyState.enabled ? qsTr("disabled")
                            : page.hotkeyState.permission_ok ? qsTr("active")
                            : qsTr("needs permission")
                        tone: !page.hotkeyState.enabled ? Theme.dim
                            : page.hotkeyState.permission_ok ? Theme.ok : Theme.warn
                        Accessible.name: qsTr("Hotkey status: %1").arg(text)
                    }
                    Text {
                        Layout.fillWidth: true
                        font.family: Theme.sans
                        font.pixelSize: 13
                        color: Theme.dim
                        wrapMode: Text.Wrap
                        text: !page.hotkeyState.enabled ? qsTr("Global hotkeys are turned off in config.toml.")
                            : page.hotkeyState.permission_ok ? qsTr("Global shortcuts are registered and listening.")
                            : qsTr("Allow OpenWindow under System Settings \u203a Privacy & Security \u203a Accessibility, then restart the daemon. Shortcuts will not work until then.")
                    }
                }
                ErrorNote {
                    message: page.hotkeyState.error || ""
                    Layout.fillWidth: true
                }
                ErrorNote { message: hotkeyStatus.error; Layout.fillWidth: true }
            }

            // ---- Workspace strip + displays ----
            Card {
                title: qsTr("Workspaces")
                meta: qsTr("click to switch")
                Layout.fillWidth: true
                enabled: page.tilingOn || page.workspaces.length > 0

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 6
                    Repeater {
                        model: page.workspaces
                        delegate: Button {
                            id: cell
                            readonly property bool isActive: modelData.index === page.status.active_workspace
                            readonly property int n: page.winCount(modelData)
                            Layout.fillWidth: true
                            Layout.preferredWidth: 1
                            implicitHeight: 64
                            padding: 0
                            Accessible.name: qsTr("Workspace %1, %2 windows").arg(modelData.index).arg(n)
                            onClicked: page.act("tiling.workspace", { index: modelData.index })
                            background: Rectangle {
                                radius: Theme.radius
                                color: cell.isActive ? Theme.accent : cell.hovered ? Theme.bg2 : "transparent"
                                border.width: cell.isActive ? 0 : 1
                                border.color: cell.visualFocus ? Theme.accent
                                    : cell.n > 0 ? Theme.line2 : Theme.line
                                Behavior on color { ColorAnimation { duration: Theme.fast } }
                            }
                            contentItem: Item {
                                Text {
                                    anchors.left: parent.left
                                    anchors.top: parent.top
                                    anchors.margins: 8
                                    text: modelData.index
                                    font.family: Theme.mono
                                    font.pixelSize: 11
                                    color: cell.isActive ? Theme.accentText : Theme.faint
                                }
                                Text {
                                    anchors.centerIn: parent
                                    anchors.verticalCenterOffset: 8
                                    text: cell.n > 0 ? cell.n : "\u00b7"
                                    font.family: Theme.mono
                                    font.pixelSize: 20
                                    font.weight: Font.Medium
                                    color: cell.isActive ? Theme.accentText : cell.n > 0 ? Theme.text : Theme.faint
                                }
                            }
                        }
                    }
                }
                Mono {
                    visible: page.workspaces.length === 0
                    text: qsTr("No workspace information yet.")
                    color: Theme.faint
                }

                Rectangle { Layout.fillWidth: true; height: 1; color: Theme.line; visible: page.displays.length > 0 }

                Mono {
                    visible: page.displays.length === 0 && page.workspaces.length > 0
                    text: qsTr("No display information (the daemon did not report any).")
                    color: Theme.faint
                }
                Repeater {
                    model: page.displays
                    delegate: RowLayout {
                        id: dispItem
                        readonly property var disp: modelData
                        Layout.fillWidth: true
                        spacing: 12
                        Rectangle {
                            implicitWidth: 34; implicitHeight: 22
                            color: "transparent"
                            border.width: 1
                            border.color: Theme.line2
                            radius: Theme.radius
                            Text {
                                anchors.centerIn: parent
                                text: dispItem.disp.id
                                font.family: Theme.mono
                                font.pixelSize: 11
                                color: Theme.dim
                            }
                        }
                        Mono {
                            text: qsTr("%1\u00d7%2 @ %3,%4")
                                .arg(Math.round(disp.area.width)).arg(Math.round(disp.area.height))
                                .arg(Math.round(disp.area.x)).arg(Math.round(disp.area.y))
                        }
                        Badge { visible: !!disp.primary; text: qsTr("primary"); tone: Theme.accent }
                        Item { Layout.fillWidth: true }
                        Mono {
                            text: qsTr("workspace %1").arg(disp.active_workspace)
                            color: Theme.dim
                        }
                    }
                }
            }

            // ---- Controls ----
            Card {
                title: qsTr("Controls")
                meta: page.tilingOn ? "" : qsTr("enable tiling to use")
                Layout.fillWidth: true
                enabled: page.tilingOn

                Flow {
                    Layout.fillWidth: true
                    spacing: 36
                    DirectionPad { title: qsTr("Focus"); onPicked: d => page.act("tiling.focus", { direction: d }) }
                    DirectionPad { title: qsTr("Swap"); onPicked: d => page.act("tiling.swap", { direction: d }) }
                    DirectionPad { title: qsTr("Resize"); onPicked: d => page.act("tiling.resize", { direction: d, amount: 0.05 }) }
                    DirectionPad { title: qsTr("Focus display"); onPicked: d => page.act("tiling.focus_display", { direction: d }) }
                    DirectionPad { title: qsTr("Move to display"); onPicked: d => page.act("tiling.move_to_display", { direction: d }) }
                }

                Rectangle { Layout.fillWidth: true; height: 1; color: Theme.line }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 14
                    Caption { text: qsTr("Layout"); Layout.preferredWidth: 100 }
                    // Segmented control built from real buttons.
                    RowLayout {
                        spacing: -1
                        Accessible.role: Accessible.RadioButton
                        Accessible.name: qsTr("Layout")
                        Repeater {
                            model: page.layouts
                            delegate: Button {
                                id: seg
                                readonly property bool isCurrent: modelData === page.activeLayout
                                text: modelData
                                checkable: false
                                implicitWidth: 92
                                Accessible.name: qsTr("Layout %1").arg(modelData)
                                Accessible.checked: isCurrent
                                onClicked: page.act("tiling.layout", { layout: modelData })
                                background: Rectangle {
                                    implicitHeight: 30
                                    radius: Theme.radius
                                    color: seg.isCurrent ? Qt.alpha(Theme.accent, 0.14)
                                        : seg.hovered ? Theme.bg2 : "transparent"
                                    border.width: 1
                                    border.color: seg.visualFocus || seg.isCurrent ? Theme.accent : Theme.line2
                                    z: seg.isCurrent ? 1 : 0
                                }
                                contentItem: Text {
                                    text: seg.text
                                    font: seg.font
                                    color: !seg.enabled ? Theme.faint : seg.isCurrent ? Theme.accent : Theme.text
                                    horizontalAlignment: Text.AlignHCenter
                                    verticalAlignment: Text.AlignVCenter
                                }
                            }
                        }
                    }
                    Item { Layout.fillWidth: true }
                    Button { text: qsTr("Toggle float"); onClicked: page.act("tiling.toggle_float") }
                    Button { text: qsTr("Balance"); onClicked: page.act("tiling.balance") }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 14
                    Caption { text: qsTr("Move window"); Layout.preferredWidth: 100 }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 4
                        Repeater {
                            model: page.workspaces
                            delegate: Button {
                                text: modelData.index
                                implicitWidth: 40
                                leftPadding: 0
                                rightPadding: 0
                                Accessible.name: qsTr("Move window to workspace %1").arg(modelData.index)
                                onClicked: page.act("tiling.move_to_workspace", { index: modelData.index })
                            }
                        }
                    }
                }
            }

            // ---- Windows + hotkeys ----
            GridLayout {
                Layout.fillWidth: true
                columns: width > 1000 ? 2 : 1
                columnSpacing: 14
                rowSpacing: 14

                Card {
                    title: qsTr("Windows")
                    meta: String(page.windowRows.length)
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    Layout.alignment: Qt.AlignTop

                    ErrorNote { message: wins.error; Layout.fillWidth: true }
                    RowLayout {
                        visible: page.windowRows.length > 0
                        Layout.fillWidth: true
                        spacing: 12
                        ColHead { text: qsTr("App"); Layout.preferredWidth: 130 }
                        ColHead { text: qsTr("Title"); Layout.fillWidth: true }
                        ColHead { text: qsTr("Size"); Layout.preferredWidth: 84; horizontalAlignment: Text.AlignRight }
                    }
                    Rectangle { visible: page.windowRows.length > 0; Layout.fillWidth: true; height: 1; color: Theme.line }
                    Repeater {
                        model: page.windowRows
                        delegate: ItemDelegate {
                            id: winRow
                            readonly property bool isFloat: page.floating.indexOf(modelData.id) >= 0
                            Layout.fillWidth: true
                            Layout.preferredHeight: 36
                            leftPadding: 0
                            rightPadding: 0
                            topPadding: 0
                            bottomPadding: 0
                            hoverEnabled: true
                            Accessible.name: qsTr("%1 - %2. Double-click to focus.").arg(modelData.app).arg(modelData.title)
                            background: Rectangle {
                                color: winRow.hovered || winRow.visualFocus ? Theme.bg2 : "transparent"
                            }
                            contentItem: RowLayout {
                                spacing: 12
                                Text {
                                    text: modelData.app
                                    font.family: Theme.sans
                                    font.pixelSize: 13
                                    font.weight: Font.Medium
                                    color: Theme.text
                                    elide: Text.ElideRight
                                    Layout.preferredWidth: 130
                                }
                                Text {
                                    text: modelData.title
                                    font.family: Theme.sans
                                    font.pixelSize: 13
                                    color: Theme.dim
                                    elide: Text.ElideRight
                                    Layout.fillWidth: true
                                }
                                Badge { visible: winRow.isFloat; text: qsTr("float"); tone: Theme.warn }
                                Mono {
                                    text: Math.round(modelData.frame.width) + "\u00d7" + Math.round(modelData.frame.height)
                                    color: Theme.dim
                                    Layout.preferredWidth: 84
                                    horizontalAlignment: Text.AlignRight
                                }
                            }
                            onDoubleClicked: Api.call("windows.focus", { id: modelData.id })
                        }
                    }
                    Mono {
                        visible: wins.loaded && page.windowRows.length === 0 && wins.error === ""
                        text: qsTr("No windows reported.")
                        color: Theme.faint
                    }
                    Mono {
                        visible: page.windowRows.length > 0
                        text: qsTr("double-click a row to focus that window")
                        color: Theme.faint
                        font.pixelSize: 11
                    }
                }

                Card {
                    title: qsTr("Hotkeys")
                    meta: String(page.hotkeyRows.length)
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    Layout.alignment: Qt.AlignTop

                    ErrorNote { message: hotkeys.error; Layout.fillWidth: true }
                    RowLayout {
                        visible: page.hotkeyRows.length > 0
                        Layout.fillWidth: true
                        spacing: 12
                        ColHead { text: qsTr("Chord"); Layout.preferredWidth: 150 }
                        ColHead { text: qsTr("Action"); Layout.fillWidth: true }
                        ColHead { text: qsTr("State"); Layout.preferredWidth: 92; horizontalAlignment: Text.AlignRight }
                    }
                    Rectangle { visible: page.hotkeyRows.length > 0; Layout.fillWidth: true; height: 1; color: Theme.line }
                    Repeater {
                        model: page.hotkeyRows
                        delegate: ColumnLayout {
                            id: hk
                            Layout.fillWidth: true
                            spacing: 0
                            RowLayout {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 34
                                spacing: 12
                                Mono {
                                    text: modelData.chord
                                    font.weight: Font.Medium
                                    Layout.preferredWidth: 150
                                }
                                Mono {
                                    text: modelData.method + (modelData.params && Object.keys(modelData.params).length
                                        ? " " + JSON.stringify(modelData.params) : "")
                                    color: Theme.dim
                                    Layout.fillWidth: true
                                }
                                Item {
                                    Layout.preferredWidth: 92
                                    Layout.preferredHeight: 20
                                    Badge {
                                        anchors.right: parent.right
                                        text: modelData.registered ? qsTr("registered") : qsTr("error")
                                        tone: modelData.registered ? Theme.ok : Theme.bad
                                        Accessible.name: modelData.registered ? qsTr("registered") : qsTr("not registered")
                                    }
                                }
                            }
                            Mono {
                                visible: !!modelData.error
                                text: modelData.error || ""
                                color: Theme.bad
                                font.pixelSize: 11
                                Layout.fillWidth: true
                                Layout.bottomMargin: 6
                            }
                        }
                    }
                    Mono {
                        visible: hotkeys.loaded && page.hotkeyRows.length === 0 && hotkeys.error === ""
                        text: qsTr("No hotkeys configured.")
                        color: Theme.faint
                    }
                }
            }

            // ---- Float rules ----
            Card {
                title: qsTr("Float rules")
                meta: String(page.floatRules.length)
                Layout.fillWidth: true
                Text {
                    text: qsTr("Windows matching a rule are never tiled. Edit them in config.toml, then reload on the Settings page.")
                    font.family: Theme.sans
                    font.pixelSize: 13
                    color: Theme.dim
                    wrapMode: Text.Wrap
                    Layout.fillWidth: true
                }
                Mono {
                    visible: page.floatRules.length === 0 && config.error === ""
                    text: qsTr("No float rules.")
                    color: Theme.faint
                }
                ErrorNote { message: config.error; Layout.fillWidth: true }
                Repeater {
                    model: page.floatRules
                    delegate: Mono {
                        Layout.fillWidth: true
                        text: (modelData.app ? qsTr("app = %1").arg(modelData.app) : "")
                            + (modelData.app && modelData.title_contains ? ", " : "")
                            + (modelData.title_contains ? qsTr("title contains %1").arg(modelData.title_contains) : "")
                    }
                }
            }
        }
    }
}
