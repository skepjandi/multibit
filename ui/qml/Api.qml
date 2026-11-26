pragma Singleton
import QtQuick
import OWStyle

// Thin wrapper over daemon.call() for user-triggered actions: failures are broadcast so Main can
// show them, and the optional `done(result, error)` callback always runs.
QtObject {
    signal failed(string method, string message)
    signal succeeded(string method)
    // Ask Main to show onboarding (0 = welcome, 1 = permissions).
    signal onboardingRequested(int step)

    function call(method, params, done) {
        daemon.call(method, params || ({}), function (result, error) {
            if (error !== "")
                failed(method, error)
            else
                succeeded(method)
            if (done)
                done(result, error)
        })
    }
}
