import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "onboarding/OnboardingLogic.js" as L

// First-run setup, full window: welcome, the OS permissions each feature needs, and a wrap-up.
// The daemon owns the permission checks (`permissions.*`) and remembers completion (`setup.*`);
// this only walks the user through them. The permissions step is skipped on OSes that ask for
// none.
Rectangle {
    id: onboarding

    // 0 welcome, 1 permissions, 2 done.
    property int step: 0
    readonly property var perms: permPoll.result ? permPoll.result.permissions : []
    readonly property bool hasPermissionStep: perms.length > 0
    readonly property var steps: L.stepsFor(hasPermissionStep)
    readonly property int position: steps.indexOf(step)

    signal finished()

    visible: false
    color: Theme.bg0
    z: 100

    function show(atStep) {
        step = atStep === undefined ? 0 : atStep
        visible = true
        permPoll.refresh()
    }
    function next() { step = steps[Math.min(position + 1, steps.length - 1)] }
    function back() { step = steps[Math.max(position - 1, 0)] }
    function finish() {
        Api.call("setup.complete", {}, function (result, error) {
            if (error === "") {
                onboarding.visible = false
                onboarding.finished()
            }
        })
    }

    DaemonPoll {
        id: permPoll
        method: "permissions.status"
        interval: 1500
        active: onboarding.visible
    }

    // Swallow input so nothing underneath reacts while onboarding is up.
    MouseArea { anchors.fill: parent; hoverEnabled: true; onWheel: wheel.accepted = true }

    component Heading: Text {
        font.family: Theme.sans
        font.pixelSize: 30
        font.weight: Font.DemiBold
        color: Theme.text
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }
    component Body: Text {
        font.family: Theme.sans
        font.pixelSize: 14
        color: Theme.dim
        wrapMode: Text.Wrap
        lineHeight: 1.25
        Layout.fillWidth: true
    }
    component Mono: Text {
        font.family: Theme.mono
        font.pixelSize: 11
        font.letterSpacing: 1
        color: Theme.faint
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }

    ColumnLayout {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.topMargin: 36
        anchors.bottomMargin: 28
        width: Math.min(680, parent.width - 64)
        spacing: 18

        RowLayout {
            spacing: 12
            Grid {
                columns: 2
                spacing: 3
                Repeater {
                    model: 4
                    delegate: Rectangle { width: 9; height: 9; color: index === 3 ? Theme.accent : Theme.line2 }
                }
            }
            Text {
                text: "MULTIBIT"
                font.family: Theme.mono
                font.pixelSize: 14
                font.weight: Font.DemiBold
                font.letterSpacing: 2.4
                color: Theme.text
            }
            Item { Layout.fillWidth: true }
            Text {
                text: qsTr("SETUP  %1 / %2").arg(onboarding.position + 1).arg(onboarding.steps.length)
                font.family: Theme.mono
                font.pixelSize: 11
                font.letterSpacing: 1.2
                color: Theme.faint
                Accessible.name: qsTr("Step %1 of %2").arg(onboarding.position + 1).arg(onboarding.steps.length)
            }
        }
        Rectangle { Layout.fillWidth: true; height: 1; color: Theme.line }

        StackLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            currentIndex: onboarding.step

            // ---- Welcome ------------------------------------------------------------
            ColumnLayout {
                spacing: 16
                Heading { text: qsTr("Welcome to MultiBit"); Layout.topMargin: 12 }
                Body {
                    text: qsTr("One app for the desktop tools you would otherwise install separately. "
                               + "A background daemon does the work; this window and the command line just control it.")
                }
                Repeater {
                    model: L.features
                    delegate: RowLayout {
                        Layout.fillWidth: true
                        spacing: 12
                        Rectangle { width: 6; height: 6; color: Theme.accent; Layout.alignment: Qt.AlignTop; Layout.topMargin: 7 }
                        Text {
                            text: modelData.name
                            font.family: Theme.sans
                            font.pixelSize: 14
                            font.weight: Font.Medium
                            color: Theme.text
                            Layout.preferredWidth: 170
                        }
                        Text {
                            text: modelData.what
                            font.family: Theme.sans
                            font.pixelSize: 14
                            color: Theme.dim
                            wrapMode: Text.Wrap
                            Layout.fillWidth: true
                        }
                    }
                }
                Item { Layout.fillHeight: true }
                RowLayout {
                    spacing: 10
                    Rectangle {
                        width: 8; height: 8; radius: 4
                        color: daemon.connected ? Theme.ok : Theme.bad
                    }
                    Text {
                        text: daemon.connected ? qsTr("Daemon is running") : qsTr("Waiting for the daemon to start\u2026")
                        font.family: Theme.mono
                        font.pixelSize: 12
                        color: daemon.connected ? Theme.dim : Theme.bad
                    }
                }
            }

            // ---- Permissions ----------------------------------------------------------
            ColumnLayout {
                spacing: 12
                Heading { text: qsTr("Allow access"); Layout.topMargin: 12 }
                Body {
                    text: qsTr("macOS keeps each of these off until you allow it. Grant what you plan to use; "
                               + "you can come back to this later. The daemon checks again every second or two, "
                               + "so the status here updates as soon as you flip a switch in System Settings.")
                }
                Mono {
                    text: L.summary(onboarding.perms)
                    color: L.missingRequired(onboarding.perms).length === 0 ? Theme.ok : Theme.warn
                }
                ErrorNote { message: permPoll.error; Layout.fillWidth: true }
                ScrollView {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    contentWidth: availableWidth
                    clip: true
                    ColumnLayout {
                        width: parent.width
                        spacing: 10
                        Repeater {
                            model: onboarding.perms
                            delegate: Rectangle {
                                Layout.fillWidth: true
                                implicitHeight: row.implicitHeight + 28
                                color: Theme.bg1
                                border.width: 1
                                border.color: modelData.state === "granted" ? Qt.alpha(Theme.ok, 0.4) : Theme.line
                                radius: Theme.radius
                                Accessible.role: Accessible.Grouping
                                Accessible.name: modelData.name + ", " + L.stateLabel(modelData.state, modelData.active)

                                RowLayout {
                                    id: row
                                    anchors.fill: parent
                                    anchors.margins: 14
                                    spacing: 16
                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 5
                                        RowLayout {
                                            spacing: 10
                                            Text {
                                                text: modelData.name
                                                font.family: Theme.sans
                                                font.pixelSize: 15
                                                font.weight: Font.DemiBold
                                                color: Theme.text
                                            }
                                            Badge {
                                                text: L.stateLabel(modelData.state, modelData.active)
                                                tone: Theme[L.stateTone(modelData.state, modelData.optional, modelData.active)]
                                            }
                                            Badge { visible: modelData.optional; text: qsTr("optional") }
                                        }
                                        Text {
                                            text: modelData.description
                                            font.family: Theme.sans
                                            font.pixelSize: 13
                                            color: Theme.dim
                                            wrapMode: Text.Wrap
                                            Layout.fillWidth: true
                                        }
                                        Text {
                                            text: qsTr("Used by: %1").arg(modelData.required_for.join(", "))
                                            font.family: Theme.mono
                                            font.pixelSize: 11
                                            color: Theme.faint
                                            wrapMode: Text.Wrap
                                            Layout.fillWidth: true
                                        }
                                        Text {
                                            visible: modelData.state === "granted" && modelData.active === false
                                            text: qsTr("Allowed. MultiBit restarts its background service by itself to apply this; use Restart MultiBit below if it does not.")
                                            font.family: Theme.mono
                                            font.pixelSize: 11
                                            color: Theme.warn
                                            wrapMode: Text.Wrap
                                            Layout.fillWidth: true
                                        }
                                    }
                                    ColumnLayout {
                                        visible: modelData.state !== "granted"
                                        spacing: 6
                                        Button {
                                            text: qsTr("Allow")
                                            highlighted: true
                                            Layout.fillWidth: true
                                            Accessible.name: qsTr("Allow %1").arg(modelData.name)
                                            onClicked: Api.call("permissions.request", { id: modelData.id },
                                                                function () { permPoll.refresh() })
                                        }
                                        Button {
                                            text: qsTr("Open settings")
                                            Layout.fillWidth: true
                                            Accessible.name: qsTr("Open System Settings for %1").arg(modelData.name)
                                            onClicked: Api.call("permissions.open_settings", { id: modelData.id })
                                        }
                                    }
                                    Text {
                                        visible: modelData.state === "granted"
                                        text: "\u2713"
                                        font.pixelSize: 22
                                        color: Theme.ok
                                    }
                                }
                            }
                        }
                        Mono {
                            Layout.topMargin: 4
                            text: qsTr("Started the daemon from a terminal? macOS then asks for that terminal app, not MultiBit.")
                        }
                    }
                }
            }

            // ---- Done -----------------------------------------------------------------
            ColumnLayout {
                spacing: 16
                Heading { text: qsTr("You are set"); Layout.topMargin: 12 }
                Body {
                    visible: L.missingRequired(onboarding.perms).length > 0
                    color: Theme.warn
                    text: qsTr("Still not allowed: %1. Features that need them stay off until you do; "
                               + "a banner at the top of the app will remind you.")
                        .arg(L.missingRequired(onboarding.perms).map(p => p.name).join(", "))
                }
                Body {
                    visible: L.missingRequired(onboarding.perms).length === 0
                    text: qsTr("Everything MultiBit needs is allowed.")
                }
                Repeater {
                    model: L.tips
                    delegate: RowLayout {
                        Layout.fillWidth: true
                        spacing: 12
                        Rectangle { width: 6; height: 6; color: Theme.accent; Layout.alignment: Qt.AlignTop; Layout.topMargin: 7 }
                        Body { text: modelData }
                    }
                }
                Item { Layout.fillHeight: true }
            }
        }

        Rectangle { Layout.fillWidth: true; height: 1; color: Theme.line }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Button {
                text: qsTr("Back")
                visible: onboarding.position > 0
                onClicked: onboarding.back()
            }
            Item { Layout.fillWidth: true }
            Button {
                visible: onboarding.step === 1 && L.pendingRestart(onboarding.perms)
                text: qsTr("Restart MultiBit")
                Accessible.name: qsTr("Restart MultiBit to apply permissions")
                onClicked: lifecycle.restart()
            }
            Button {
                visible: onboarding.position < onboarding.steps.length - 1 && onboarding.step !== 0
                text: qsTr("Skip for now")
                onClicked: onboarding.next()
            }
            Button {
                visible: onboarding.position < onboarding.steps.length - 1
                text: qsTr("Continue")
                highlighted: true
                enabled: daemon.connected
                onClicked: onboarding.next()
            }
            Button {
                visible: onboarding.position === onboarding.steps.length - 1
                text: qsTr("Start using MultiBit")
                highlighted: true
                enabled: daemon.connected
                onClicked: onboarding.finish()
            }
        }
    }
}
