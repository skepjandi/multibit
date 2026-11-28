# Onboarding and permissions

> First-run setup in the app, and the `permissions.*` / `setup.*` daemon methods behind it.

## What the user sees

On the first launch the app opens a full-window setup over everything else:

1. **Welcome**: what MultiBit does; waits for the daemon.
2. **Allow access** (only on an OS that asks for permissions; today macOS): one row per permission with its state, what it is used for, an **Allow** button (shows the system prompt) and **Open settings** (opens the System Settings pane). The list refreshes every 1.5 s, so a switch flipped in System Settings shows up without a click.
3. **You are set**: what is still missing and a few tips.

Every step but the last can be skipped. Afterwards a banner at the top of the app lists required permissions that are still missing and reopens step 2. **Settings > Setup** has *Run setup again* and *Review permissions*.

## macOS permissions

| id | Permission | Needed by | Optional | Check |
|----|------------|-----------|----------|-------|
| `accessibility` | Accessibility | tiling, hotkeys, mouse, menu bar manager | no | `AXIsProcessTrusted`; request: `AXIsProcessTrustedWithOptions` |
| `input_monitoring` | Input Monitoring | keyboard remapping | no | `IOHIDCheckAccess` (distinguishes "not asked yet"); request: `IOHIDRequestAccess` |
| `screen_recording` | Screen Recording | menu bar item images, window titles | no | `CGPreflightScreenCaptureAccess`; request: `CGRequestScreenCaptureAccess` |
| `microphone` | Microphone | equalizer (a loopback device counts as a microphone) | yes | `AVCaptureDevice authorizationStatus`; request: `requestAccess` |
| `automation` | Automation (System Events) | mouse actions Notification Center / Control Center | yes | `AEDeterminePermissionToAutomateTarget` without prompting; request runs a one-line `osascript` that launches System Events |

Screen Recording cannot tell "refused" from "never asked": it reports `denied` either way. Automation reports `unknown` while System Events is not running (checking must not launch it).

Permissions belong to the process that runs `multibitd`. Started by the app, that is MultiBit; started from a terminal, it is the terminal. Usage strings for the Microphone and Automation prompts live in `packaging/macos/Info.plist.in`.

## Why a grant can look missing, and what MultiBit does about it

- **A long-running process can keep an old answer.** `permissions.status` therefore asks a freshly started copy of the daemon (`multibitd --permission-probe`) for each state. If the fresh copy sees a required permission that the running daemon does not (`active: false`, `restart_required: true`), the daemon shuts down cleanly and restarts itself in place (same pid, windows put back first). It does this at most twice per start, so a grant it can never see cannot loop. The setup screen shows "Allowed, applying" meanwhile and offers **Restart MultiBit**.
- **Quit means quit.** Quitting the app (tray Quit, Cmd-Q, the system's "Quit & Reopen") stops a daemon that ships next to the app (found through `ping.pid` / `ping.exe`) and, with it, the menu bar helper. Before, they survived the app and kept the permissions of their own start. A hard exit 3 s after the quit starts guarantees the app really ends. Closing the window with a tray icon present only hides it; activating the app shows it again. A daemon started by hand from elsewhere is never stopped by the app.
- **Upgrades keep the grants.** An ad-hoc signature's default designated requirement is the binary's hash, which changes every build; macOS ties each grant to it, so after an upgrade the switch in System Settings stays on while the new binary is denied. `scripts/package-macos.sh` pins the requirement of every MultiBit executable to its identifier instead. The first install after this change needs one fresh grant. Trade-off: any ad-hoc binary with the same identifier satisfies the requirement; a Developer ID signature would remove that.

## Methods

| Method | Params | Result |
|--------|--------|--------|
| `permissions.status` | none | `{ os, permissions: [{ id, name, description, required_for: string[], optional, state, active }], missing_required, restart_required }`. `state` is `granted`, `denied`, `not_determined` or `unknown`, read by a freshly started process (see below). `active` is false when granted but this daemon does not see it yet. Never prompts. Empty list on Windows and Linux |
| `permissions.request` | `{ id }` | `{ id, state }`, the state right after asking (the user may still be looking at the prompt). Error `unknown permission: <id>` |
| `permissions.open_settings` | `{ id }` | `null`; opens the System Settings pane |
| `setup.status` | none | `{ completed, revision }` |
| `setup.complete` | none | status |
| `setup.reset` | none | status; onboarding shows again |

Completion is stored as `completed_revision` in `setup.json` beside the daemon's other state. Bumping `REVISION` in `crates/multibit-core/src/modules/setup.rs` shows onboarding again to everyone who finished an older one.

CLI: `multibit permissions [status]`, `multibit permissions request <id>`, `multibit permissions open <id>`, `multibit setup [status|done|reset]`.

## Code

| Piece | File |
|-------|------|
| Catalogue, state, request, settings links | `crates/multibit-platform/src/permissions.rs`, `permissions/macos.rs` |
| Methods and setup state | `crates/multibit-core/src/modules/setup.rs` |
| UI | `ui/qml/Onboarding.qml`, `ui/qml/onboarding/OnboardingLogic.js` (tested by `tests/tst_onboarding.qml`), banner and trigger in `ui/qml/Main.qml` |
