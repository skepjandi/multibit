# Clipboard

Clipboard history in the spirit of [Maccy](https://github.com/p0deje/Maccy) (macOS, MIT). The daemon watches the system clipboard, keeps a searchable, pinnable, persisted list of copied text and can put any entry back. One implementation serves all three OSes. Code: `crates/openwindow-clipboard` (logic), `crates/openwindow-core/src/modules/clipboard.rs` (`Module` glue, `shutdown` stops the watcher), `ui/qml/Clipboard.qml`, `openwindow clipboard` in the CLI.

## Equivalents on other systems

Maccy is macOS-only. The same idea exists elsewhere; they are prior art for behavior, not code sources (CopyQ is GPL-2.0 and Ditto is GPL-3.0, so nothing is copied from them):

| OS | Existing tools | What OpenWindow uses instead |
|----|----------------|------------------------------|
| macOS | Maccy | `NSPasteboard` through the `arboard` crate |
| Windows | Ditto, built-in history (Win+V) | Win32 clipboard through `arboard` (`clipboard-win`) |
| Linux | CopyQ, GPaste, Clipman, Klipper | X11 selection or Wayland `wlr-data-control` through `arboard` |

## Behavior

- **Text only.** Images, files and rich text are ignored; a non-text clipboard is simply skipped.
- **Polling.** The worker thread reads the clipboard every 500 ms. No OS has a portable change event for text (macOS has only `changeCount`, X11 needs XFixes, Windows needs a listener window), and Maccy polls the same way.
- **Dedupe.** Copying text already in the list moves it to the top and counts the copy; it is not duplicated.
- **Not recorded:** blank text, and text over 256 KiB (`MAX_ENTRY_BYTES`).
- **Limit.** At most `max_items` unpinned entries (default 200, 1 to 5000); the oldest are evicted. Pinned entries are never evicted and do not count against the limit.
- **Order.** Listing is pinned first, then newest first.
- **Search.** Every whitespace-separated word must appear in the entry, case-insensitive.
- **Pause.** While paused, copies are seen but never stored; resuming does not back-fill them.
- **Copy back.** `clipboard.copy` writes the entry to the system clipboard and moves it to the top. It does not paste into the focused app (that needs Accessibility on macOS and input injection elsewhere).
- **Persistence.** `history.json` under `<data dir>/clipboard/` (see `openwindow-config`: macOS `~/Library/Application Support/openwindow`, Windows `%LOCALAPPDATA%\openwindow`, Linux `$XDG_DATA_HOME/openwindow`). The file is written atomically and owner-only (0600 on Unix). A corrupt file is moved to `history.json.corrupt` and reported in `clipboard.status.store_error`; it is never silently overwritten.
- **No clipboard reachable** (Linux without a display, a locked session): `clipboard.status.backend_error` says why, listing still works, and the watcher retries every 5 s. `clipboard.copy` fails with that error.

## Protocol

| Method | Params | Result |
|--------|--------|--------|
| `clipboard.list` | `{ query?: string, limit?: number = 100 }` | `[{ id, preview, length, pinned, copied_at, copies }]`. `preview` is the first 300 characters; `length` counts characters of the full text; `copied_at` is Unix milliseconds |
| `clipboard.get` | `{ id }` | `{ id, text }` (full text) |
| `clipboard.copy` | `{ id }` | `{ id, copied: true }`; error if the entry is gone or the clipboard is unavailable |
| `clipboard.pin` | `{ id, pinned?: bool = true }` | `{ id, pinned }` |
| `clipboard.remove` | `{ id }` | `{ id, removed: true }` |
| `clipboard.clear` | `{ keep_pinned?: bool = true }` | `{ removed }` |
| `clipboard.pause` | `{ paused: bool }` | `{ paused }` |
| `clipboard.set_limit` | `{ max_items: 1..=5000 }` | `{ max_items }` |
| `clipboard.status` | none | `{ paused, count, pinned, max_items, backend_error, store_error }` |

Unknown ids fail with `no clipboard entry <id>`. Ids are never reused.

## Privacy

History is plaintext on disk and can contain passwords. Mitigations today: owner-only file, `clipboard.pause`, `clipboard.clear`. **Not done:** skipping entries that password managers mark as concealed (`org.nspasteboard.ConcealedType` on macOS, `ExcludeClipboardContentFromMonitorProcessing` on Windows, `x-kde-passwordManagerHint` on Linux) and per-app ignore lists. `arboard` cannot read those flags; supporting them needs per-OS code.

## Verification status

Unit tests use a fake clipboard. The real `NSPasteboard` path was run on macOS against `pbcopy`/`pbpaste` through the daemon and CLI. The Windows and Linux (X11, Wayland) paths are `arboard` and have **not** been run on those systems.
