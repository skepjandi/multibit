# Roadmap

> What is not built yet. Everything built is listed in [Platform Support](./platform-support.md).

0. **Menu bar manager follow-ups:** verify move/click/triggers on a Mac with free menu bar room, multi-display, profiles for layouts, item groups and spacer items, conditional show rules.
1. **Run Windows and Linux for real.** The Windows backend, Linux backends, Windows/Linux wallpaper placement and the UI on those OSes are written and type-checked but never run. CI builds them; someone must run them on real machines and fix what breaks.
2. **Windows/Linux event-driven retiling** (`WindowBackend::watch`): `SetWinEventHook`, X11 property events, Hyprland/Sway event sockets. They poll today.
3. **Tree layouts** (i3/AeroSpace style nested splits, interactive resize, window borders, animations). Layouts today are flat lists.
4. **Torrent seeding across daemon restarts**, DHT/tracker discovery verified against a real swarm; browser extension for download capture (native messaging).
5. **Stats extras:** history in SQLite beyond one hour, GPU temperature on macOS, per-process network.
6. **Input sharing (maybe):** beamer (Python, GPL-3.0) shares one keyboard/mouse across machines; out of scope, noted as a possible module.
7. **Cleaner extras** (from Mole): app uninstaller with leftover discovery per OS, `optimize` maintenance tasks, Windows Recycle Bin emptying, opt-in privileged cleanup (system logs, `apt`/`dnf` caches), Trash instead of permanent delete for installers/projects, a whitelist of protected items.
8. **Clipboard extras:** paste into the focused app, a global popup hotkey, images/files/rich text, skipping concealed password-manager copies and per-app ignore lists (see [Clipboard](./clipboard.md#privacy)).
9. **Packaging:** notarised DMG, Homebrew cask, winget, Flathub; Mac App Store feasibility study (see Platform Support).
10. **Awake follow-ups:** a root helper for closed-display mode on macOS, Windows probes for USB, Bluetooth and audio, Wi-Fi name on macOS 14+ through a Location-authorized helper, screen saver on Windows, a scriptable AppleScript dictionary (needs a Cocoa app target), display control beyond logind inhibitors on Linux (see [Awake](./awake.md)).
11. **Mouse extras:** Windows and Linux backends, a gesture editor for custom drag directions, per-display pointer speed, importing settings (see [Mouse](./mouse.md)).
12. **Equalizer follow-ups:** a driverless capture path (macOS Core Audio process taps with muted taps, Windows per-process loopback) so no virtual device is needed, VST 3 hosting and plugin editor windows, resampling of impulse responses, reading the system volume for `LoudnessCorrection`, per-application stages, Linux packaging (the CLI tarball script does not install ALSA development files yet) (see [Equalizer](./equalizer.md)).
