import QtQuick
import "EqualizerLogic.js" as L

// The configuration file being edited. Two views of the same content: `items` (list editor) and
// `text` (raw editor); only the active view's copy is current, and switching goes through
// eq.render / eq.parse so nothing is lost. Edits mark the document dirty, bump `revision` and
// emit `edited`; with `instant` on, a debounced save follows every edit.
QtObject {
    id: doc

    property bool connected: false

    property var filesInfo: null        // eq.config_files
    readonly property var files: filesInfo ? filesInfo.files || [] : []
    readonly property string mainFile: filesInfo ? filesInfo.main || "" : ""

    property string file: ""
    property string view: "list"        // "list" | "raw"
    property var items: []
    property string text: ""
    property bool loaded: false
    property bool dirty: false
    property bool busy: false           // load, view switch or import in flight
    property bool saving: false
    property bool instant: false
    property string error: ""
    property var diagnostics: []        // from the last save
    property int revision: 0

    signal edited()                     // content changed (user edit, import, load)
    signal saved()

    property int _token: 0              // drops answers of superseded loads
    property int _renderedRevision: -1
    property string _renderedText: ""

    // ---- Files ----------------------------------------------------------------------------

    function refreshFiles(done) {
        daemon.call("eq.config_files", {}, function (res, err) {
            if (err !== "") {
                doc.error = err
            } else {
                doc.filesInfo = res
                if (doc.file === "" && !doc.loaded)
                    doc.open(res.main)
            }
            if (done) done(err === "")
        })
    }

    function open(name) {
        const token = ++_token
        busy = true
        daemon.call("eq.config_read", name ? { file: name } : {}, function (res, err) {
            if (token !== doc._token) return
            doc.busy = false
            if (err !== "") {
                doc.error = err
                return
            }
            doc.error = ""
            doc.file = res.file
            doc.text = res.text
            doc.items = res.items
            doc.diagnostics = []
            doc.dirty = false
            doc.loaded = true
            doc.revision++
            doc.edited()
        })
    }

    function create(name, done) {
        const clean = String(name).trim()
        if (clean === "") { if (done) done(qsTr("Name the file")); return }
        if (doc.files.some(f => f.file === clean)) { if (done) done(qsTr("%1 already exists").arg(clean)); return }
        daemon.call("eq.config_write", { file: clean, text: "" }, function (res, err) {
            if (err !== "") { if (done) done(err); return }
            doc.refreshFiles(function () { doc.open(res.file) })
            if (done) done("")
        })
    }

    function remove(name) {
        daemon.call("eq.config_delete", { file: name }, function (res, err) {
            if (err !== "") { doc.error = err; return }
            doc.refreshFiles(function () { doc.open(doc.mainFile) })
        })
    }

    // ---- Views ----------------------------------------------------------------------------

    function setView(next) {
        if (next === view || busy) return
        busy = true
        if (next === "raw") {
            textOf(function (text, err) {
                doc.busy = false
                if (err !== "") { doc.error = err; return }
                doc.error = ""
                doc.text = text
                doc.view = "raw"
            })
        } else {
            daemon.call("eq.parse", { text: text }, function (res, err) {
                doc.busy = false
                if (err !== "") { doc.error = err; return }
                doc.error = ""
                doc.items = res.items
                doc.view = "list"
            })
        }
    }

    // The current content as text, whichever view is active; the list view renders it once per
    // revision.
    function textOf(done) {
        if (view === "raw") { done(text, ""); return }
        if (_renderedRevision === revision) { done(_renderedText, ""); return }
        const rev = revision
        daemon.call("eq.render", { items: items }, function (res, err) {
            if (err !== "") { done("", err); return }
            doc._renderedRevision = rev
            doc._renderedText = res.text
            done(res.text, "")
        })
    }

    // ---- Edits ----------------------------------------------------------------------------

    function touch() {
        dirty = true
        revision++
        edited()
        if (instant) saveTimer.restart()
    }

    function setText(next) {
        if (next === text) return
        text = next
        touch()
    }

    function setItems(next) {
        items = next
        touch()
    }

    function update(index, patch) { setItems(L.updateItem(items, index, patch)) }
    function move(index, delta) { setItems(L.moveItem(items, index, delta)) }
    function removeAt(index) { setItems(L.removeItem(items, index)) }
    function insert(index, kind) { setItems(L.insertItem(items, index, L.defaultItem(kind))) }

    // Replaces the content with pasted text (parsed into rows for the list view).
    function importText(pasted) {
        busy = true
        daemon.call("eq.parse", { text: pasted }, function (res, err) {
            doc.busy = false
            if (err !== "") { doc.error = err; return }
            doc.error = ""
            doc.text = pasted
            doc.items = res.items
            doc.touch()
        })
    }

    // ---- Save -----------------------------------------------------------------------------

    function save() {
        if (!loaded || saving || file === "") return
        const rev = revision
        saving = true
        const params = view === "raw" ? { file: file, text: text } : { file: file, items: items }
        daemon.call("eq.config_write", params, function (res, err) {
            doc.saving = false
            if (err !== "") {
                doc.error = err
                return
            }
            doc.error = ""
            doc.diagnostics = res.diagnostics || []
            if (rev === doc.revision)
                doc.dirty = false
            else if (doc.instant)
                saveTimer.restart()
            doc.saved()
            doc.refreshFiles()
        })
    }

    property Timer saveTimer: Timer {
        interval: 700
        onTriggered: if (doc.dirty) doc.save()
    }

    onInstantChanged: {
        if (instant && dirty)
            saveTimer.restart()
        else if (!instant)
            saveTimer.stop()
    }
}
