import QtQuick
import QtTest
import "../qml/update/UpdateLogic.js" as L

TestCase {
    name: "UpdateLogic"

    function status(over) {
        return Object.assign({ phase: "idle", current: "0.0.2", latest: "0.0.3", available: true,
                               can_install: true, progress: 0 }, over || {})
    }

    function test_headlineForEachState() {
        compare(L.headline(null), "Waiting for the daemon.")
        compare(L.headline(status()), "MultiBit 0.0.3 is available. You have 0.0.2.")
        compare(L.headline(status({ available: false, latest: "0.0.2" })), "You are on the latest version (0.0.2).")
        compare(L.headline(status({ available: false, latest: null })), "You have 0.0.2. Not checked yet.")
        compare(L.headline(status({ phase: "downloading", progress: 0.456 })), "Downloading MultiBit 0.0.3\u2026 46%")
        compare(L.headline(status({ phase: "staging" })), "Verifying and unpacking MultiBit 0.0.3\u2026")
        compare(L.headline(status({ phase: "ready" })), "MultiBit 0.0.3 is downloaded and verified.")
    }
    function test_progressIsClamped() {
        compare(L.percent(status({ progress: 4 })), 100)
        compare(L.percent(status({ progress: -1 })), 0)
        compare(L.percent(status({ progress: undefined })), 0)
    }
    function test_installIsOfferedOnlyWhenItCanRun() {
        verify(L.canInstall(status()))
        verify(L.canInstall(status({ phase: "failed" })))
        verify(!L.canInstall(status({ phase: "downloading" })))
        verify(!L.canInstall(status({ phase: "ready" })))
        verify(!L.canInstall(status({ available: false })))
        verify(!L.canInstall(status({ can_install: false })))
        verify(!L.canInstall(null))
    }
    function test_manualInstallWhenTheInstallCannotReplaceItself() {
        verify(L.needsManualInstall(status({ can_install: false })))
        verify(!L.needsManualInstall(status()))
        verify(!L.needsManualInstall(status({ can_install: false, available: false })))
    }
    function test_busyAndBanner() {
        verify(L.busy(status({ phase: "checking" })))
        verify(L.busy(status({ phase: "staging" })))
        verify(!L.busy(status()))
        verify(!L.busy(null))
        compare(L.bannerText(status()), "MultiBit 0.0.3 is available.")
        compare(L.bannerText(status({ phase: "ready" })), "MultiBit 0.0.3 is ready to install.")
        compare(L.bannerText(status({ available: false })), "")
        compare(L.bannerText(null), "")
    }
}
