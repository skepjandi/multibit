# Updates

> Find a newer MultiBit release on GitHub and install it: `update.*` daemon methods, `multibit update`, and the Updates card in Settings. Crate: `multibit-update`.

## What the user sees

**Settings > Updates** shows the running version and what GitHub's newest release is. *Check now* asks GitHub; *Check once a day* (on by default) lets the daemon do it in the background. When a newer version exists a banner at the top of the app says so. **Download and install** downloads the installer, verifies it and unpacks it; the card then offers **Restart to update**, which quits MultiBit, swaps the new app in and opens it. Nothing is downloaded or replaced without that click.

From a terminal:

```bash
multibit update                 # status
multibit update check           # ask GitHub now
multibit update install         # download, verify and stage; prints progress
multibit update install --apply # ... and restart into it
multibit update apply           # restart into an already staged download
multibit update auto off        # no daily background check
```

## Daemon methods

All return the status object below, except that an error is a plain string.

| Method | Params | Effect |
|--------|--------|--------|
| `update.status` | none | Current state; no network. |
| `update.check` | none | Fetches `releases/latest` of the repository in `Cargo.toml`. Does nothing while an install is under way or staged. |
| `update.install` | none | Starts the download in a background thread and returns at once; poll `update.status`. Needs a known newer version (`update.check` first) and an installable install. |
| `update.apply` | `ui_pid` (optional) | Requires phase `ready`. Starts the detached swap script and returns; the daemon is stopped by the script. `ui_pid` is the app process to stop too; the daemon also finds every running `multibit-ui` of the bundle itself, so a CLI `apply` stops the app as well. |
| `update.set_auto_check` | `enabled` | Saved in `<data dir>/update.json`. |

Status fields: `current`, `latest`, `available` (latest is newer than current), `release_url`, `notes` (release body, at most 4000 characters), `published_at`, `checked_at` (unix seconds), `phase` (`idle`, `checking`, `downloading`, `staging`, `ready`, `failed`), `progress` (0 to 1, of the installer), `installer_size`, `error`, `auto_check`, `can_install`, `install_blocker` (why this install cannot replace itself).

## How an install is made safe

1. **Only GitHub.** Every request and every redirect hop must be `https://` on `api.github.com`, `github.com` or `*.githubusercontent.com`, without credentials or a custom port (`fetch::allowed_url`). Redirects are followed by hand to enforce this.
2. **Integrity.** The installer must be exactly the size the release lists and hash to the SHA-256 GitHub publishes for the asset (the `digest` field of the release API) or, if that is missing, the line for it in the release's `.sha256` file. A release with neither is refused. A mismatch deletes the file.
3. **The bundle is checked before it replaces anything.** The DMG is mounted read-only, `MultiBit.app` is copied next to the installed app (same volume, so the swap is a rename), and the copy must pass `codesign --verify --deep --strict`, have the bundle identifier `io.github.skepjandi.multibit` and the version the release names.
4. **The swap runs after the app is gone.** `update.apply` starts `/bin/sh` in its own process group with every path and pid as an argument (nothing is interpolated into the script). It stops the daemon and the app (an app left running would make `open` only re-activate the old one), waits up to 20 s (then kills what is left, since a surviving old daemon would block the new one), moves the old bundle aside, moves the new one in, deletes the old one and opens the app. If either move fails the old bundle is put back and opened. Output goes to `<data dir>/update/apply.log`.

The work folder `<data dir>/update/` is owner-only.

## Limits

- **Install works only for the macOS app bundle**, run from a folder the user can write to (normally `/Applications`). A development build, the command-line tarball and every other OS get `can_install: false` with the reason in `install_blocker`; the check still works and the UI links to the release page. Non-macOS code compiles to a stub that returns `Unsupported`; it has not been compiled on Windows or Linux by the author.
- **Release assets must keep their names.** The updater looks for `MultiBit-<version>-macos-<arm64|x86_64>.dmg` and its `MultiBit-<version>-macos-<arch>.sha256`, which `scripts/package-macos.sh` produces. Rename them and installs stop working.
- Signing is ad hoc, so macOS asks for no extra consent, but a build is only as trustworthy as the GitHub release it came from. The Accessibility and other grants carry over an update because `package-macos.sh` pins the designated requirement (see [Onboarding](./onboarding.md)).
- GitHub's unauthenticated API allows 60 requests an hour per address; the daemon uses one a day.
- The first version with this feature cannot be reached by updating from an older one: upgrade from 0.0.2 by hand once.

## Verified

See the Verified / Not verified section of the changelog entry for what was run and what was not.
