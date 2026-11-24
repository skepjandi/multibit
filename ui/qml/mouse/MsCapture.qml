import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle

// "Press a mouse button": asks the daemon for the next button press (and the keyboard modifiers
// held with it). Shows a countdown while waiting; cancelling ignores a late answer.
RowLayout {
    id: capture
    readonly property int timeoutSeconds: 10
    property bool waiting: false
    property string error: ""
    property int secondsLeft: 0
    property int token: 0
    signal captured(int button, var modifiers)
    spacing: 8

    function start() {
        error = ""
        waiting = true
        secondsLeft = timeoutSeconds
        token++
        const mine = token
        daemon.call("mouse.capture_button", { timeout_ms: timeoutSeconds * 1000 }, function (res, err) {
            if (mine !== token)
                return
            waiting = false
            if (err !== "")
                error = err
            else
                capture.captured(res.button, Array.from(res.modifiers || []))
        })
    }
    function cancel() {
        token++
        waiting = false
    }

    Timer {
        interval: 1000
        repeat: true
        running: capture.waiting
        onTriggered: capture.secondsLeft = Math.max(0, capture.secondsLeft - 1)
    }

    Button {
        text: capture.waiting ? qsTr("Waiting\u2026 press a button (%1 s)").arg(capture.secondsLeft) : qsTr("Press a mouse button")
        enabled: !capture.waiting
        Accessible.name: qsTr("Capture a mouse button press")
        onClicked: capture.start()
    }
    Button {
        visible: capture.waiting
        text: qsTr("Cancel")
        Accessible.name: qsTr("Cancel button capture")
        onClicked: capture.cancel()
    }
    ErrorNote { message: capture.error; Layout.maximumWidth: 260 }
}
