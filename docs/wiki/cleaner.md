# Cleaner

> `multibit-cleaner` behind `clean.scan`, `clean.run` and `disk.analyze`. Glue: `crates/multibit-core/src/modules/cleaner.rs`. Inspired by the feature set of [Mole](https://github.com/tw93/mole) (macOS), [BleachBit](https://github.com/bleachbit/bleachbit) and [Stacer](https://github.com/oguzhaninan/Stacer) (Windows/Linux). Mole is GPL-3.0: no code was copied; the rule tables are written independently.

Everything runs as the current user. Nothing needing elevation is touched (system logs, Windows Update, `/var/cache`, package-manager caches).

## Safety model

- `clean.scan` builds `Item`s from a fixed rule table. Clients never supply paths to delete.
- `clean.run` takes item **ids**, re-scans, and deletes only ids present in that fresh scan; anything else is returned in `unknown` and ignored.
- `dry_run` defaults to **true**; only an explicit `false` deletes.
- Symlinks are never followed (sizing or deleting), except that the `disk.analyze` root itself may be a symlink to a directory; a cache root that is itself a symlink is skipped.
- Project output (`node_modules`, `target`, ...) is only matched next to a marker file (`package.json`, `Cargo.toml`, ...) and only if untouched for `min_age_days` (default 7).
- Deletion is permanent (not Trash/Recycle Bin), continues past entries that are in use, and counts them in `failures`.
- Each cleaned item appends `unix_seconds<TAB>id<TAB>bytes<TAB>failures` to `<data_dir>/cleaner.log`. No file names or command lines are logged.

## Methods

| Method | Params | Result |
|--------|--------|--------|
| `clean.scan` | `{ groups?: string[], roots?: string[], min_age_days?: u64 }` | `Item[]`, largest first: `{ id, group, label, path, bytes, files }`. `groups`: `system`, `browser`, `developer`, `project`, `installer`; omitted = all. `roots` = absolute dirs searched for project output (default: `~/Projects`, `Developer`, `dev`, `code`, `src`, `repos`, `workspace`, `GitHub`, `Documents/GitHub`, depth 6) |
| `clean.run` | `{ ids: string[], dry_run?: bool (default true), roots?, min_age_days? }` | `{ dry_run, freed_bytes, items: [{ id, bytes, failures }], unknown: string[] }` |
| `disk.analyze` | `{ path?: string (absolute, default home), limit?: u64 (default 30, max 500) }` | `{ path, total_bytes, files, truncated, entries: [{ name, path, bytes, is_dir }], largest_files: [{ path, bytes }] }`. Read-only; stops after 3 000 000 entries (`truncated`) |

Sizes are allocated bytes on unix and file length on Windows. Nested targets are not double counted: `user-cache` excludes `pip-cache`, browser caches and the like.

## What each OS scans

| Group | macOS | Windows | Linux |
|-------|-------|---------|-------|
| system | `~/Library/Caches`, `~/Library/Logs`, `~/.Trash` | `%TEMP%`, crash dumps, thumbnail/icon cache, INetCache, WER reports | `$XDG_CACHE_HOME` (`~/.cache`), thumbnails, `~/.local/share/Trash` |
| browser | Chrome, Edge, Brave, Firefox caches | Chrome, Edge, Brave (`Default` profile cache) | Chrome, Chromium, Edge, Brave, Firefox caches |
| developer | npm, pip, Yarn, Go build, Homebrew downloads, Cargo registry cache, Gradle caches, Xcode DerivedData | npm, pip, Yarn, Go build, Cargo, Gradle | npm, pip, Yarn, Go build, Cargo, Gradle |
| installer | `~/Downloads/*.dmg, *.pkg` | `*.exe, *.msi, *.msix` | `*.deb, *.rpm, *.AppImage` |
| project | `node_modules`, `.next`, `.nuxt`, `target`, `.gradle`, `Pods`, `.build`, `.venv`, `venv` | same | same |

Not built (Mole has them): app uninstaller with leftovers, `optimize` maintenance tasks (DNS flush, database rebuilds), Recycle Bin emptying on Windows (needs the Shell API), privileged cleanup. See the [roadmap](./roadmap.md).

## Clients

```bash
multibit clean                          # list (system, browser, developer); deletes nothing
multibit clean --apply                  # delete what was listed
multibit clean -g project -g installer  # opt in to project output and installers
multibit clean -g project --root ~/work --min-age-days 30 --apply
multibit disk ~/Downloads --limit 20
```

The UI's **Cleaner** page scans, shows checkboxes (project output and installers start unchecked), confirms, then runs; below it a folder usage panel calls `disk.analyze`.

## Platform status

Verified on macOS (unit tests, live daemon against a throwaway `$HOME`, read-only scan of a real home). Windows and Linux rule tables compile and the Linux layout is unit-tested on any host, but the paths have **never been checked on real Windows or Linux machines**.
