import QtQuick
import OWStyle
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import "Format.js" as Format

ScrollView {
    id: page
    contentWidth: availableWidth
    clip: true

    readonly property var displays: (current.result && current.result.displays) || []
    readonly property var library: libraryPoll.result || []
    readonly property var live: liveStatus.result || ({ running: false, items: [] })
    readonly property var scenes: scenesPoll.result || []
    readonly property var rotationState: rotateStatus.result || ({ running: false })
    readonly property var modes: ["fill", "fit", "stretch", "center", "tile"]
    property var selected: null

    function target(params) {
        if (displayBox.currentIndex > 0)
            params.display = page.displays[displayBox.currentIndex - 1].id
        params.mode = page.modes[modeBox.currentIndex]
        return params
    }
    function refreshAll() {
        current.refresh(); libraryPoll.refresh(); liveStatus.refresh(); rotateStatus.refresh()
    }
    function run(method, params) { Api.call(method, params, () => page.refreshAll()) }
    function isImage(item) { return item.kind === "image" || item.kind === "gif" }

    DaemonPoll { id: current; method: "wallpaper.get"; interval: 4000; active: page.visible }
    DaemonPoll { id: libraryPoll; method: "wallpaper.library.list"; interval: 4000; active: page.visible }
    DaemonPoll { id: liveStatus; method: "wallpaper.live.status"; interval: 3000; active: page.visible }
    DaemonPoll { id: scenesPoll; method: "wallpaper.live.scenes"; interval: 60000; active: page.visible }
    DaemonPoll { id: rotateStatus; method: "wallpaper.rotate.status"; interval: 3000; active: page.visible }

    function stopLive() {
        page.run("wallpaper.live.stop", displayBox.currentIndex > 0
            ? { display: page.displays[displayBox.currentIndex - 1].id } : {})
    }
    function liveSceneActive(id) {
        return (page.live.items || []).some(i => i.path === id)
    }

    component Caption: Text {
        font.family: Theme.mono
        font.pixelSize: 11
        font.letterSpacing: 1
        font.capitalization: Font.AllUppercase
        color: Theme.faint
    }
    component DataText: Text {
        font.family: Theme.mono
        font.pixelSize: 12
        color: Theme.dim
        elide: Text.ElideMiddle
    }

    ColumnLayout {
        width: page.availableWidth
        spacing: 0

        PageHeader {
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            title: qsTr("Wallpapers")
            subtitle: qsTr("%1 in library  \u00b7  %2 display(s)  \u00b7  live %3  \u00b7  rotation %4")
                .arg(page.library.length).arg(page.displays.length)
                .arg(page.live.running ? qsTr("on") : qsTr("off"))
                .arg(page.rotationState.running ? qsTr("on") : qsTr("off"))
            Button {
                text: qsTr("Add wallpaper\u2026")
                highlighted: true
                Accessible.name: qsTr("Add wallpaper to library")
                onClicked: addDialog.open()
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 22
            Layout.bottomMargin: 28
            spacing: 14

            GridLayout {
                Layout.fillWidth: true
                columns: width > 900 ? 2 : 1
                columnSpacing: 14
                rowSpacing: 14

                Card {
                    title: qsTr("Target")
                    meta: qsTr("applies to Set and Live")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    GridLayout {
                        columns: 2
                        columnSpacing: 14
                        rowSpacing: 8
                        Layout.fillWidth: true
                        Caption { text: qsTr("Display") }
                        Caption { text: qsTr("Scaling mode") }
                        ComboBox {
                            id: displayBox
                            Layout.fillWidth: true
                            Accessible.name: qsTr("Display")
                            model: [qsTr("All displays")].concat(page.displays.map(d => qsTr("Display %1").arg(d.id)))
                        }
                        ComboBox {
                            id: modeBox
                            Layout.fillWidth: true
                            Accessible.name: qsTr("Scaling mode")
                            model: [qsTr("Fill"), qsTr("Fit"), qsTr("Stretch"), qsTr("Center"), qsTr("Tile")]
                        }
                    }
                    Rectangle { Layout.fillWidth: true; height: 1; color: Theme.line; Layout.topMargin: 4 }
                    Repeater {
                        model: page.displays
                        delegate: RowLayout {
                            Layout.fillWidth: true
                            spacing: 10
                            Badge { text: qsTr("D%1").arg(modelData.id) }
                            DataText {
                                text: modelData.path || qsTr("(unknown)")
                                Layout.fillWidth: true
                            }
                        }
                    }
                    DataText {
                        visible: page.displays.length === 0
                        text: qsTr("No displays reported.")
                        color: Theme.faint
                        Layout.fillWidth: true
                    }
                    ErrorNote { message: current.error; Layout.fillWidth: true }
                }

                Card {
                    title: qsTr("Live wallpaper")
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.preferredWidth: 1
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10
                        Badge {
                            text: qsTr("live")
                            tone: page.live.running ? Theme.ok : Theme.dim
                            Accessible.name: page.live.running ? qsTr("Live wallpaper running") : qsTr("Live wallpaper not running")
                        }
                        DataText {
                            text: page.live.running ? qsTr("running") : qsTr("not running")
                            color: page.live.running ? Theme.ok : Theme.faint
                        }
                        Item { Layout.fillWidth: true }
                        CheckBox { id: mutedBox; text: qsTr("Muted"); checked: true }
                        Button {
                            text: qsTr("Stop")
                            enabled: page.live.running
                            onClicked: page.stopLive()
                        }
                    }
                    Repeater {
                        model: page.live.items || []
                        delegate: DataText {
                            text: qsTr("D%1  %2  pid %3").arg(modelData.display).arg(modelData.path).arg(modelData.pid)
                            Layout.fillWidth: true
                        }
                    }
                    Caption { text: qsTr("Built-in scenes"); Layout.topMargin: 4 }
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        Repeater {
                            model: page.scenes
                            delegate: Rectangle {
                                id: scene
                                readonly property bool active: page.liveSceneActive(modelData.id)
                                Layout.fillWidth: true
                                Layout.preferredWidth: 1
                                implicitHeight: 56
                                radius: Theme.radius
                                color: sceneArea.containsMouse || sceneArea.activeFocus ? Theme.bg3 : Theme.bg2
                                border.width: 1
                                border.color: active ? Theme.accent : (sceneArea.activeFocus ? Theme.line2 : Theme.line)
                                activeFocusOnTab: true
                                Accessible.role: Accessible.Button
                                Accessible.name: qsTr("Start scene %1").arg(modelData.name)
                                Keys.onSpacePressed: sceneArea.clicked(null)
                                Keys.onReturnPressed: sceneArea.clicked(null)
                                ColumnLayout {
                                    anchors.centerIn: parent
                                    spacing: 2
                                    Text {
                                        text: modelData.name
                                        font.family: Theme.sans
                                        font.pixelSize: 13
                                        font.weight: Font.Medium
                                        color: scene.active ? Theme.accent : Theme.text
                                        Layout.alignment: Qt.AlignHCenter
                                    }
                                    Text {
                                        text: scene.active ? qsTr("playing") : modelData.id
                                        font.family: Theme.mono
                                        font.pixelSize: 10
                                        color: Theme.faint
                                        Layout.alignment: Qt.AlignHCenter
                                    }
                                }
                                MouseArea {
                                    id: sceneArea
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: page.run("wallpaper.live.start", page.target({ path: modelData.id, muted: mutedBox.checked }))
                                }
                            }
                        }
                    }
                    DataText {
                        visible: scenesPoll.loaded && page.scenes.length === 0
                        text: qsTr("No built-in scenes available.")
                        color: Theme.faint
                    }
                    ErrorNote { message: liveStatus.error; Layout.fillWidth: true }
                    ErrorNote { message: scenesPoll.error; Layout.fillWidth: true }
                }
            }

            Card {
                title: qsTr("Library")
                meta: qsTr("%1 item(s)").arg(page.library.length)
                Layout.fillWidth: true
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    TextField {
                        id: addPath
                        Layout.fillWidth: true
                        font.family: Theme.mono
                        placeholderText: qsTr("Path of an image, gif or video to add")
                        Accessible.name: qsTr("Wallpaper path")
                        onAccepted: addButton.clicked()
                    }
                    Button { text: qsTr("Browse\u2026"); onClicked: addDialog.open() }
                    Button {
                        id: addButton
                        text: qsTr("Add to library")
                        highlighted: true
                        enabled: addPath.text.trim() !== ""
                        onClicked: Api.call("wallpaper.library.add", { path: addPath.text.trim() }, function (r, e) {
                            if (e === "") addPath.text = ""
                            libraryPoll.refresh()
                        })
                    }
                }
                ErrorNote { message: libraryPoll.error; Layout.fillWidth: true }
                ColumnLayout {
                    visible: libraryPoll.loaded && page.library.length === 0
                    Layout.fillWidth: true
                    Layout.topMargin: 18
                    Layout.bottomMargin: 18
                    spacing: 6
                    Text {
                        text: qsTr("The library is empty")
                        font.family: Theme.mono
                        font.pixelSize: 13
                        color: Theme.dim
                        horizontalAlignment: Text.AlignHCenter
                        Layout.fillWidth: true
                    }
                    Text {
                        text: qsTr("Add images, gifs or videos to build a rotation.")
                        font.family: Theme.mono
                        font.pixelSize: 11
                        color: Theme.faint
                        horizontalAlignment: Text.AlignHCenter
                        Layout.fillWidth: true
                    }
                    Button {
                        text: qsTr("Add wallpaper\u2026")
                        Layout.alignment: Qt.AlignHCenter
                        Layout.topMargin: 6
                        onClicked: addDialog.open()
                    }
                }
                Flow {
                    Layout.fillWidth: true
                    spacing: 12
                    Repeater {
                        model: page.library
                        delegate: Rectangle {
                            id: tile
                            readonly property var item: modelData
                            readonly property bool isSel: page.selected === item.path
                            width: 204
                            height: tileCol.implicitHeight + 16
                            radius: Theme.radius
                            color: tileHover.hovered || isSel ? Theme.bg2 : Theme.bg1
                            border.width: isSel ? 2 : 1
                            border.color: isSel ? Theme.accent : (tileHover.hovered ? Theme.line2 : Theme.line)
                            activeFocusOnTab: true
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTr("%1, %2").arg(item.name).arg(item.kind)
                            Keys.onSpacePressed: page.selected = item.path
                            Keys.onReturnPressed: page.selected = item.path
                            HoverHandler { id: tileHover }
                            TapHandler { onTapped: { page.selected = item.path; tile.forceActiveFocus() } }
                            ColumnLayout {
                                id: tileCol
                                x: 8; y: 8
                                width: parent.width - 16
                                spacing: 6
                                Rectangle {
                                    Layout.fillWidth: true
                                    Layout.preferredHeight: 104
                                    color: Theme.bg0
                                    clip: true
                                    Image {
                                        anchors.fill: parent
                                        visible: page.isImage(tile.item)
                                        source: page.isImage(tile.item) ? Format.fileUrl(tile.item.path) : ""
                                        sourceSize.width: 400
                                        sourceSize.height: 210
                                        fillMode: Image.PreserveAspectCrop
                                        asynchronous: true
                                    }
                                    Text {
                                        anchors.centerIn: parent
                                        visible: !page.isImage(tile.item)
                                        text: tile.item.kind === "video" ? qsTr("VIDEO") : qsTr("SCENE")
                                        font.family: Theme.mono
                                        font.pixelSize: 11
                                        font.letterSpacing: 1.5
                                        color: Theme.faint
                                    }
                                }
                                Text {
                                    text: tile.item.name
                                    font.family: Theme.mono
                                    font.pixelSize: 12
                                    color: Theme.text
                                    elide: Text.ElideMiddle
                                    Layout.fillWidth: true
                                }
                                Text {
                                    text: tile.item.kind + "  \u00b7  " + Format.bytes(tile.item.size)
                                    font.family: Theme.mono
                                    font.pixelSize: 11
                                    color: Theme.faint
                                    Layout.fillWidth: true
                                }
                                RowLayout {
                                    spacing: 4
                                    Layout.fillWidth: true
                                    Button {
                                        visible: tile.item.kind === "image"
                                        text: qsTr("Set")
                                        Accessible.name: qsTr("Set %1 as wallpaper").arg(tile.item.name)
                                        onClicked: page.run("wallpaper.set", page.target({ path: tile.item.path }))
                                    }
                                    Button {
                                        visible: tile.item.kind !== "scene"
                                        text: qsTr("Live")
                                        Accessible.name: qsTr("Start %1 as live wallpaper").arg(tile.item.name)
                                        onClicked: page.run("wallpaper.live.start", page.target({ path: tile.item.path, muted: mutedBox.checked }))
                                    }
                                    Item { Layout.fillWidth: true }
                                    Button {
                                        flat: true
                                        text: qsTr("Remove")
                                        Accessible.name: qsTr("Remove %1").arg(tile.item.name)
                                        onClicked: {
                                            if (page.selected === tile.item.path)
                                                page.selected = null
                                            page.run("wallpaper.library.remove", { path: tile.item.path })
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            Card {
                title: qsTr("Online")
                meta: qsTr("free sources")
                Layout.fillWidth: true
                property var sources: []
                property var results: []
                property string status: ""
                property bool busy: false
                // currentIndex is -1 for a moment after the model is assigned
                readonly property var current: sources.length > 0 ? sources[Math.max(0, sourceBox.currentIndex)] : null
                id: online
                Component.onCompleted: Api.call("wallpaper.online.sources", {}, function (r, e) { if (e === "") online.sources = r })
                function search() {
                    busy = true; status = ""
                    Api.call("wallpaper.online.search", { source: current.id, query: onlineQuery.text.trim() }, function (r, e) {
                        online.busy = false
                        if (e === "") { online.results = r; online.status = r.length === 0 ? qsTr("No results.") : "" }
                        else online.status = e
                    })
                }
                function fetch(url, thenSet) {
                    busy = true; status = ""
                    Api.call("wallpaper.online.download", { url: url }, function (r, e) {
                        online.busy = false
                        if (e !== "") { online.status = e; return }
                        libraryPoll.refresh()
                        if (thenSet) page.run("wallpaper.set", page.target({ path: r.path }))
                    })
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    ComboBox {
                        id: sourceBox
                        Accessible.name: qsTr("Wallpaper source")
                        model: online.sources.map(s => s.name)
                    }
                    TextField {
                        id: onlineQuery
                        Layout.fillWidth: true
                        placeholderText: qsTr("Search (Wallhaven); empty shows the top list")
                        enabled: online.current !== null && online.current.id === "wallhaven"
                        Accessible.name: qsTr("Search wallpapers")
                        onAccepted: searchButton.clicked()
                    }
                    Button {
                        id: searchButton
                        text: qsTr("Search")
                        highlighted: true
                        enabled: !online.busy && online.sources.length > 0
                        onClicked: online.search()
                    }
                }
                DataText {
                    visible: online.sources.length > 0
                    text: online.current !== null ? online.current.license : ""
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                    Layout.fillWidth: true
                }
                ErrorNote { message: online.status; Layout.fillWidth: true }
                Flow {
                    Layout.fillWidth: true
                    spacing: 12
                    Repeater {
                        model: online.results
                        delegate: Rectangle {
                            id: otile
                            width: 204
                            height: ocol.implicitHeight + 16
                            radius: Theme.radius
                            color: Theme.bg1
                            border.width: 1
                            border.color: Theme.line
                            ColumnLayout {
                                id: ocol
                                x: 8; y: 8
                                width: parent.width - 16
                                spacing: 6
                                Rectangle {
                                    Layout.fillWidth: true
                                    Layout.preferredHeight: 104
                                    color: Theme.bg0
                                    clip: true
                                    Image {
                                        anchors.fill: parent
                                        source: modelData.thumb
                                        fillMode: Image.PreserveAspectCrop
                                        asynchronous: true
                                    }
                                }
                                Text {
                                    text: modelData.title
                                    font.family: Theme.mono
                                    font.pixelSize: 12
                                    color: Theme.text
                                    elide: Text.ElideRight
                                    Layout.fillWidth: true
                                }
                                Text {
                                    text: modelData.width + "\u00d7" + modelData.height
                                    font.family: Theme.mono
                                    font.pixelSize: 11
                                    color: Theme.faint
                                    Layout.fillWidth: true
                                }
                                RowLayout {
                                    spacing: 4
                                    Layout.fillWidth: true
                                    Button {
                                        text: qsTr("Set")
                                        enabled: !online.busy
                                        Accessible.name: qsTr("Download and set %1").arg(modelData.title)
                                        onClicked: online.fetch(modelData.url, true)
                                    }
                                    Button {
                                        text: qsTr("Add")
                                        enabled: !online.busy
                                        Accessible.name: qsTr("Add %1 to library").arg(modelData.title)
                                        onClicked: online.fetch(modelData.url, false)
                                    }
                                    Item { Layout.fillWidth: true }
                                    Button {
                                        flat: true
                                        text: qsTr("Page")
                                        visible: modelData.page_url !== ""
                                        Accessible.name: qsTr("Open %1 in the browser").arg(modelData.title)
                                        onClicked: Qt.openUrlExternally(modelData.page_url)
                                    }
                                }
                            }
                        }
                    }
                }
            }

            Card {
                title: qsTr("Rotation")
                Layout.fillWidth: true
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Badge {
                        text: page.rotationState.running ? qsTr("rotating") : qsTr("off")
                        tone: page.rotationState.running ? Theme.ok : Theme.dim
                    }
                    DataText {
                        text: page.rotationState.running
                            ? qsTr("every %1 s  \u00b7  now: %2").arg(page.rotationState.interval_secs).arg(Format.basename(page.rotationState.current))
                            : qsTr("rotation is off")
                        color: page.rotationState.running ? Theme.dim : Theme.faint
                        Layout.fillWidth: true
                    }
                    Button {
                        text: qsTr("Stop")
                        enabled: page.rotationState.running === true
                        onClicked: page.run("wallpaper.rotate.stop", {})
                    }
                }
                Rectangle { Layout.fillWidth: true; height: 1; color: Theme.line; Layout.topMargin: 4; Layout.bottomMargin: 4 }
                Caption { text: qsTr("Folder") }
                TextField {
                    id: rotDir
                    Layout.fillWidth: true
                    font.family: Theme.mono
                    placeholderText: qsTr("Leave empty to rotate through the library")
                    Accessible.name: qsTr("Rotation folder")
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 14
                    ColumnLayout {
                        spacing: 4
                        Caption { text: qsTr("Interval") }
                        RowLayout {
                            spacing: 8
                            SpinBox { id: rotInterval; from: 5; to: 86400; value: 300; stepSize: 30; editable: true; Accessible.name: qsTr("Interval in seconds") }
                            DataText { text: qsTr("seconds") }
                        }
                    }
                    CheckBox { id: rotShuffle; text: qsTr("Shuffle"); Layout.alignment: Qt.AlignBottom }
                    CheckBox { id: rotLive; text: qsTr("Use live wallpapers"); Layout.alignment: Qt.AlignBottom }
                    Item { Layout.fillWidth: true }
                    Button {
                        text: qsTr("Start rotation")
                        highlighted: true
                        Layout.alignment: Qt.AlignBottom
                        onClicked: {
                            const params = { interval_secs: rotInterval.value, shuffle: rotShuffle.checked, live: rotLive.checked }
                            if (rotDir.text.trim() !== "")
                                params.dir = rotDir.text.trim()
                            else
                                params.paths = page.library.filter(i => rotLive.checked ? i.kind !== "scene" : i.kind === "image").map(i => i.path)
                            page.run("wallpaper.rotate.start", params)
                        }
                    }
                }
                ErrorNote { message: rotateStatus.error; Layout.fillWidth: true }
            }
        }
    }

    FileDialog {
        id: addDialog
        title: qsTr("Choose a wallpaper")
        nameFilters: [qsTr("Wallpapers (*.png *.jpg *.jpeg *.bmp *.webp *.gif *.mp4 *.mov *.webm *.mkv)"), qsTr("All files (*)")]
        onAccepted: {
            addPath.text = decodeURIComponent(selectedFile.toString().replace(/^file:\/\/(\/(?=[A-Za-z]:))?/, ""))
            addButton.clicked()
        }
    }
}
