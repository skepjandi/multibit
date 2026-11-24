# Mouse

Mouse customization in the spirit of [Mac Mouse Fix](https://github.com/noah-nuebling/mac-mouse-fix): smooth scrolling, button remapping, drag gestures, per-app settings and pointer tuning. Implemented for macOS only. Code: `crates/openwindow-mouse` (model, pure engines, service, store, macOS backend), `crates/openwindow-core/src/modules/mouse.rs` (`Module` glue, `shutdown` removes the tap), `ui/qml` Mouse page, `openwindow mouse` in the CLI.

The module is **off by default** (`enabled: false`): it needs Accessibility and changes input system-wide.

## Clean-room note

Only the public feature description of Mac Mouse Fix was used as inspiration. No Mac Mouse Fix code was fetched, read or copied. Its license forbids derived works unless they keep its payment system, and OpenWindow is MIT, so **nothing may ever be copied from it** (and no GPL code either). Everything here is written from general knowledge of the macOS event APIs. Licensing, trials, updater and localization are out of scope.

## Features and settings

| Feature | Setting |
|---------|---------|
| Smooth scrolling | `scroll.smoothness`: `off` (wheel ticks pass through unchanged), `regular`, `high` |
| Scroll speed | `scroll.speed`: `low`, `medium`, `high` |
| Trackpad simulation | `scroll.trackpad_simulation`: gesture phases and momentum after the wheel stops |
| Reverse direction | `scroll.reverse_direction` |
| Scroll modes on a held keyboard modifier | `scroll.horizontal_modifier`, `zoom_modifier`, `quick_modifier`, `precise_modifier`: a modifier or `null` to disable that mode. Defaults: Shift horizontal, Command zoom, Option quick, Control precise. First match wins in that order |
| Button remaps | `buttons[]`: `{ button, modifiers, trigger, action }` |
| Pointer | `pointer.acceleration` (off = constant speed per movement), `pointer.speed` (0.1 to 10, 1 = system default) |
| Per-app | `apps[]`: profiles keyed by bundle id |

**Buttons** use macOS numbering: 0 left, 1 right, 2 middle, 3 and up the extra buttons (button 4 on the box is 3), up to 31.

**Triggers:** `{type: "click", count: 1|2|3}` (click, double, triple), `{type: "hold"}`, `{type: "drag"}`. `modifiers` are keyboard modifiers that must be held when the button goes down (exact match).

**Actions** (`{type: ...}`):

| Type | Fields | Notes |
|------|--------|-------|
| `disabled` | | The button does nothing |
| `button` | `button` | Act as another mouse button |
| `key` | `shortcut` | A chord such as `cmd+shift+4` (same syntax as hotkeys) |
| `system` | `action` | Mission Control, App Exposé, Show Desktop, Launchpad, Spaces left/right, Look Up, Smart Zoom, Back, Forward, zoom in/out, Notification Center, Control Center, Spotlight, Siri, Dictation, Emoji picker, Screenshot, Lock screen, media (play/pause, next, previous), volume, mute, brightness. Ids: `mouse.catalog` |
| `drag` | `gesture` | Only with the drag trigger: `scroll_and_navigate` (emulated two-finger swipe in any direction, including swipe-to-navigate), `spaces_and_mission_control` (three-finger swipe), `desktop_and_launchpad` (pinch) |
| `scroll_mode` | `mode` | Only with the hold trigger: while held, scrolling uses `horizontal`, `zoom`, `quick` or `precise` |

Defaults: middle button drag = Spaces and Mission Control, button 4 = Back, button 5 = Forward.

## Behavior rules

The button engine is a pure state machine (time is passed in, it never reads the clock):

- **Held-back down events.** When a pressed button might match a remap that depends on what happens next (a double click, a hold, a drag), the original down event is swallowed. The release decides: a matching remap fires, otherwise the engine **replays** a normal full click so an unmatched button still works.
- **Click counting.** Presses of the same button within **300 ms** count as a double or triple click. A remap fires on the release of its last press; if a higher count is possible and remapped, the engine waits for the window to expire before firing the lower count.
- **Hold.** Holding a button for **350 ms** without dragging fires its hold remap. A hold scroll mode lasts until release.
- **Drag.** Moving the pointer **7 px** while the button is held starts the drag remap. While a gesture is active the pointer is frozen and the movement drives the gesture. A button with only a click remap becomes a click on release regardless of movement.
- **`button` remaps** keep press and release paired, so dragging with a remapped button works like the target button.
- **Disabled** buttons are swallowed.
- Keyboard modifiers are matched exactly when the button goes down.

## Per-app resolution

The frontmost app's bundle id selects a profile. `Settings::effective` resolves:

- `disabled: true`: the module does nothing while that app is in front.
- `scroll`: a patch; only fields that are set override the base. For the four modifier fields an explicit `null` means "disabled in this app".
- `buttons`: replace base remaps with the same (button, modifiers, trigger) key and add new ones.
- `removed_buttons`: base remaps (matched by key) that do not apply in this app.

Profiles are unique per bundle id (at most 200); at most 200 remaps per list. Pointer settings are system-wide and not per-app.

## Persistence

`settings.json` under `<data dir>/mouse/` (see `openwindow-config`). Written atomically, owner-only (0600 on Unix). Saved settings are applied to the backend when the daemon starts, so an enabled setup works right after start. A corrupt or invalid file is moved to `settings.json.corrupt`, defaults are used, and the problem is reported in `mouse.status.settings_error`.

## Permissions and other OSes

macOS needs **Accessibility** for the process that launched `openwindowd` (event tap and posting events). Without it the settings are still saved; `mouse.status.permission` is `false` and `error` says why. Windows and Linux are not implemented: every call that needs the OS fails and `mouse.status.error` reports that mouse customization is only implemented for macOS.

## Protocol

Errors are `{"error": "msg"}` as in [Daemon Protocol](./daemon-protocol.md).

| Method | Params | Result |
|--------|--------|--------|
| `mouse.status` | none | `{ enabled, running, permission, error, settings_error }`. `enabled` is the saved setting; `running`, `permission`, `error` come from the backend (`error` falls back to the last apply failure); `settings_error` is a load or save problem |
| `mouse.get` | none | The `Settings` object |
| `mouse.set` | a full `Settings` object (partial objects fill defaults; unknown fields are an error) | `{ settings, status }`. Validated before anything is saved or applied; a validation error changes nothing. A backend apply failure is not a call error: it shows in `status.error` |
| `mouse.enable` | `{ enabled: bool }` | same as `mouse.set` |
| `mouse.reset` | none | same as `mouse.set`; defaults are restored, `enabled` is kept |
| `mouse.capture_button` | `{ timeout_ms?: 1000..=30000 = 10000 }` (out-of-range values are clamped) | `{ button, modifiers }` of the next press, which is swallowed; error on timeout or missing permission |
| `mouse.apps` | none | `[{ bundle_id, name }]` running GUI apps |
| `mouse.catalog` | none | `{ system_actions: [{id, label}], drag_gestures: [{id, label, description}], scroll_modes: [{id, label}], modifiers: [{id, label}], button_names: {"0": "Left button", ...} }`; ids are the wire names |

## CLI

```
openwindow mouse [status|show|enable|disable|reset|capture|apps|catalog]
openwindow mouse scroll --smoothness off|regular|high --speed low|medium|high --reverse true|false --trackpad-simulation true|false
openwindow mouse pointer --acceleration true|false --speed 1.5
openwindow mouse remap add --button 3 [--mod shift ...] --trigger click|double|triple|hold|drag
    (--system ID | --key CHORD | --button-to N | --disable | --drag GESTURE | --scroll-mode MODE) [--app BUNDLE_ID]
openwindow mouse remap remove --button 3 [--mod ...] --trigger T [--app BUNDLE_ID]
openwindow mouse remap list [--app BUNDLE_ID]
openwindow mouse app add BUNDLE_ID [--name N] [--disable]
openwindow mouse app remove BUNDLE_ID
openwindow mouse app scroll BUNDLE_ID [scroll flags]
```

Edits are get, modify, set of the whole settings object. `remap add --app` and `app scroll` create the profile when missing; `remap remove --app` on a base remap hides it in that app (`removed_buttons`).

## Verified / Not verified

**Verified (macOS, Apple silicon, with Accessibility):**

- Unit tests: model validation and per-app resolution, the scroll engine (convergence, frame-rate independence, phases), the button engine (click counting, hold, drag, replay), the service with a fake backend, and the pure macOS helpers.
- The tap installs and stops, synthetic notched scrolls are swallowed and replaced by phased pixel events tagged so they do not loop back, the frontmost app is read correctly, and pointer acceleration changes and restores through IOKit.
- A live daemon with a throwaway home: `mouse.status|get|set|reset|catalog`, CLI remaps and per-app profiles round-trip, invalid combinations are rejected, `settings.json` is 0600.
- The QML page builds and loads with no warnings offscreen, against no daemon and against a fake daemon.

**Not verified (needs a real mouse and a person):**

- Button remaps, hold, multi-click, drag gestures, pointer freeze while dragging and button capture.
- Whether Safari or Mail swipe-to-navigate from the emulated two-finger drag.
- Every system action (media, volume, brightness, Notification and Control Center via `osascript`).
- Per-app switching with real app activation, and the 5 s permission retry.
- Clicking through the UI against the real daemon.

**Known limits:** Spaces/Mission Control and Desktop/Launchpad drags fire one discrete action after about 60 px; no live dock-swipe animation (that needs private events). With acceleration off the speed multiplier has no effect, because macOS exposes only the curve to user space. Windows and Linux report unsupported.
