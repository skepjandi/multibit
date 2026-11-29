# Changelog

All notable fixes and feature changes to MultiBit are documented here.

> **Format**: loosely based on [Keep a Changelog](https://keepachangelog.com/), grouped by date descending. Each entry references the originating PR (when available) and names the area from the conventional-commit prefix.
>
> **Wiki**: the [GitHub Wiki](https://github.com/skepjandi/multibit/wiki) is the public-facing main wiki — architecture, protocol, module and platform docs. Source-controlled editing surface is `docs/wiki/` in this repo; CI (`.github/workflows/sync-wiki.yml`) mirrors it to the GitHub Wiki on every merge to `main`. New single-PR fixes belong here, not as new wiki pages.

## 2026-11-30

### chore(release): 0.0.5

**What:** Version bump to 0.0.5. Highlights since 0.0.4: colors taken from the logo with an indigo accent, the banner/page-title overlap fix, and the command-line `update apply` fix shipped in 0.0.4.

### feat(ui): indigo accent instead of amber

**What:** The accent (selection, primary buttons, chart lines, caption pips) is now a light indigo `#8d8cff` from the logo tile; amber looked gold on the dark surfaces. Menu bar helper panels match. Warnings stay orange, "ok" stays mint.

**Verified:** UI builds, pages checked on screen. **Not verified:** the menu bar helper panels (compiled only), contrast on every page.

### feat(ui): colors taken from the logo

**What:** The app palette now follows the logo: surfaces are graphite with an indigo cast, the selected rail row is tinted with the logo's indigo (`#2b2a6f`), the accent is the logo's amber (`#ffb547`) and "ok" is its mint (`#7cf0c8`). The menu bar helper's panels use the same amber. All values live in `ui/qml/style/Theme.qml`; `ui/DESIGN.md` updated.

**Verified:** UI builds, Dashboard checked on screen. **Not verified:** the menu bar helper panels, every page's contrast.

### fix(ui): page content no longer overlaps the banners above it

**What:** After switching pages, the page was moved to y = 0 by its fade-and-rise animation, so the permission and update banners drew on top of the page title. The rise is now a transform and the layout keeps the page below the banners.

**Verified:** UI builds; QML tests pass. **Verified on screen:** Awake page under the permission banner no longer overlaps.

## 2026-11-29

### chore(release): 0.0.4

**What:** Version bump to 0.0.4. Contains the fix for `multibit update apply` leaving a running app behind (see below). 0.0.3 installs reach 0.0.4 through the Updates card in Settings, which was not affected; the CLI `apply` of 0.0.3 can leave the old app running, so quit it first.

### fix(update): `multibit update apply` stops the running app too

**What:** `update.apply` without `ui_pid` (the CLI) stopped only the daemon, so a running app survived the swap and `open` re-activated the old process. The daemon now also stops every running `multibit-ui` of the bundle being replaced.

**Verified:** unit test that discovers a process by its bundle executable path. **Not verified:** a full update with the GUI running (needs a release newer than the installed app); this fix ships with the next release.

### chore(release): 0.0.3

**What:** Version bump to 0.0.3 (workspace, UI, live renderer, menu bar helper, packaging scripts). Highlights since 0.0.2: in-app update check and install (`multibit update`, Settings > Updates), first-run onboarding and permission requests, the clipboard quick-access popup, a menu bar that never takes over the pointer, and the current logo in the app. Only the macOS DMG and CLI tarball are built for this release; Windows and Linux builds were not produced (the latest are in v0.0.2 and v0.0.1). Version 0.0.2 has no updater, so it has to be upgraded by hand once.

### feat(update): check for and install new releases from the app

**What:** New crate `multibit-update`, `update.*` methods, `multibit update ...` and an Updates card in Settings (plus a banner when a newer version exists). The daemon checks GitHub's latest release once a day (switchable) or on request. *Download and install* fetches `MultiBit-<version>-macos-<arch>.dmg` over HTTPS from GitHub hosts only, requires the published SHA-256 (release API digest or the `.sha256` file), mounts it, copies the app beside the installed one and checks its signature, bundle identifier and version. *Restart to update* then quits the app and daemon and a detached script swaps the bundle in and reopens it, restoring the old bundle if the swap fails. Install works for `MultiBit.app` in a writable folder; other installs and OSes get the check and a link to the release page. See `docs/wiki/update.md`.

**Verified:** unit tests for version ordering, release/asset selection, the host allow-list, checksum parsing, status and settings; on macOS a real DMG staged and verified (wrong version and foreign bundle id refused, staged copy removed) and the swap script run for success and for rollback; CLI install/apply flow against a scripted daemon; QML logic tests; live `update.check` against the real repository. **Not verified:** the download of a real release and the restart into it inside the Qt app (needs a release newer than the running app; checked after release, see the PR), the Updates card on screen, non-macOS builds of the stub.

### fix(ui): use the current logo in the sidebar

Replaced the old four-tile sidebar glyph with the bundled MultiBit icon and updated the menu bar logo toggle to match its pane layout.

### feat(clipboard): Maccy-style quick-access popup (macOS)

**What:** Shift+Cmd+C (default hotkey, `menubar.clipboard.toggle`) opens a native panel over the current app listing the clipboard history. Type to filter, Return or Cmd+1..9 pastes (copy + Cmd+V key event), Option+Return copies only, Cmd+P pins, Cmd+Delete removes. Never touches the pointer. Panel chrome moved to a shared `PanelKit` used by the search panel too. See `docs/wiki/clipboard.md`.

**Not verified:** pasting into other apps needs Accessibility for the installed build and real keyboard input.

### fix(menubar): never take over the pointer

`menubar.item_image` no longer moves the pointer to reveal an auto-hidden bar, `menubar.click` uses AX
press / show-menu only (no synthesized mouse click), and `menubar.move` no longer synthesizes a
Cmd-drag: it validates the request and returns the instruction to Cmd-drag the item by hand. Removed
the Quartz event synthesis and `OWMoveTargetX`.

## 2026-11-28

### fix(ui,core,platform,tiling): permissions that look missing, quit that does not quit, menu bar first visit, Spaces

**What:** (1) Permission state is read by a freshly started process; a grant the running daemon cannot see yet makes it restart itself (at most twice), and the setup screen shows "Allowed, applying" plus a Restart MultiBit button. (2) Quitting the app now stops the daemon and menu bar helper that ship with it (they used to outlive the app with stale permissions); the app hard-exits 3 s after a quit starts (macOS answers a system quit with "cancel" and Qt could stay alive without a window); closing the window with a tray icon hides it. (3) The packaged app pins each executable's designated requirement to its identifier so macOS permissions survive upgrades instead of binding to a per-build hash. (4) The Menu Bar page no longer starts the helper on first visit (explicit Turn on), previews never move the pointer, `hide_app_menus` defaults to off. (5) Switching macOS desktops no longer collapses every window into one workspace: windows Accessibility cannot see (other Space, minimized) keep their workspace and leave no hole in the layout. `ping` gains `pid` and `exe`.

**Verified:** see the PR. **Not verified:** the designated-requirement trick surviving a real upgrade, macOS "Quit & Reopen" end to end, switching real Spaces, notch Macs.

## 2026-11-26

### chore(release): 0.0.2

**What:** Version bump to 0.0.2 (workspace, UI, live renderer, menu bar helper, packaging scripts). Highlights since 0.0.1: system-wide equalizer, free online wallpaper sources, menu bar hover popup, new logo, and the fixes listed below for tiling (macOS, X11, Sway/Hyprland), torrents (librqbit 9), `disk` on symlinked roots and the Wallpapers page. Linux CLI packaging is not part of this release (the equalizer needs ALSA headers the packaging container lacks).

### feat(ui,core,platform,cli): first-run onboarding and permission requests

**What:** New full-window setup on first launch: welcome, then every macOS permission MultiBit uses (Accessibility, Input Monitoring, Screen Recording, Microphone for the equalizer, Automation for two mouse actions) with its live state, an Allow button that shows the system prompt and a button that opens the System Settings pane, then a wrap-up. A banner keeps reminding while a required permission is missing; Settings > Setup reruns it. The daemon gains `permissions.status|request|open_settings` and `setup.status|complete|reset`; the CLI gains `multibit permissions` and `multibit setup`. The app bundle plist now carries the Microphone and Apple Events usage strings. See `docs/wiki/onboarding.md`.

**Verified:** unit tests for setup state and the catalogue, QML tests for the flow logic, the real daemon on macOS answering every method, the UI starting against it with no QML warnings. **Not verified:** the system prompts and the granted-after-prompt transitions (the terminal already held every permission), the Microphone and Automation requests, how macOS attributes permissions to a daemon the app starts detached, the rendered layout, and non-macOS builds.

## 2026-11-24

### feat(brand): new logo

**What:** Replaced the placeholder 2x2-tiles mark with an indigo rounded tile holding a tiled window layout (white, mint, amber). Regenerated every asset under `assets/logo/` (SVG mark, light/dark lockups, app icon, PNG set, `.icns`, `.ico`, social preview, which also said OPENWINDOW), and the window and tray icons in `ui/qml/icons/`. Removed `multibit-glyph.svg` and `multibit-mark-light.svg`: the tile carries its own background, so one mark serves both themes. Updated `make-logo.py` and the wiki brand section.

**Verified:** SVGs rendered with `rsvg-convert`; social preview and light/dark lockups inspected. **Not verified:** the app built and run with the new icons, the `.ico` on Windows, and the 16 px tray rendering on a real menu bar.

### fix(core,platform): parked windows on Linux, X11 restore, Sway/Hyprland re-tile on disable

**What:** Found by running the Linux backends in containers. (1) A window manager that pulls a parked window partly back (openbox, fluxbox, jwm; macOS already did vertically) made the parked check fail, so switching to an empty workspace flipped straight back; the check now allows `PARK_CLAMP` (120 px) in both axes. (2) X11 frames were sent with StaticGravity, which put openbox 1 px off per request (windows drifted +1,+1 on every enable/disable); NorthWest gravity is exact on openbox, icewm, fluxbox, metacity and jwm. (3) The last `_NET_MOVERESIZE_WINDOW` was lost when the daemon exited right after restoring windows (SIGTERM left one window tiled); a round trip now follows each batch. (4) `tiling disable` left Sway/Hyprland windows floating until the daemon exited; new `WindowBackend::release` re-tiles them immediately.

**Verified:** Xvfb with openbox, icewm, fluxbox, metacity, jwm; headless Sway; `cargo test --workspace` on Linux. **Not verified:** a real Hyprland (cannot start in the container), icewm/metacity cannot park windows off-screen. See `docs/wiki/linux-backend.md`.

### fix(downloads): torrents could not download from real clients (librqbit 8 -> 9)

**What:** librqbit 8.1.1 closed the connection to aria2 and Transmission with "incorrect len prefix for message id 20", so no torrent ever downloaded from a real peer (only librqbit-to-librqbit in tests). Upgraded to librqbit 9.1.0 (single listen address: first free port of the configured range is used; metadata parsing adapted). librqbit 9 waits for peers forever, so a magnet with DHT off, no tracker and no `peers` fails immediately, and one with only `peers` fails after 10 s, as documented before.

**Verified:** aria2 seeding to multibit and multibit seeding to aria2 over loopback with a local tracker: 24 MB single file, multi-file torrent, magnet metadata from a peer, pause/resume, rate limit, SHA-1 of the data identical.

### fix(core,cleaner): tiling disable with no display, disk on a symlinked root

**What:** `tiling.enable false` no longer fails (and leaves tiling stuck on) when the OS reports no displays, e.g. while the display sleeps; it restores recorded frames and always leaves the enabled state. A failed `tiling.enable true` now rolls back instead of staying enabled with an error. `disk.analyze` accepts a root that is a symlink to a directory (`/tmp` on macOS) and its 3 000 000-entry cap now stops the whole walk. `multibit awake trigger enable|disable|remove` help says the argument is the numeric id. Switching to an empty workspace on macOS no longer flips back after ~1 s: macOS clamps a parked window about 50 px above the bottom edge, which the parked-window check did not accept, so the daemon took the still-focused hidden window as a focus change. The Wallpapers page's Online card no longer logs two QML TypeErrors on load (combo box index is -1 until its model settles).

**Verified:** engine and cleaner unit tests; live daemon run on macOS.

### feat(wallpaper): free online wallpaper sources

**What:** `wallpaper.online.sources|search|download`: browse Wallhaven (SFW) and the Bing daily image and download into the library (HTTPS, fixed hosts, no redirects, 100 MiB cap). Online card on the Wallpapers page.

**Verified / Not verified:** unit tests for parsing, URL validation and the size cap; live search and download of both sources on macOS through the daemon. The QML card was not run.

### feat(menubar): hover popup for hidden items

**What:** With `show_on_hover` and `use_bar` on, hovering the toggle icon (not only an empty spot of the menu bar) opens the popup bar under the menu bar listing the hidden items. A popup opened by hover closes about 0.6 s after the pointer leaves both the menu bar's item area and the popup; clicks inside still activate items. See `docs/wiki/menu-bar.md`.

**Not verified:** needs real pointer input; compiled only.

### feat(eq): system-wide equalizer with the Equalizer APO feature set

**What:** New crate `multibit-eq` and `eq.*` methods. It reads the Equalizer APO configuration language (`Preamp`, `Filter` with PK/Modal/PEQ/LP/LPQ/HP/HPQ/BP/LS/HS/LSC/HSC/6dB/12dB/NO/AP/IIR, `Delay`, `Copy`, `GraphicEQ`, `Convolution`, `Include`, `Device`, `Channel`, `Stage`, the full expression language with `Eval`/`If`/inline expressions, Room EQ Wizard files) plus `VSTPlugin` (VST 2.4 hosting) and a `LoudnessCorrection` command (ISO 226:2003). Filters are biquads; `GraphicEQ`, `Convolution` and loudness run on a minimum-phase FIR through an FFT partitioned convolver. The daemon relays audio from a loopback input device through the chain to an output device (`cpal`), reloads on file save, and offers frequency-response analysis, validation, a benchmark and a structured editor model. Adds `multibit eq ...` and an Equalizer page in the UI. Windows' APO mechanism has no equivalent elsewhere, so system-wide use needs a loopback device (BlackHole, VB-Cable, a PulseAudio null sink). Clean-room from the public reference; Equalizer APO is GPL-2.0 and none of its source was used.

**Verified / Not verified:** see the Verified / Not verified section of `docs/wiki/equalizer.md`. Linux builds now need `libasound2-dev` (CI installs it; the Linux CLI tarball script does not yet).

### feat(mouse): mouse customization (smooth scrolling, button remaps, gestures, per-app profiles) on macOS

**What:** New crate `multibit-mouse` and `mouse.*` methods: smooth scrolling (off/regular/high, speed, trackpad simulation with momentum, reverse direction, modifier scroll modes), remapping of any button by click, double or triple click, hold or drag with optional keyboard modifiers to system actions, shortcuts, other buttons or scroll modes, drag gestures (scroll and navigate, Spaces and Mission Control, Desktop and Launchpad), per-app profiles, pointer acceleration and speed, and capture of a button press. Settings persist owner-only to `<data dir>/mouse/settings.json`. Adds `multibit mouse ...` and a Mouse page in the UI. The macOS backend is a `CGEventTap`; other OSes report unsupported. Clean-room: inspired by the public feature set of Mac Mouse Fix, no code read or copied (its license forbids derivatives without its payment system). See `docs/wiki/mouse.md`.

**Verified / Not verified:** see the Verified / Not verified section of `docs/wiki/mouse.md`.

### feat(keyboard): Karabiner-Elements-style key remapping

**What:** New crate `multibit-keyboard` and `keyboard.*` methods: a Karabiner-compatible rule engine (simple modifications, Fn keys, complex modifications with `to_if_alone` / `to_if_held_down` / `to_delayed_action` / `to_if_other_key_pressed`, simultaneous keys, variables, sticky modifiers, mouse keys, motion-to-scroll, shell / notification / open-app actions, frontmost-app / keyboard-type / input-source / variable conditions), profiles, rule import (file or https), an event viewer and a dry-run `keyboard.simulate`. macOS backend: `CGEventTap` in `multibit-platform`. Adds `multibit keyboard ...` and a Keyboard page. Off by default; holding Left+Right Shift and Left+Right Control for 3 s switches it off. See `docs/wiki/keyboard.md`.

**Verified:** unit tests (engine, config, service with a fake backend). **Not verified:** the live event tap, media-key / mouse-button posting, the Keyboard page in a live window. **Not done:** Windows and Linux backends (`Unsupported`), per-device rules and conditions, `mouse_motion_and_wheel_to_key`, caps-lock LED, `select_input_source`, expressions in `set_variable`.

### feat(awake): keep-awake sessions and triggers (Amphetamine feature set)

**What:** New crate `multibit-awake` and `awake.*` daemon methods. Sessions: indefinite, duration, until a clock time, while an app runs, while a download is in progress. Triggers (stored rules, match all/any, optional negation) on external display, USB/Bluetooth device, running or frontmost app, battery charging/level, AC power, IP address, Wi-Fi, VPN, headphones/audio output, mounted volume, sustained CPU use and partial downloads. Options: allow display sleep, screen saver after idle time, end on low battery, start session at launch, closed-display mode, Drive Alive, quick durations, tray icons. Power requests: IOKit assertions (macOS), `SetThreadExecutionState` (Windows), `systemd-inhibit` (Linux). Adds `multibit awake ...`, an Awake page and a tray "Keep awake" submenu in the UI; hotkeys work by binding any `awake.*` method. See `docs/wiki/awake.md`.

**Verified:** unit tests (engine, evaluator, probe parsers, store, service with fake backends); live macOS daemon (assertions visible in `pmset -g assertions`, trigger hold/release, persistence); Rust cross type-check for Linux and Windows. **Not verified:** Windows/Linux at runtime, closed-display mode (needs a root daemon), screen saver launch, Drive Alive on a real drive, UI in a live window. **Not built:** AppleScript (use the CLI or socket), Wi-Fi name on macOS 14+ without Location Services (reported as unsupported).

### feat(clipboard): clipboard history (Maccy-style) on macOS, Windows and Linux

**What:** New crate `multibit-clipboard` and `clipboard.*` methods: the daemon watches the system clipboard (text, 500 ms poll, `arboard` for NSPasteboard / Win32 / X11 / Wayland), keeps a deduplicated, searchable, pinnable history (default 200 unpinned entries, persisted owner-only to `<data dir>/clipboard/history.json`) and can copy any entry back. Adds `multibit clipboard ...` and a Clipboard page in the UI. See `docs/wiki/clipboard.md`.

**Verified:** unit tests with a fake clipboard; real macOS clipboard through daemon and CLI. **Not verified:** Windows and Linux runtime, the Clipboard page in a live window. **Not done:** paste into the focused app, global popup hotkey, images/files, skipping concealed password-manager copies.

### feat(menubar): macOS menu bar manager

**What:** New helper `multibit-menubar` (`menubar/`, Objective-C++ / AppKit, public APIs only) plus a daemon proxy (`menubar.*` methods, supervised helper with restart and stale-pid cleanup), CLI `multibit menubar ...`, hotkey support, a QML page (layout editor with item images and drag-and-drop, behavior, appearance with live preview, spacing, search) and packaging into the app bundle. Features follow the public feature list of Ice (hidden and always-hidden sections, show on hover/click/scroll, auto-rehide, hide app menus, separate bar for notch Macs, item search, spacing, tint/shadow/border/shapes, login item). Clean-room: no Ice source was read or used.

**Safety:** `multibit menubar spacing apply|reset` restarts apps that own menu bar items, so the CLI only previews unless `--yes`; `menubar.spacing.*` accept `dry_run`.

**Verified:** helper, sections, settings, item enumeration and images, tint overlay, bar and search panels, daemon proxy and supervision end to end on macOS 26; 331 Rust tests and native unit/smoke tests pass. **Not verified:** Cmd-drag move and synthesized clicks (the menu bar on the test Mac was full, so macOS hid test items under the notch), hover/click/scroll triggers, multiple displays, real spacing apply and login item. See `docs/wiki/menu-bar.md`.

### feat(cleaner): disk cleaner, project purge, installer sweep and disk analyzer

**What:** New `multibit-cleaner` crate and `clean.scan` / `clean.run` / `disk.analyze` daemon methods, `multibit clean|disk` CLI commands and a Cleaner page in the UI. Covers the user-level part of Mole (macOS) with equivalents for Windows and Linux (BleachBit/Stacer style): caches, logs, trash, browser and developer caches, `node_modules`/`target`-style build output, downloaded installers. Deletion only by id from a fresh scan, dry run by default, symlinks never followed. Uninstaller and `optimize` are not built; see `docs/wiki/cleaner.md` and the roadmap.

**Verified:** crate and module tests; live daemon against a throwaway `$HOME` (scan, apply, project and installer removal, unknown ids refused, log written); read-only scan of a real home. **Not verified:** Windows and Linux paths on real machines; UI page not driven by hand.

## 2026-11-23

### feat(brand): logo, app icons and v0.0.1 release packaging

**What:** Added the MultiBit mark (2x2 tiles, one lit amber) and wordmark under `assets/logo/` (SVG, PNG set, `.icns`, `.ico`, tray glyph, social preview) and used it in the README, wiki index, window/tray/dock icon, macOS bundle, Windows exe resource and Linux desktop entry. Added packaging scripts for macOS (`.app` in a DMG), Windows (MinGW cross-build zip) and Linux (podman: x86_64 CLI tarball). The app now starts a sibling `multibitd` if none is running. Workspace version is now `0.0.1` (was `0.1.0`).

**Verified:** see `docs/wiki/packaging.md` (macOS bundle run for real; Windows daemon and CLI run under Wine; Linux in containers). **Not verified:** real Windows and Linux desktops; signing/notarisation not set up.

### feat(ui): redesign the QML app as a dark "instrument panel"

**What:** New design system (`ui/qml/style/`: `Theme` tokens plus a custom Quick Controls style `OWStyle`), bundled IBM Plex Mono/Sans (SIL OFL 1.1), shared components (`Card`, `Readout`, `PageHeader`, `Badge`) and a rail-nav shell with page transitions. Every page was redone: dashboard with big readouts and tick meters, sortable process/port tables, a tiling control surface with a workspace strip, download rows with progress, wallpaper tiles and an alert-rule editor. Fixed along the way: the dashboard battery card never populated, disk meters filled the whole bar regardless of usage, and text-field placeholders were invisible. See `ui/DESIGN.md`.

**Verified:** Qt tests pass; zero QML warnings offscreen against a live daemon; every page viewed in a real window on macOS. **Not verified:** Windows/Linux rendering.

### feat: download manager, wallpaper manager, system monitor, multi-display tiling with hotkeys, Windows and Linux backends

**What:** Added `multibit-downloads` (segmented resumable HTTP, queue, speed limit, librqbit torrents), `multibit-wallpaper` plus the Qt renderer `live/` (`multibit-live`: video, gif, image and aurora/matrix/waves scenes at the desktop layer, supervised with restart), process/port/stats-history/sensors/alerts methods, multi-display tiling with `config.toml`, float rules, resize/balance, macOS global hotkeys (CGEventTap) and AXObserver events, a Windows (Win32) backend, Linux backends (X11, Hyprland, Sway), and a full QML UI for all of it. The idle daemon uses about 2% CPU (release): window notifications run only while tiling is enabled and process disk IO is sampled every 5 s.

**Verified:** workspace clippy/fmt/tests on macOS; live on macOS: tiling four real windows, real alt+N keystrokes, restore on disable, a 30 MB download with matching SHA-256, live wallpaper restart after kill, process/port kill on owned children, clean daemon shutdown. **Never run:** the Windows and Linux backends, wallpaper placement there, real torrent swarms, multi-display hardware. See `docs/wiki/platform-support.md`.

### feat(tiling): tiling window manager core with 10 workspaces on macOS

**What:** New crates `multibit-layout` (dwindle/tall/wide/fullscreen geometry) and `multibit-tiling` (workspaces, focus, swap, float), plus `TilingEngine` in `multibit-core` that applies them through the new `WindowBackend` methods (`managed_windows`, `set_frames`, `focus_window`, `focused_window`, `display_area`). macOS implements them with the Accessibility API. Workspace switches park hidden windows at the display's bottom-right corner; disabling or stopping the daemon restores original frames. New protocol methods `tiling.*`, `windows.managed|set_frame|focus` and CLI `multibit tiling ...`. Tiling is off until `multibit tiling enable`.

**Verified:** unit tests (layout, tiling state, engine against a fake desktop) and a live `set_frame` on a real window. **Not verified live:** multi-window tiling and workspace switching on a real desktop. **Not implemented:** hotkeys, multi-monitor, event-driven retiling, Windows/Linux backends.

### feat: project bootstrap — Rust daemon, CLI and Qt/QML UI

**What:** Added the Cargo workspace (`multibit-core`, `-stats`, `-ports`, `-platform`, `-daemon`, `-cli`) and a Qt 6 / QML client in `ui/`. The daemon `multibitd` serves newline-delimited JSON over a per-user local socket (`ping`, `stats.snapshot`, `ports.list`, `ports.kill`, `windows.list`). Window listing works on macOS; Windows and Linux return an explicit "not implemented" error.

**Not yet implemented:** tiling/layout, download manager, wallpaper manager (static and live), Windows and Linux window backends. See `docs/wiki/roadmap.md`.
