# Windows Backend

> Win32 implementation of `WindowBackend` and `HotkeyBackend` in `crates/openwindow-platform/src/windows/`.

**Status: implemented, type-checked and linted for `x86_64-pc-windows-msvc` from macOS; never run on real Windows.** Everything below describes intended runtime behavior. Only the pure logic is unit-tested (on every OS).

## Files

| File | Role |
|------|------|
| `src/windows/mod.rs` | `WindowsBackend`: enumeration, move/resize, focus, monitors, DPI setup |
| `src/windows/hotkeys.rs` | `WindowsHotkeys`: `RegisterHotKey` on its own message-loop thread |
| `src/win_logic.rs` | Pure logic, no Win32 dependency: VK mapping, modifier flags, managed-window predicate, DWM border compensation, rect conversion |
| `tests/win_logic.rs` | Includes `win_logic.rs` by path so its 15 unit tests run on macOS/Linux too |

Uses the `windows` crate 0.61 (features: Foundation, Dwm, Gdi, Threading, HiDpi, KeyboardAndMouse, WindowsAndMessaging).

## Windows

- **Ids:** `WindowId` is the `HWND` value as `u64`.
- **`list_windows`:** `EnumWindows` (front to back). Kept: visible, not cloaked (`DWMWA_CLOAKED`), non-empty title, not a tool window (unless `WS_EX_APPWINDOW`), not a shell window, not the daemon's own process. Minimized windows are included (`on_screen: false`). `app` is the executable file name from `QueryFullProcessImageNameW` (empty if the process cannot be opened, e.g. elevated). Title/app are never taken from command lines.
- **`managed_windows`:** the list above, plus: not minimized, not a borderless-fullscreen cover (no `WS_CAPTION` and covering the whole monitor), not `WS_EX_NOACTIVATE`, not `WS_EX_TOOLWINDOW`, not an owned popup/dialog (owner set and no `WS_EX_APPWINDOW`), and has `WS_CAPTION` or `WS_THICKFRAME`. Maximized windows are managed. Excluded shell classes: `Progman`, `WorkerW`, `Shell_TrayWnd`, `Shell_SecondaryTrayWnd`, `Windows.UI.Core.CoreWindow`, overflow/XAML island hosts, and others; excluded host executables: `StartMenuExperienceHost`, `SearchHost`, `SearchApp`, `ShellExperienceHost`, `LockApp`, `TextInputHost`.
- **Frames:** reported frames are the *visible* bounds (`DWMWA_EXTENDED_FRAME_BOUNDS`), falling back to `GetWindowRect`.
- **`set_frames`:** per window: skip if gone, minimized or hung (`IsHungAppWindow`); `SW_RESTORE` if maximized; measure the invisible resize border (`GetWindowRect` minus extended bounds), `SetWindowPos` with `SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER` so the visible frame equals the target, then re-measure and correct once (a move to a monitor with another DPI changes the borders). Windows refusing the move with access denied (elevated, UIPI) are skipped silently; other failures are returned after all windows were attempted.
- **`focus_window`:** restores if minimized, then `AttachThreadInput` to the foreground thread + `BringWindowToTop` + `SetForegroundWindow`; if refused, synthesizes an Alt tap (`keybd_event`) and retries; verifies via `GetForegroundWindow`. Returns an error if Windows still refuses (typically an elevated target while the daemon is not elevated). The Alt tap can flash an app's menu bar accelerator state; that is the cost of the workaround.
- **`focused_window`:** `GetForegroundWindow`, `Some` only if it passes the managed rules.

## Displays and coordinates

`displays()` uses `EnumDisplayMonitors` + `GetMonitorInfoW`; `area` is the monitor **work area** (taskbar excluded), primary first. `id` is the `HMONITOR` value (stable while the monitor layout is unchanged, may change after a display reconfiguration). `display_area()` is the primary work area. Coordinates are virtual-desktop pixels; monitors left of or above the primary have negative values.

**DPI:** on first use the process sets per-monitor-v2 awareness (`SetProcessDpiAwarenessContext`) so all monitor and window rects are physical pixels, consistent with `SetWindowPos`. If an application manifest already fixed the awareness the call fails harmlessly and the manifest value wins; for correct multi-DPI tiling the daemon should not be system-DPI-aware or unaware.

## Workspace parking

The engine parks windows of inactive workspaces at `(right-1, bottom-1)` of the display work area. Windows allows such positions for ordinary top-level windows, so no special handling is needed, and the engine's frame reading (visible bounds) round-trips with `is_parked`. Caveats (unverified on hardware):
- A parked window is still "visible" and not minimized, so it remains in `managed_windows`/taskbar and can be Alt-Tabbed to; focusing it will make the engine re-tile it.
- With a second monitor to the right of or below the primary, the 1 px corner touches that monitor, so the parked window's top-left pixel sits on the neighbouring monitor's edge region (the window is effectively off the primary but may appear on the neighbour near its corner). Windows is documented to keep titled windows reachable only when the user drags them; programmatic `SetWindowPos` is not clamped.

## Hotkeys

`WindowsHotkeys::register` resolves every chord first (`Chord` key to virtual key; unknown key or an id above `0xBFFF` is a `Backend` error), then spawns one thread that creates its message queue, calls `RegisterHotKey(None, id, mods | MOD_NOREPEAT, vk)` for each binding and runs `GetMessageW`. `WM_HOTKEY` calls the callback with the binding id (on that thread). Dropping the `HotkeyGuard` posts `WM_QUIT`, the thread unregisters all hotkeys and is joined.

If any binding fails, everything registered so far is rolled back and `register` returns an error naming the chord, e.g. ``hotkey `alt+shift+h` is already registered by another application (or reserved by Windows)`` (Win32 error 1409). `win` is the Windows key; `RegisterHotKey` consumes the chord so the focused app and Start menu do not see it, but Windows reserves some combinations (e.g. `win+l`, `win+d`) which fail with the error above.

Key mapping: letters/digits are layout independent; `f1`..`f24`, arrows, `space`, `return`, `tab`, `escape`, `backspace` map to their `VK_*` codes; punctuation (`comma`, `period`, `minus`, `equal`, `slash`, `backslash`, `semicolon`, `quote`, `grave`, `lbracket`, `rbracket`) maps to `VK_OEM_*`, which follow the active keyboard layout's physical key positions (US assumptions).

## Permissions and limits

- No permission prompts. Controlling or moving elevated (administrator) windows requires an elevated daemon (UAC/UIPI).
- No change-notification hook: the trait has none, so the engine relies on its polling tick.
- Virtual desktops: windows on other virtual desktops are cloaked and therefore not managed.
- Shell/overlay exclusions are by class and executable name and may need extension for new Windows builds.

## Verified vs unverified

| Item | State |
|------|-------|
| `cargo check -p openwindow-platform --target x86_64-pc-windows-msvc` | passes |
| `cargo clippy -p openwindow-platform --target x86_64-pc-windows-msvc -- -D warnings` | passes |
| `cargo check -p openwindow-platform --target x86_64-unknown-linux-gnu` | passes |
| Pure logic (VK map, modifier flags, managed predicate, border math, rect conversion): `cargo test -p openwindow-platform --test win_logic` | 15 tests pass on macOS |
| Enumeration, moving, DPI behavior, focus stealing workaround, monitors, hotkey registration and conflicts, parking | **unverified: never executed on Windows** |
| `cargo check --workspace --target x86_64-pc-windows-msvc` | fails on this host in `ring`'s C build script (no MSVC headers for `cc`), unrelated to this crate |
