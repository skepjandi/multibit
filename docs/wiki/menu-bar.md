# Menu Bar Manager (macOS)

> Only macOS has a menu bar to manage; on Windows and Linux every `menubar.*` method returns `menu bar management is only available on macOS`.

Inspired by the feature set of [Ice](https://github.com/jordanbaird/Ice) (GPL-3.0). **No Ice code is used or adapted**; everything here is built from Apple's public APIs and is MIT licensed like the rest of the project. Do not read or copy Ice's source into this repository.

## Architecture

```
multibitd (Rust)  --proxy "menubar.*"-->  multibit-menubar (Objective-C++, AppKit, `menubar/`)
   CLI / QML UI / hotkeys call the daemon        owns NSStatusItems, event monitors, overlays, panels
```

AppKit needs a main-thread run loop, which the daemon does not have, so the work lives in a small helper app process (`LSUIElement`, accessory activation policy) supervised by the daemon: found next to the daemon executable (then `PATH`), started on first `menubar.*` call or when `menubar.enabled` is true at daemon start, restarted on crash with backoff, stopped on daemon shutdown. Helper listens on `<runtime dir>/multibit/menubar.sock` (same directory and 0700 rules as the daemon socket); one JSON object per line, same framing as the daemon protocol (`{"id","method","params"}` -> `{"id","result"|"error"}`). The daemon forwards `menubar.*` requests unchanged and returns the helper's answer; if the helper is missing or dead the error says so.

## How hiding works (public API only)

Two or three NSStatusItems act as control items ("dividers"). A divider's `length` is set to a very large value to push every item to its left off the edge of the screen (hidden) and back to a small width to reveal them. Three sections result: *visible* (right of the toggle icon), *hidden* (between the dividers) and *always hidden* (left of the second divider). Item order is persisted by macOS (`autosaveName` positions); the user rearranges items with Cmd-drag. MultiBit never moves or drives the pointer, so `menubar.move` only validates the request and returns an error telling the user where to Cmd-drag the item.

## Methods

All params and results are JSON objects. Section names: `"visible"`, `"hidden"`, `"always_hidden"`.

| Method | Params | Result |
|---|---|---|
| `menubar.status` | none | `{supported, running, version, permissions: {accessibility, screen_recording}, sections: {hidden: {expanded}, always_hidden: {expanded}}, display: {id, has_notch, menu_bar_height}, bar_visible}` |
| `menubar.settings.get` | none | settings object (below) |
| `menubar.settings.set` | partial settings (deep-merged) | full settings after applying |
| `menubar.show` / `menubar.hide` / `menubar.toggle` | `{section}` (default `"hidden"`) | `{expanded}` |
| `menubar.items` | `{section?, include_own?: false}` | `[Item]` in left-to-right order per display |
| `menubar.item_image` | `{id}` | `{png_base64, width, height, scale}`; error `screen recording permission required` when denied |
| `menubar.move` | `{id, section, before?: id, after?: id}` | `{item: Item}` |
| `menubar.click` | `{id, button?: "left"\|"right"}` | `null` (reveals the item if hidden, performs its AX press / show-menu action, rehides per settings; never moves the pointer, fails if the item has no AX action) |
| `menubar.search` | `{query}` | `[Item]` (case-insensitive match on owner, title) |
| `menubar.search.show` / `menubar.search.hide` | none | `null` (native search panel) |
| `menubar.clipboard.toggle` | none | `null` (clipboard history popup, see [Clipboard](./clipboard.md); bound to `shift+super+c` by default) |
| `menubar.bar.show` / `menubar.bar.hide` / `menubar.bar.toggle` | `{section?}` | `{visible}` (the separate bar that shows hidden items under the menu bar) |
| `menubar.divider_icons.toggle` | none | `{visible}` |
| `menubar.app_menus.toggle` | none | `{hidden}` |
| `menubar.spacing.apply` | `{spacing?, padding?, dry_run?: bool}` (defaults from settings) | `{applied, restart_required: true, restarted: [app names], skipped: [...], spacing, padding}`; with `dry_run`: adds `dry_run: true, would_write`, writes and restarts nothing |
| `menubar.spacing.reset` | `{dry_run?}` | same shape |
| `menubar.permissions.request` | `{which: "accessibility"\|"screen_recording"}` | `{granted}` |

`Item`: `{id: "<pid>:<window id>", window_id, pid, owner, bundle_id|null, title, section, display, frame: {x,y,width,height}, movable, own, hidden_offscreen, hidden_by_system}` (`hidden_by_system`: macOS did not draw it because the bar is full, see Limits); frames are global screen coordinates, origin top-left.

## Settings (`menubar.settings.*`, persisted in `<data dir>/menubar.json`)

```
{ enabled: true,
  show_on_hover: false, hover_delay_ms: 200,
  show_on_click: true,               // click an empty spot of the menu bar
  show_on_scroll: false,
  auto_rehide: true, rehide_strategy: "timed"|"focus_change"|"smart", rehide_after_secs: 15,
  hide_app_menus: false,             // while items are shown and would overlap app menus
  always_hidden_enabled: false,
  use_bar: false,                    // show hidden items in the separate bar instead of expanding in place
  bar_location: "dynamic"|"mouse"|"icon",
  icon: "chevron"|"dot"|"ellipsis"|"logo", show_divider_icons: true,
  spacing: { enabled: false, spacing: 6, padding: 6 },
  appearance: {
    tint: { mode: "none"|"solid"|"gradient", color: "#RRGGBBAA", color2: "#RRGGBBAA" },
    shadow: false,
    border: { enabled: false, color: "#RRGGBBAA", width: 1.0 },
    shape: { mode: "none"|"full"|"split", end_caps: "round"|"square", leading_margin: 0, trailing_margin: 0 }
  },
  launch_at_login: false }
```

## Hover popup (Bartender-style)

Set `show_on_hover: true` and `use_bar: true`. Hovering the toggle icon or an empty spot of the menu bar for `hover_delay_ms` opens the bar (a popup under the menu bar showing the hidden items). It stays open while the pointer is over the bar or the item area of the menu bar, and closes about 0.6 s after the pointer leaves both. Click-opened bars keep the existing auto-rehide behavior. Items that macOS itself does not draw (`hidden_by_system`, notch overflow) are not listed and cannot be clicked, see Limits.

## Hotkeys

Every method above can be bound in `config.toml` (`[hotkeys]`), e.g. `"alt+shift+m" = { method = "menubar.toggle", params = { section = "hidden" } }`. No `menubar.*` hotkeys are bound by default.

## First visit

Opening the Menu Bar page does not start the helper unless it already runs. A stopped helper shows "Menu bar manager is off" with a **Turn on** button; that saves `enabled: true` (so the helper also starts with the daemon next time) and starts it. Item previews never move the pointer; with an auto-hidden menu bar they are skipped.

## Permissions

| Feature | Needs |
|---|---|
| Hiding, showing, dividers, hover/click/scroll triggers, auto-rehide, appearance, spacing, login item | none |
| Item list, names, positions | Screen Recording for window titles (owner and frame work without it) |
| Item images (layout editor, bar), search by title | Screen Recording |
| `menubar.click`, bar item clicks | Accessibility (AX press / show-menu only; the pointer is never moved). `menubar.move` needs nothing: it answers with the Cmd-drag the user must do by hand |

## Status (v0.0.1 work)

Everything in the method table is implemented. Verified on macOS 26 / Apple silicon / notch display, with Accessibility and Screen Recording granted:

- **Daemon proxy:** `multibitd` starts the helper on the first `menubar.*` call (not on `menubar.status`), proxies requests, restarts it after `kill -9` (backoff 1, 2, 4, 8 s; gives up after 5 crashes in a row), stops only a helper it started, and replaces a helper leaked by a crashed daemon (pid file `<data dir>/menubar.pid`). Non-macOS builds return `menu bar management is only available on macOS`.
- **Sections:** show / hide / toggle for `hidden` and `always_hidden`; collapsed dividers measured as ~5000 pt wide, expanded ones small; chevron / dot / ellipsis / logo icons.
- **Settings:** schema, defaults, validation (unknown keys are rejected by dotted path, values clamped), atomic persistence, a corrupt file is moved to `menubar.json.corrupt` and reported as `settings_error`.
- **Items:** real third-party items enumerated with owners resolved through Accessibility (on macOS 26 every status window is owned by Control Centre), search, ScreenCaptureKit images (PNG 2x), AX-press click against a fixture item.
- **Appearance:** translucent gradient tint, split shape with round caps, border and shadow produced one overlay per display at the expected size and level, removed completely when cleared.
- **Bar and search panel:** open, close, and do not steal focus.
- **Spacing and login item:** command construction, validation and `dry_run`; plist validated with `plutil -lint`.
- **UI page** (page 8) against the real helper, hotkey dispatch (`menubar.toggle` bound through `config.toml`), packaging into the app bundle.

**Not verified (needs hardware or input this Mac could not provide):**

- Clicking items that expose no AX press / show-menu action (they now fail with an error instead of a synthesized click).
- **Hover, click-on-empty-bar and scroll triggers**, auto-rehide timing and app-menu hiding (they need real pointer input; compiled and reviewed only).
- **Multiple displays**, an always-visible (non auto-hidden) menu bar, full-screen Spaces.
- A **real spacing apply** and a **real login item** (dry-run only), because both restart or install things on the user's machine.

## Limits and findings

- **Full menu bar on a notch Mac:** macOS does not draw status items that would sit under the notch. Newly created items are placed at the *left* of the existing ones, so on a full bar our own control items and any dummy item land under the notch (`hidden_by_system: true`) and cannot be clicked or dragged. Free some room first (quit or Cmd-drag a few items out), or use an external display. The first run does not seed positions; the user Cmd-drags items left of the divider.
- **Tint sits above other apps' items.** A public-API overlay can be placed above the system menu bar background (window level 25) but not between it and the third-party status items, so the tint is drawn *over* titles and icons. Use translucent tints; an opaque tint hides them. Level 24 is invisible on macOS 26 (it lands behind the opaque "Menubar" window). No private API is used.
- **Permissions belong to the process that launches the helper** (usually your terminal or the MultiBit app). Accessibility is required to resolve item owners and titles on macOS 26, to click and to move; Screen Recording is required for images. Previews are skipped while the system menu bar is auto-hidden (the pointer is never moved for them).
- **Spacing relaunches apps.** `menubar.spacing.apply/reset` write `NSStatusItemSpacing` / `NSStatusItemSelectionPadding` to the current-host global domain and quit and reopen every app that owns a status item (never `com.apple.*`, never apps without a bundle). The CLI only previews unless `--yes` is passed; the UI asks for confirmation. `MULTIBIT_MENUBAR_DRY_RUN=1` is read **by the helper process**, so it must be set where the helper starts (the daemon's environment), not on the CLI.
- **`hide_app_menus`** makes the helper a regular app while items are shown, so a second Dock icon appears while it is active. Off by default.
- Windows and Linux: not applicable; the module only returns the unsupported error.
- Clean-room: the feature set follows the public README of Ice (GPL-3.0). None of its source was read or used.

## Environment variables

| Variable | Effect |
|---|---|
| `MULTIBIT_MENUBAR_SOCKET` | helper socket path (daemon and helper) |
| `MULTIBIT_MENUBAR_DATA_DIR` | where `menubar.json` and `menubar.pid` live |
| `MULTIBIT_MENUBAR_BIN` | helper executable (daemon) |
| `MULTIBIT_MENUBAR_DRY_RUN=1` | helper: spacing and login item report instead of acting |
| `MULTIBIT_MENUBAR_LOGIN_DIR` | helper: LaunchAgents directory override |
| `MULTIBIT_MENUBAR_DEBUG_APPEARANCE=1` | helper: log overlay windows |

## Tests

`menubar/test/`: `ow-tests` (settings, colours, spacing validation, login plist), `ow-items-test` (classification, search, ids), `smoke.sh` (45 checks against a live helper with isolated state), `items_live_test`/`run_items_tests.sh` (fixture app only), `bar_test.sh`, `appearance_driver`. Build with `cmake -S menubar -B menubar/build -G Ninja`; test targets are `EXCLUDE_FROM_ALL`. Never point tests at your real apps: use the fixture (`ow-fixture`).
