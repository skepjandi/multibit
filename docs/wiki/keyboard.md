# Keyboard remapping

Owner crates: `openwindow-keyboard` (engine, rule compiler, `keyboard.json`, `keyboard.*` methods),
`openwindow-platform` (`keyboard.rs` contract, `macos_keyboard.rs` backend), `openwindow-core`
(`modules/keyboard.rs` glue). The model is Karabiner-Elements: keys are HID usages, rules are
Karabiner JSON, so rule sets written for Karabiner-Elements import unchanged. No Karabiner code was
copied; only its public JSON schema and key-name tables (Unlicense) were used.

**Off by default.** Remapping intercepts every key press, so it only runs after `keyboard.enable`.
It never starts from an invalid configuration. **Emergency stop:** hold Left Shift + Right Shift +
Left Control + Right Control for 3 seconds: remapping is switched off (and stays off after a restart).

## Pipeline

Simple modifications -> complex-modification rules -> Fn function keys. Each stage matches rules
against the modifiers it *receives*; the first matching manipulator in a stage wins; its output feeds
the next stage. A pass-through result lets the OS deliver the original event with its modifier flags
rewritten to the engine's modifier state. `engine.rs` is pure (events + a ms clock in, actions out).

## Supported

| Karabiner feature | Status |
|---|---|
| `simple_modifications`, `fn_function_keys` | yes |
| Profiles (add / copy / select / rename / remove) | yes |
| `basic` manipulators: `from` (key, modifiers mandatory/optional/`any`), `to`, `to_if_alone`, `to_if_held_down`, `to_after_key_up`, `to_delayed_action`, `to_if_other_key_pressed` | yes |
| `from.simultaneous` + options (`detect_key_down_uninterruptedly`, `key_down_order`, `key_up_when`, `to_after_key_up`) | yes (`key_up_order` is not enforced: warning) |
| `any` (`key_code`, `consumer_key_code`, `pointing_button`, ...) in `from` | yes |
| Key kinds: `key_code`, `consumer_key_code`, `apple_vendor_keyboard_key_code`, `apple_vendor_top_case_key_code`, `pointing_button` (all names from Karabiner's tables) | yes; see platform limits |
| `to`: key + modifiers, `repeat`, `hold_down_milliseconds`, `set_variable` (set/add/unset, `key_up_value`), `shell_command`, `set_notification_message`, `mouse_key`, `sticky_modifier`, `software_function` (`set_mouse_cursor_position`, `cg_event_double_click`, `iokit_power_management_sleep_system`, `open_application`), `select_input_source` | yes except `select_input_source` (error: needs the main thread) |
| Conditions: `frontmost_application_*`, `keyboard_type_*`, `input_source_*`, `variable_*`, `event_changed_*` | yes |
| `device_*`, `device_exists_*` conditions, per-device `devices[]` settings | **no**: the OS event stream carries no device identity. `_if` never matches, `_unless` always matches; a warning is reported |
| `mouse_motion_to_scroll` (modifiers, `speed_multiplier`) | yes (other options ignored with a warning) |
| `mouse_motion_and_wheel_to_key`, `set_caps_lock_led`, `send_user_command`, `generic_desktop`, `logitech_hidpp_button`, `from_event`, expressions in `set_variable` | **no**: dropped with a warning (error for expressions) |
| Virtual HID driver, per-device grabbing, complex-modification asset repository UI, EventViewer app | replaced by a CGEventTap, the `keyboard.viewer.*` methods and `rules.import` (file or https URL) |

Anything dropped is listed in `keyboard.status.warnings`; malformed rules are errors naming the JSON
path (e.g. `rules[0].manipulators[1].from.key_code: unknown key `x``) and are never half-applied.

## `keyboard.json`

`<config_dir>/keyboard.json`, owner-only, Karabiner `karabiner.json` layout (`global`, `profiles[]`
with `simple_modifications`, `fn_function_keys`, `complex_modifications.{parameters,rules}`,
`devices`) plus `openwindow.enabled`. Unknown fields round-trip. A file that parses but does not
compile keeps its content and turns remapping off; one that does not parse is moved to
`keyboard.json.corrupt`.

Parameters: `basic.to_if_alone_timeout_milliseconds` (1000), `basic.to_if_held_down_threshold_milliseconds`
(500), `basic.to_delayed_action_delay_milliseconds` (500), `basic.simultaneous_threshold_milliseconds`
(50), `mouse_motion_to_scroll.speed` (100).

## Protocol

| Method | Params | Result |
|---|---|---|
| `keyboard.status` | - | `{enabled,running,permission_ok,error,config_path,config_error,warnings,profile,viewer,host_error,emergency_stop}` |
| `keyboard.enable` | `{enabled}` | status |
| `keyboard.reload` | - | status (re-reads the file, retries a refused permission) |
| `keyboard.config.get` / `keyboard.config.set` | - / `{config}` | config / status |
| `keyboard.profiles.list` / `.select` / `.add` / `.rename` / `.remove` | `{name}`, `{name,copy_from?}`, `{name,new_name}` | list / null |
| `keyboard.simple.list` / `.set` / `.remove` | `{list?,from,to}` (`list`: `simple_modifications` or `fn_function_keys`) | lists / null |
| `keyboard.rules.list` / `.get` / `.add` / `.replace` / `.remove` / `.set_enabled` / `.move` | `{index}`, `{rule,index?}`, `{index,enabled}`, `{from,to}` | rows / rule / null |
| `keyboard.rules.import` | one of `{json}`, `{path}`, `{url}` (https, 2 MB, via `curl`); a rule set, a rule array or one rule | `{imported}` |
| `keyboard.variables.get` / `.set` | - / `{name,value}` | variables / null |
| `keyboard.keys.list` | `{field?}` | key names for `key_code`, `consumer_key_code`, ... |
| `keyboard.viewer.enable` / `.events` / `.clear` | `{enabled}` / `{since?}` | `[{seq,key,field,down,repeat,passed,output}]` (off by default: it records typing) |
| `keyboard.simulate` | `{events:[{key_code,down,at}],until_ms?,config?,frontmost_application?}` | `{steps,variables}`; touches no OS state |

Every edit validates the whole configuration first, saves atomically, then restarts the engine; a
rejected edit leaves the previous configuration in place.

## macOS backend (`macos_keyboard.rs`)

An active `CGEventTap` (session, head insert) on its own thread for key down/up, flags changed,
mouse buttons and motion, plus system-defined events (media / brightness keys). Needs Accessibility
and Input Monitoring for the process that runs `openwindowd`; without them `keyboard.status` reports
`permission_ok:false` and the daemon retries every 5 s. Posted events are tagged and ignored by the tap
(no feedback loop). Dropping the backend releases every key, modifier and button it still holds.

Limits: Caps Lock is reported from the lock flag and cannot be toggled by a posted event; keys on the
Apple vendor keyboard page (Mission Control, Launchpad) and keys some Macs deliver below the tap
(built-in brightness) cannot be remapped or produced; left/right modifier sides are not distinguished
in posted flags; `frontmost_app` uses `lsappinfo`, `input_source` uses `defaults` (can disagree with the
active input method).

## Other OSes

Windows and Linux return `PlatformError::Unsupported` from `KeyboardBackend::start`
(`keyboard.status.error` says so); the engine, configuration and protocol are OS-neutral.

## Verification status

Verified: engine behavior (tap/hold/alone, mandatory modifier stripping, layers via variables,
simultaneous keys, delayed actions, other-key takeover, sticky modifiers, mouse keys, motion-to-scroll,
Fn keys, stage chaining), configuration validation and persistence, service lifecycle with a fake
backend, emergency stop. Not verified: the live CGEventTap (never started in tests so a bug cannot lock
the keyboard), real media-key and mouse-button posting, any Windows/Linux runtime.
