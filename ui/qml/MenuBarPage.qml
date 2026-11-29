import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "menubar/MenuBarLogic.js" as L

// Menu bar manager (macOS). All state lives here; the cards in qml/menubar/ read it and call
// change() / act() / moveItem(). Everything talks to the daemon's `menubar.*` methods only, and
// polls only while the page is visible.
ScrollView {
    id: menuPage
    contentWidth: availableWidth
    clip: true

    // ---- availability ---------------------------------------------------------------------
    readonly property bool macosOnly: [statusPoll.error, settingsPoll.error, itemsPoll.error]
        .some(e => e.indexOf("only available on macOS") >= 0) || status.supported === false
    readonly property var status: statusPoll.result || ({})
    readonly property bool waiting: !macosOnly && !statusPoll.loaded && statusPoll.error === ""
    readonly property bool helperProblem: !macosOnly && statusPoll.error !== ""
    readonly property bool helperStopped: !macosOnly && statusPoll.loaded && statusPoll.error === "" && status.running === false
    // The daemon starts the helper on the first non-status call, which settings.get provides. That
    // call is held back until the helper already runs or the user turned the manager on: opening
    // this page alone must not launch a process that rearranges the menu bar.
    property bool turnedOn: false
    readonly property bool needsIntro: helperStopped && !turnedOn && !status.error && status.helper_found !== false
    readonly property bool starting: helperStopped && turnedOn && !status.error && settingsPoll.error === "" && !settingsPoll.loaded
    function turnOn() {
        turnedOn = true
        // Saved by the helper, so it also starts with the daemon next time.
        Api.call("menubar.settings.set", { enabled: true }, function () {
            statusPoll.refresh()
            settingsPoll.refresh()
        })
    }
    readonly property string helperMessage: statusPoll.error || (status.error ? String(status.error) : "")
        || settingsPoll.error || qsTr("The helper is not running.")
    function retry() {
        statusPoll.refresh()
        settingsPoll.refresh()
    }
    readonly property bool ready: !macosOnly && statusPoll.loaded && !helperProblem && !helperStopped
    // Side-by-side cards need roughly a 1280 px window; narrower windows stack them.
    readonly property bool wide: availableWidth >= 980
    readonly property bool polling: menuPage.visible && !macosOnly
    readonly property var perms: status.permissions || ({})
    readonly property bool screenOk: perms.screen_recording !== false

    // ---- settings: optimistic UI with rollback --------------------------------------------
    property var settings: ({})        // what the controls show
    property var committed: ({})       // last value confirmed by the helper
    property var queued: ({})          // patch not yet sent
    property bool inFlight: false
    property string settingsError: ""  // last failed settings.set, or settings_error from status
    property var flushWaiters: []

    DaemonPoll {
        id: statusPoll
        method: "menubar.status"
        interval: 2000
        active: menuPage.polling
    }
    DaemonPoll {
        id: settingsPoll
        method: "menubar.settings.get"
        interval: 5000
        active: menuPage.polling && (menuPage.turnedOn || status.running === true)
        onUpdated: {
            // Never overwrite an edit that is still on its way to the helper.
            if (!menuPage.inFlight && L.isEmpty(menuPage.queued) && !debounce.running) {
                menuPage.committed = result
                menuPage.settings = result
            }
        }
    }
    Timer { id: debounce; interval: 300; onTriggered: menuPage.flush() }

    // Applies `patch` to the UI at once and sends it (after a short debounce unless `immediate`).
    function change(patch, immediate) {
        settings = L.merge(settings, patch)
        queued = L.merge(queued, patch)
        if (immediate)
            flush()
        else
            debounce.restart()
    }
    function flush() {
        debounce.stop()
        if (inFlight || L.isEmpty(queued))
            return
        const patch = queued
        queued = ({})
        inFlight = true
        Api.call("menubar.settings.set", patch, function (result, error) {
            inFlight = false
            if (error === "") {
                committed = result
                settingsError = ""
                settings = L.isEmpty(queued) ? result : L.merge(result, queued)
            } else {
                queued = ({})
                settings = committed
                settingsError = qsTr("Could not save the setting: %1").arg(error)
            }
            if (!L.isEmpty(queued))
                flush()
            else
                drainWaiters()
        })
    }
    // Runs `then` once every edit made so far has reached the helper.
    function flushNow(then) {
        if (!inFlight && L.isEmpty(queued)) {
            then()
            return
        }
        flushWaiters = flushWaiters.concat([then])
        flush()
    }
    function drainWaiters() {
        const waiters = flushWaiters
        flushWaiters = []
        waiters.forEach(w => w())
    }
    readonly property string helperSettingsError: status.settings_error ? String(status.settings_error) : ""
    onHelperSettingsErrorChanged: if (helperSettingsError !== "") settingsError = qsTr("The helper reports a settings problem: %1").arg(helperSettingsError)

    // ---- actions ---------------------------------------------------------------------------
    function act(method, params, then) {
        Api.call(method, params, function (res, err) {
            statusPoll.refresh()
            if (then)
                then(res, err)
        })
    }
    function toggleSection(section) { act("menubar.toggle", { section: section }) }
    function requestPermission(which) {
        act("menubar.permissions.request", { which: which }, function () { statusPoll.refresh() })
    }

    // ---- items -----------------------------------------------------------------------------
    property var rawItems: []
    property var pending: null         // { params } while a menubar.move is running
    property string layoutError: ""
    readonly property bool moving: pending !== null
    readonly property bool dragging: layoutEditor.dragging
    readonly property string itemsError: itemsPoll.error
    readonly property var items: pending
        ? L.applyMove(rawItems, pending.params.id, pending.params.section, pending.params.before, pending.params.after)
        : rawItems

    DaemonPoll {
        id: itemsPoll
        method: "menubar.items"
        params: ({ include_own: true })
        interval: 3000
        active: menuPage.polling && menuPage.ready && !menuPage.moving && !menuPage.dragging
        onUpdated: if (!menuPage.moving) menuPage.setItems(result)
    }
    function setItems(list) {
        // The daemon client hands back a QVariantList wrapper, not a JS Array.
        rawItems = list ? Array.from(list) : []
        pruneImages()
    }
    // `menubar.move` never moves the pointer: the helper only validates and answers with an
    // instruction (Cmd-drag by hand). The list shows the move at once and snaps back with that message.
    function moveItem(params) {
        if (moving)
            return
        layoutError = ""
        pending = { params: params }
        daemon.call("menubar.move", params, function (res, err) {
            if (err !== "")
                layoutError = qsTr("Move failed: %1").arg(err)
            daemon.call("menubar.items", { include_own: true }, function (list, e2) {
                if (e2 === "")
                    setItems(list)
                pending = null
                statusPoll.refresh()
            })
        })
    }
    function clickItem(item, button) {
        layoutError = ""
        Api.call("menubar.click", { id: item.id, button: button }, function (res, err) {
            if (err !== "")
                layoutError = qsTr("Click failed: %1").arg(err)
            itemsPoll.refresh()
        })
    }

    // ---- item images: lazy, cached per id + frame, one request at a time -------------------
    property var imageCache: ({})      // key -> data URL ("" when unavailable)
    property var imageQueue: []
    property bool imageBusy: false
    property int imageRev: 0           // bumped whenever the cache changes
    property int imageGen: 0           // bumped when the cache is dropped, tiles ask again

    function imageUrl(item, rev) {
        const v = imageCache[L.imageKey(item)]
        return v === undefined ? "" : v
    }
    function ensureImage(item) {
        if (!item || !item.id || !screenOk)
            return
        const key = L.imageKey(item)
        if (imageCache[key] !== undefined || imageQueue.some(q => q.key === key))
            return
        imageQueue = imageQueue.concat([{ key: key, id: item.id }])
        pumpImages()
    }
    function pumpImages() {
        if (imageBusy || imageQueue.length === 0)
            return
        const next = imageQueue[0]
        imageQueue = imageQueue.slice(1)
        imageBusy = true
        daemon.call("menubar.item_image", { id: next.id }, function (res, err) {
            imageBusy = false
            imageCache[next.key] = err === "" ? L.dataUrl(res) : ""
            imageRev++
            pumpImages()
        })
    }
    function pruneImages() {
        const keep = {}
        rawItems.forEach(i => { keep[L.imageKey(i)] = true })
        let changed = false
        for (const k of Object.keys(imageCache)) {
            if (!keep[k]) {
                delete imageCache[k]
                changed = true
            }
        }
        if (changed)
            imageRev++
    }
    onScreenOkChanged: {
        imageCache = ({})
        imageQueue = []
        imageRev++
        imageGen++
    }

    // ---- view ------------------------------------------------------------------------------
    readonly property bool hiddenOpen: L.get(status, "sections.hidden.expanded", false) === true

    ColumnLayout {
        width: menuPage.availableWidth
        spacing: 0

        PageHeader {
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            title: qsTr("Menu Bar")
            subtitle: menuPage.macosOnly ? qsTr("macOS only")
                : menuPage.ready ? qsTr("helper %1  \u00b7  %2 item(s)  \u00b7  hidden section %3")
                    .arg(menuPage.status.version || "?").arg(menuPage.items.length).arg(menuPage.hiddenOpen ? qsTr("shown") : qsTr("collapsed"))
                : menuPage.waiting ? (daemon.connected ? qsTr("connecting to the menu bar helper\u2026") : qsTr("the daemon is not running"))
                : qsTr("menu bar helper unavailable")
            Button {
                visible: menuPage.ready
                text: menuPage.hiddenOpen ? qsTr("Hide items") : qsTr("Show hidden items")
                highlighted: true
                Accessible.name: menuPage.hiddenOpen ? qsTr("Hide hidden items") : qsTr("Show hidden items")
                onClicked: menuPage.toggleSection("hidden")
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 22
            Layout.bottomMargin: 28
            spacing: 14

            MbNotice {
                visible: menuPage.macosOnly
                title: qsTr("Not available on this system")
                message: qsTr("Menu bar management is only available on macOS.")
                hint: qsTr("Windows and Linux have no macOS-style menu bar to hide or rearrange; nothing here needs your attention.")
            }
            MbNotice {
                visible: menuPage.needsIntro
                title: qsTr("Menu bar manager is off")
                message: qsTr("It adds two small divider items to your menu bar so you can hide, show and rearrange the items to their right. "
                              + "Nothing changes until you turn it on, and quitting MultiBit puts every item back.")
                hint: qsTr("Moving items needs Accessibility; item previews need Screen Recording. Previews never move your pointer. "
                           + "On a Mac with a notch, keep a few items free first: macOS hides items that do not fit.")
                actionText: qsTr("Turn on")
                onAction: menuPage.turnOn()
            }
            MbNotice {
                visible: menuPage.waiting || menuPage.starting
                title: daemon.connected ? qsTr("Connecting") : qsTr("Daemon offline")
                message: !daemon.connected ? qsTr("The daemon is not running, so there is no menu bar state to show.")
                    : menuPage.starting ? qsTr("Starting the menu bar helper\u2026") : qsTr("Waiting for the menu bar helper to answer\u2026")
                hint: daemon.connected ? "" : qsTr("Start multibitd; this page connects by itself.")
            }
            MbNotice {
                visible: (menuPage.helperProblem || menuPage.helperStopped) && !menuPage.starting && !menuPage.needsIntro
                tone: Theme.bad
                title: qsTr("Menu bar helper unavailable")
                message: menuPage.helperMessage
                hint: qsTr("The daemon starts multibit-menubar on first use. Make sure it sits next to multibitd (or on PATH), then retry.")
                actionText: qsTr("Retry")
                onAction: menuPage.retry()
            }

            ColumnLayout {
                visible: menuPage.ready
                Layout.fillWidth: true
                spacing: 14

                MbOverview { page: menuPage }
                MbLayoutEditor { id: layoutEditor; page: menuPage }
                GridLayout {
                    Layout.fillWidth: true
                    columns: menuPage.wide ? 2 : 1
                    columnSpacing: 14
                    rowSpacing: 14
                    MbBehavior { page: menuPage }
                    MbSpacing { page: menuPage }
                }
                MbAppearance { page: menuPage }
                MbHotkeys { page: menuPage }
            }
        }
    }
}
