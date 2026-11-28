import QtQuick
import QtTest
import "../qml/onboarding/OnboardingLogic.js" as L

TestCase {
    name: "OnboardingLogic"

    readonly property var perms: [
        { id: "accessibility", name: "Accessibility", optional: false, state: "granted" },
        { id: "input_monitoring", name: "Input Monitoring", optional: false, state: "not_determined" },
        { id: "screen_recording", name: "Screen Recording", optional: false, state: "denied" },
        { id: "microphone", name: "Microphone", optional: true, state: "denied" }
    ]

    function test_stepsSkipPermissionsWhereTheOsAsksForNone() {
        compare(L.stepsFor(true), [L.WELCOME, L.PERMISSIONS, L.DONE])
        compare(L.stepsFor(false), [L.WELCOME, L.DONE])
    }
    function test_missingRequiredIgnoresGrantedAndOptional() {
        compare(L.missingRequired(perms).map(p => p.id), ["input_monitoring", "screen_recording"])
        compare(L.missingRequired([]), [])
        compare(L.missingRequired(undefined), [])
    }
    function test_summaryCountsOnlyRequired() {
        compare(L.summary(perms), "1 of 3 required permissions allowed")
        compare(L.summary([]), "0 of 0 required permissions allowed")
    }
    function test_tones() {
        compare(L.stateTone("granted", false), "ok")
        compare(L.stateTone("denied", false), "warn")
        compare(L.stateTone("not_determined", false), "warn")
        compare(L.stateTone("denied", true), "dim")
        compare(L.stateTone("unknown", false), "dim")
    }
    function test_allowedButNotYetActiveIsShownAsApplying() {
        compare(L.stateLabel("granted", false), "Allowed, applying")
        compare(L.stateLabel("granted", true), "Allowed")
        compare(L.stateLabel("granted"), "Allowed")
        compare(L.stateTone("granted", false, false), "warn")
        compare(L.stateTone("granted", false, true), "ok")
    }
    function test_pendingRestartOnlyForGrantedInactive() {
        verify(L.pendingRestart([{ state: "granted", active: false }]))
        verify(!L.pendingRestart([{ state: "granted", active: true }, { state: "denied", active: true }]))
        verify(!L.pendingRestart([]))
        verify(!L.pendingRestart(undefined))
    }
    function test_labelsAreHumanWords() {
        compare(L.stateLabel("granted"), "Allowed")
        compare(L.stateLabel("not_determined"), "Not asked yet")
        compare(L.stateLabel("whatever"), "Not checked")
    }
}
