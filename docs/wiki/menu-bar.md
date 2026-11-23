# Menu Bar Manager (macOS)

> Contract page: written first, kept accurate as the module lands. Only macOS has a menu bar to manage; on Windows and Linux every `menubar.*` method returns `menu bar management is only available on macOS`.

Inspired by the feature set of [Ice](https://github.com/jordanbaird/Ice) (GPL-3.0). **No Ice code is used or adapted**; everything here is built from Apple's public APIs and is MIT licensed like the rest of the project. Do not read or copy Ice's source into this repository.

## Architecture

```
openwindowd (Rust)  --proxy "menubar.*"-->  openwindow-menubar (Objective-C++, AppKit, `menubar/`)
   CLI / QML UI / hotkeys call the daemon        owns NSStatusItems, event monitors, overlays, panels
```

AppKit needs a main-thread run loop, which the daemon does not have, so the work lives in a small helper app process (`LSUIElement`, accessory activation policy) supervised by the daemon: found next to the daemon executable (then `PATH`), started on first `menubar.*` call or when `menubar.enabled` is true at daemon start, restarted on crash with backoff, stopped on daemon shutdown. Helper listens on `<runtime dir>/openwindow/menubar.sock` (same directory and 0700 rules as the daemon socket); one JSON object per line, same framing as the daemon protocol (`{"id","method","params"}` -> `{"id","result"|"error"}`). The daemon forwards `menubar.*` requests unchanged and returns the helper's answer; if the helper is missing or dead the error says so.

## How hiding works (public API only)

Two or three NSStatusItems act as control items ("dividers"). A divider's `length` is set to a very large value to push every item to its left off the edge of the screen (hidden) and back to a small width to reveal them. Three sections result: *visible* (right of the toggle icon), *hidden* (between the dividers) and *always hidden* (left of the second divider). Item order is persisted by macOS (`autosaveName` positions); the user rearranges items with Cmd-drag, or with `menubar.move`, which synthesizes that same drag with Quartz events.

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
| `menubar.click` | `{id, button?: "left"\|"right"}` | `null` (reveals the item if hidden, clicks it, rehides per settings) |
| `menubar.search` | `{query}` | `[Item]` (case-insensitive match on owner, title) |
| `menubar.search.show` / `menubar.search.hide` | none | `null` (native search panel) |
| `menubar.bar.show` / `menubar.bar.hide` / `menubar.bar.toggle` | `{section?}` | `{visible}` (the separate bar that shows hidden items under the menu bar) |
| `menubar.divider_icons.toggle` | none | `{visible}` |
| `menubar.app_menus.toggle` | none | `{hidden}` |
| `menubar.spacing.apply` | `{spacing?, padding?}` (defaults from settings) | `{applied, restart_required: true, restarted: [app names]}` |
| `menubar.spacing.reset` | none | same shape |
| `menubar.permissions.request` | `{which: "accessibility"\|"screen_recording"}` | `{granted}` |

`Item`: `{id: "<pid>:<window id>", window_id, pid, owner, bundle_id|null, title, section, display, frame: {x,y,width,height}, movable, own, hidden_offscreen}`; frames are global screen coordinates, origin top-left.

## Settings (`menubar.settings.*`, persisted in `<data dir>/menubar.json`)

```
{ enabled: true,
  show_on_hover: false, hover_delay_ms: 200,
  show_on_click: true,               // click an empty spot of the menu bar
  show_on_scroll: false,
  auto_rehide: true, rehide_strategy: "timed"|"focus_change"|"smart", rehide_after_secs: 15,
  hide_app_menus: true,              // while items are shown and would overlap app menus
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

## Hotkeys

Every method above can be bound in `config.toml` (`[hotkeys]`), e.g. `"alt+shift+m" = { method = "menubar.toggle", params = { section = "hidden" } }`. No `menubar.*` hotkeys are bound by default.

## Permissions

| Feature | Needs |
|---|---|
| Hiding, showing, dividers, hover/click/scroll triggers, auto-rehide, appearance, spacing, login item | none |
| Item list, names, positions | Screen Recording for window titles (owner and frame work without it) |
| Item images (layout editor, bar), search by title | Screen Recording |
| `menubar.move`, `menubar.click`, bar item clicks | Accessibility (synthesized Quartz events) |

## Status

Contract only; see the sections below as they are filled in by the implementation.
