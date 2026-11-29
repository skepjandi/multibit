import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "onboarding/OnboardingLogic.js" as L
import "update/UpdateLogic.js" as UpdateLogic

ApplicationWindow {
    id: root
    width: 1280
    height: 800
    minimumWidth: 900
    minimumHeight: 560
    visible: true
    title: qsTr("MultiBit")
    color: Theme.bg0

    // Controls inherit this palette, so anything the custom style does not draw itself
    // (popups, text selection, fallback controls) still matches.
    palette {
        window: Theme.bg0
        windowText: Theme.text
        base: Theme.bg0
        alternateBase: Theme.bg1
        text: Theme.text
        button: Theme.bg2
        buttonText: Theme.text
        highlight: Theme.accent
        highlightedText: Theme.accentText
        placeholderText: Theme.faint
        mid: Theme.line2
        light: Theme.bg3
        dark: Theme.bg0
        toolTipBase: Theme.bg3
        toolTipText: Theme.text
    }

    readonly property var pages: [
        qsTr("Dashboard"), qsTr("Processes"), qsTr("Ports"), qsTr("Windows & Tiling"),
        qsTr("Downloads"), qsTr("Clipboard"), qsTr("Keyboard"), qsTr("Wallpapers"), qsTr("Cleaner"), qsTr("Settings"), qsTr("Menu Bar"),
        qsTr("Awake"), qsTr("Mouse"), qsTr("Equalizer")
    ]
    property string toast: ""
    readonly property bool tilingOn: !!(tilingState.result && tilingState.result.enabled)

    DaemonPoll { id: updateState; method: "update.status"; interval: 30000; active: daemon.connected }
    readonly property int settingsPage: pages.indexOf(qsTr("Settings"))
    readonly property string updateBanner: UpdateLogic.bannerText(updateState.result)

    DaemonPoll { id: tilingState; method: "tiling.status"; interval: 3000; active: daemon.connected }
    DaemonPoll { id: setupState; method: "setup.status"; interval: 3000; active: daemon.connected && !root.setupChecked }
    DaemonPoll { id: permState; method: "permissions.status"; interval: 5000; active: daemon.connected && root.setupChecked && !onboarding.visible }

    // Onboarding opens by itself once, the first time the daemon says setup was never completed.
    property bool setupChecked: false
    readonly property var missingPermissions: permState.result ? L.missingRequired(permState.result.permissions) : []
    Connections {
        target: setupState
        function onUpdated() {
            root.setupChecked = true
            if (!setupState.result.completed)
                onboarding.show(0)
        }
    }

    Connections {
        target: Api
        function onOnboardingRequested(step) { onboarding.show(step) }
        function onFailed(method, message) {
            root.toast = method + ": " + message
            toastTimer.restart()
        }
    }
    Timer { id: toastTimer; interval: 6000; onTriggered: root.toast = "" }

    TrayIcon {
        window: root
        tilingEnabled: root.tilingOn
    }

    Repeater {
        model: root.pages.length
        delegate: Item {
            Shortcut {
                // Ctrl+1..9, Ctrl+0 for the tenth page, Ctrl+Shift+1.. beyond that.
                sequence: index < 9 ? "Ctrl+" + (index + 1) : index === 9 ? "Ctrl+0" : "Ctrl+Shift+" + (index - 9)
                onActivated: nav.currentIndex = index
            }
        }
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // ---- Rail -------------------------------------------------------------------
        Rectangle {
            Layout.fillHeight: true
            Layout.preferredWidth: 236
            color: Theme.bg0

            Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.line }

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                // Wordmark.
                RowLayout {
                    Layout.leftMargin: 22
                    Layout.topMargin: 26
                    Layout.bottomMargin: 26
                    spacing: 12
                    Image {
                        Layout.preferredWidth: 32
                        Layout.preferredHeight: 32
                        source: "qrc:/qt/qml/MultiBit/qml/icons/multibit-256.png"
                        fillMode: Image.PreserveAspectFit
                    }
                    ColumnLayout {
                        spacing: 1
                        Text {
                            text: "MULTIBIT"
                            font.family: Theme.mono
                            font.pixelSize: 14
                            font.weight: Font.DemiBold
                            font.letterSpacing: 2.4
                            color: Theme.text
                        }
                        Text {
                            text: qsTr("desktop control")
                            font.family: Theme.mono
                            font.pixelSize: 10
                            color: Theme.faint
                        }
                    }
                }

                ListView {
                    id: nav
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    model: root.pages
                    currentIndex: 0
                    focus: true
                    interactive: false
                    keyNavigationEnabled: true
                    Accessible.role: Accessible.PageTabList
                    Accessible.name: qsTr("Navigation")

                    // The accent marker slides to the current row.
                    highlightFollowsCurrentItem: false
                    Rectangle {
                        parent: nav.contentItem
                        z: 2
                        width: 2
                        height: 44
                        color: Theme.accent
                        y: nav.currentIndex * 44
                        Behavior on y { NumberAnimation { duration: Theme.base; easing.type: Easing.OutCubic } }
                    }

                    delegate: ItemDelegate {
                        id: item
                        width: ListView.view.width
                        height: 44
                        highlighted: ListView.isCurrentItem
                        Accessible.role: Accessible.PageTab
                        Accessible.name: modelData
                        onClicked: nav.currentIndex = index
                        contentItem: RowLayout {
                            spacing: 14
                            Text {
                                text: String(index + 1).padStart(2, "0")
                                font.family: Theme.mono
                                font.pixelSize: 11
                                color: item.highlighted ? Theme.accent : Theme.faint
                                Layout.leftMargin: 10
                            }
                            Text {
                                text: modelData
                                font.family: Theme.sans
                                font.pixelSize: 14
                                font.weight: item.highlighted ? Font.Medium : Font.Normal
                                color: item.highlighted ? Theme.text : item.hovered ? Theme.text : Theme.dim
                                elide: Text.ElideRight
                                Layout.fillWidth: true
                            }
                        }
                        background: Rectangle {
                            color: item.highlighted ? Theme.bg1 : item.hovered ? Qt.alpha(Theme.bg2, 0.6) : "transparent"
                            Behavior on color { ColorAnimation { duration: Theme.fast } }
                        }
                    }
                }

                // Status block.
                Rectangle { Layout.fillWidth: true; height: 1; color: Theme.line }
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.margins: 20
                    spacing: 10
                    RowLayout {
                        spacing: 10
                        Rectangle {
                            id: dot
                            width: 8; height: 8; radius: 4
                            color: daemon.connected ? Theme.ok : Theme.bad
                            SequentialAnimation on opacity {
                                running: daemon.connected
                                loops: Animation.Infinite
                                NumberAnimation { to: 0.35; duration: 1100; easing.type: Easing.InOutSine }
                                NumberAnimation { to: 1.0; duration: 1100; easing.type: Easing.InOutSine }
                            }
                        }
                        Text {
                            text: daemon.connected ? qsTr("DAEMON ONLINE") : qsTr("DAEMON OFFLINE")
                            font.family: Theme.mono
                            font.pixelSize: 11
                            font.weight: Font.Medium
                            font.letterSpacing: 1.2
                            color: daemon.connected ? Theme.text : Theme.bad
                        }
                    }
                    RowLayout {
                        spacing: 10
                        Rectangle {
                            width: 8; height: 8; radius: 1
                            color: root.tilingOn ? Theme.accent : "transparent"
                            border.width: 1
                            border.color: root.tilingOn ? Theme.accent : Theme.faint
                        }
                        Text {
                            text: root.tilingOn ? qsTr("TILING ON") : qsTr("TILING OFF")
                            font.family: Theme.mono
                            font.pixelSize: 11
                            font.letterSpacing: 1.2
                            color: root.tilingOn ? Theme.accent : Theme.faint
                        }
                    }
                }
            }
        }

        // ---- Content ----------------------------------------------------------------
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            Rectangle {
                visible: !daemon.connected
                Layout.fillWidth: true
                implicitHeight: offline.implicitHeight + 20
                color: Qt.alpha(Theme.bad, 0.12)
                Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Qt.alpha(Theme.bad, 0.5) }
                Text {
                    id: offline
                    anchors.fill: parent
                    anchors.margins: 10
                    anchors.leftMargin: 28
                    verticalAlignment: Text.AlignVCenter
                    wrapMode: Text.Wrap
                    font.family: Theme.mono
                    font.pixelSize: 12
                    color: Theme.bad
                    text: qsTr("Cannot reach the daemon at %1. Start multibitd; retrying automatically.").arg(daemon.endpoint)
                        + (daemon.lastError !== "" ? " (" + daemon.lastError + ")" : "")
                }
            }

            Rectangle {
                visible: daemon.connected && root.missingPermissions.length > 0
                Layout.fillWidth: true
                implicitHeight: permBanner.implicitHeight + 20
                color: Qt.alpha(Theme.warn, 0.12)
                Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Qt.alpha(Theme.warn, 0.5) }
                RowLayout {
                    id: permBanner
                    anchors.fill: parent
                    anchors.margins: 10
                    anchors.leftMargin: 28
                    anchors.rightMargin: 28
                    spacing: 12
                    Text {
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: Theme.warn
                        text: qsTr("Not allowed yet: %1. Features that need it will not work.")
                            .arg(root.missingPermissions.map(p => p.name).join(", "))
                    }
                    Button {
                        text: qsTr("Review")
                        Accessible.name: qsTr("Review permissions")
                        onClicked: onboarding.show(1)
                    }
                }
            }

            Rectangle {
                visible: daemon.connected && root.updateBanner !== "" && nav.currentIndex !== root.settingsPage
                Layout.fillWidth: true
                implicitHeight: updateRow.implicitHeight + 20
                color: Qt.alpha(Theme.accent, 0.12)
                Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Qt.alpha(Theme.accent, 0.5) }
                RowLayout {
                    id: updateRow
                    anchors.fill: parent
                    anchors.margins: 10
                    anchors.leftMargin: 28
                    anchors.rightMargin: 28
                    spacing: 12
                    Text {
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: Theme.accent
                        text: root.updateBanner
                    }
                    Button {
                        text: qsTr("View")
                        Accessible.name: qsTr("View the update")
                        onClicked: nav.currentIndex = root.settingsPage
                    }
                }
            }

            StackLayout {
                id: stack
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: nav.currentIndex
                onCurrentIndexChanged: reveal.restart()
                // A transform, not `y`: animating y of a layout item ends at y = 0 and pulls the
                // page up under the banners above it.
                transform: Translate { id: rise }
                Dashboard {}
                Processes {}
                Ports {}
                Windows {}
                Downloads {}
                Clipboard {}
                Keyboard {}
                Wallpapers {}
                Cleaner {}
                Settings {}
                MenuBarPage {}
                Awake {}
                MousePage {}
                Equalizer {}

                // One short fade-and-rise per page change.
                ParallelAnimation {
                    id: reveal
                    NumberAnimation { target: stack; property: "opacity"; from: 0; to: 1; duration: 240; easing.type: Easing.OutCubic }
                    NumberAnimation { target: rise; property: "y"; from: 10; to: 0; duration: 240; easing.type: Easing.OutCubic }
                }
            }

            Rectangle {
                visible: root.toast !== ""
                Layout.fillWidth: true
                implicitHeight: toastText.implicitHeight + 20
                color: Qt.alpha(Theme.bad, 0.14)
                Rectangle { anchors.top: parent.top; width: parent.width; height: 1; color: Qt.alpha(Theme.bad, 0.5) }
                Text {
                    id: toastText
                    anchors.fill: parent
                    anchors.margins: 10
                    anchors.leftMargin: 28
                    verticalAlignment: Text.AlignVCenter
                    wrapMode: Text.Wrap
                    font.family: Theme.mono
                    font.pixelSize: 12
                    color: Theme.bad
                    text: root.toast
                }
                TapHandler { onTapped: root.toast = "" }
                Accessible.role: Accessible.AlertMessage
                Accessible.name: root.toast
            }
        }
    }

    Onboarding {
        id: onboarding
        anchors.fill: parent
        onFinished: permState.refresh()
    }
}
