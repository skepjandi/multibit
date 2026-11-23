import QtQuick
import OWStyle

// Polls one daemon method while `active` and the daemon is connected. Pages bind
// `active: page.visible` so hidden pages cost nothing.
QtObject {
    id: poll

    property string method
    property var params: ({})
    property int interval: 2000
    property bool active: true

    property var result: null
    property string error: ""
    property bool loaded: false
    property bool busy: false
    property bool again: false

    signal updated()

    readonly property bool running: active && daemon.connected && method !== ""

    function refresh() {
        if (!running)
            return
        if (busy) {
            again = true
            return
        }
        busy = true
        again = false
        daemon.call(method, params, function (res, err) {
            busy = false
            if (err !== "") {
                error = err
            } else {
                error = ""
                result = res
                loaded = true
                updated()
            }
            if (again)
                refresh()
        })
    }

    onParamsChanged: refresh()

    property Timer timer: Timer {
        interval: poll.interval
        repeat: true
        running: poll.running
        triggeredOnStart: true
        onTriggered: poll.refresh()
    }
}
