import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "update/UpdateLogic.js" as L

// Settings card: check for a newer release, download and verify it, restart into it.
Card {
    id: card
    title: qsTr("Updates")
    meta: qsTr("MultiBit %1").arg(card.st ? card.st.current : "")
    Layout.fillWidth: true

    readonly property var st: poll.result
    property string actionError: ""

    DaemonPoll {
        id: poll
        method: "update.status"
        // Quick while something is happening so the progress bar moves.
        interval: L.busy(card.st) ? 500 : 5000
        active: card.visible
    }

    function act(method, params) {
        actionError = ""
        Api.call(method, params, function (result, error) {
            actionError = error
            poll.refresh()
        })
    }
    function restartNow() {
        actionError = ""
        Api.call("update.apply", { ui_pid: lifecycle.pid() }, function (result, error) {
            actionError = error
            // The daemon swaps the app in once this process is gone.
            if (error === "")
                lifecycle.quit()
        })
    }

    ErrorNote { message: poll.error || card.actionError || (card.st && card.st.error ? card.st.error : ""); Layout.fillWidth: true }

    Text {
        text: L.headline(card.st)
        font.family: Theme.sans
        font.pixelSize: 13
        color: card.st && card.st.available ? Theme.text : Theme.dim
        wrapMode: Text.Wrap
        Layout.fillWidth: true
        Accessible.role: Accessible.StaticText
        Accessible.name: text
    }

    ProgressBar {
        visible: !!card.st && (card.st.phase === "downloading" || card.st.phase === "staging")
        Layout.fillWidth: true
        implicitHeight: 12
        indeterminate: !!card.st && card.st.phase === "staging"
        value: card.st ? card.st.progress : 0
        Accessible.name: qsTr("Download progress")
    }

    Text {
        visible: !!card.st && !!card.st.install_blocker && L.needsManualInstall(card.st)
        text: card.st && card.st.install_blocker ? card.st.install_blocker : ""
        font.family: Theme.sans
        font.pixelSize: 12
        color: Theme.faint
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }

    Rectangle {
        visible: !!card.st && card.st.available === true && !!card.st.notes
        Layout.fillWidth: true
        implicitHeight: Math.min(notes.implicitHeight + 16, 160)
        color: Theme.bg0
        border.width: 1
        border.color: Theme.line
        radius: Theme.radius
        clip: true
        Flickable {
            anchors.fill: parent
            anchors.margins: 8
            contentHeight: notes.implicitHeight
            boundsBehavior: Flickable.StopAtBounds
            clip: true
            ScrollBar.vertical: ScrollBar {}
            Text {
                id: notes
                width: parent.width
                text: card.st && card.st.notes ? card.st.notes : ""
                font.family: Theme.mono
                font.pixelSize: 11
                color: Theme.dim
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 8
        Switch {
            text: qsTr("Check once a day")
            checked: !!card.st && card.st.auto_check === true
            enabled: !!card.st
            Accessible.name: qsTr("Check for updates once a day")
            onToggled: card.act("update.set_auto_check", { enabled: checked })
        }
        Item { Layout.fillWidth: true }
        Button {
            text: qsTr("Check now")
            enabled: !!card.st && !L.busy(card.st) && card.st.phase !== "ready"
            Accessible.name: qsTr("Check for updates")
            onClicked: card.act("update.check", {})
        }
        Button {
            visible: L.needsManualInstall(card.st)
            text: qsTr("Open release page")
            Accessible.name: qsTr("Open the release page")
            onClicked: Qt.openUrlExternally(card.st.release_url)
        }
        Button {
            visible: L.canInstall(card.st)
            text: qsTr("Download and install")
            highlighted: true
            Accessible.name: qsTr("Download and install the update")
            onClicked: card.act("update.install", {})
        }
        Button {
            visible: !!card.st && card.st.phase === "ready"
            text: qsTr("Restart to update")
            highlighted: true
            Accessible.name: qsTr("Restart MultiBit to finish the update")
            onClicked: card.restartNow()
        }
    }
}
