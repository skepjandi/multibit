# MultiBit — Agent Rules

> Rules for AI coding agents working in this repository.

## Read the Wiki First

**Before touching any code, read the relevant wiki page(s).** The wiki (`docs/wiki/`) is the canonical reference for the daemon, the wire protocol, every module, each OS backend, and the UI.

- Changing the wire protocol or adding a method? → read `docs/wiki/daemon-protocol.md`
- Window management or an OS backend? → read `docs/wiki/window-manager.md` and `docs/wiki/platform-support.md`
- Ports or stats? → read `docs/wiki/ports-and-stats.md`
- QML or the UI client? → read `docs/wiki/ui.md`
- Crate layout, data flow, tech-stack decisions? → read `docs/wiki/architecture.md`
- Planned modules (downloads, wallpapers) → read `docs/wiki/roadmap.md`

If the wiki is wrong or missing, fix it first — then make your code change. See the wiki accuracy rule below.

## Worktrees (ALWAYS)

**All agent work — fixes, features, refactors, even small edits — must happen inside a git worktree. Never edit files in the main worktree's working tree directly.**

This repo runs **multiple concurrent agent sessions** on different branches and issues. The main worktree is a shared resource. Editing it directly causes race conditions where one agent's uncommitted changes block or corrupt another's work.

### Workflow

```bash
# From the repo root (the main worktree):
git worktree add -b <type>/<scope>-<slug> .worktrees/<scope>-<slug> main
# e.g.  git worktree add -b feat/windows-backend .worktrees/windows-backend main
```

Always create the worktree under `.worktrees/` at the repo root (gitignored) — never in `/tmp`, the home directory, or anywhere outside the repo. Cargo's `target/` and the UI's `build-ui/` are per-worktree; do not symlink them between worktrees.

### Rules

- **Never leave code in main.** The main working tree must always be clean — no uncommitted changes, no staged files.
- **One worktree per branch.** Always branch from `main` (after `git fetch origin`, from `origin/main`), never from another worktree's branch.
- **Coordinate before touching shared files.** Check `git worktree list` and `git status` in other worktrees before editing `crates/multibit-core/src/protocol.rs` or `service.rs`; every client depends on them.
- **Do not commit secrets or tokens** — review `git diff` before committing.
- **Clean up** with `git worktree remove <path>` once the branch is merged, then verify `git status` in main is clean.

## Testing

All checks must pass before pushing:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cmake -S ui -B build-ui -DCMAKE_PREFIX_PATH=<qt prefix> && cmake --build build-ui   # UI builds
```

- **Never push failing checks.** CI runs the same suite on macOS, Windows and Linux.
- New daemon/module behavior needs a Rust test beside the code (`#[cfg(test)]`) or in the crate's `tests/`.
- Tests must be deterministic and must not depend on what happens to be running on the host (no assertions on specific processes, ports or windows other than ones the test creates itself).
- Do not use screenshots or LLM visual inspection as test evidence. Verify behavior programmatically; leave manual UI testing to the user and state clearly what remains unverified in the PR.
- OS-specific code (`#[cfg(target_os = ...)]`) must compile-check on its OS in CI. If you cannot run it locally, say so in the PR instead of claiming it works.
- For macOS integration and UI testing, prefer a lightweight macOS VM on Apple hardware, with an interactive desktop the user can open and use as well as the agent. Keep the VM and its data persistent between sessions; share only the test worktree or build artifacts needed for the task.
- Tell the user how to open the VM and which build was tested. Do not assume a VM is installed or claim VM coverage without running the test there; if it is unavailable, report that and the environment actually used. A VM does not replace checks requiring real hardware or macOS permissions.
- Never reset, delete, or change access to a shared VM without the user's permission; do not expose its desktop or files to the network without explicit authorization.

## Self-Documenting Code

- Clear names; comments only for non-obvious *why* (OS quirks, permission requirements, protocol invariants).
- No `unwrap()`/`expect()` on fallible OS or IO calls in non-test code; return typed errors (`thiserror`).
- Keep functions short and focused. Follow the existing crate layout: protocol in `multibit-core`, OS access behind traits in `multibit-platform`, one crate per module.
- **Never keep deprecated code.** Migrate to the replacement in the same change that touches it.
- **Zero tolerance for warnings:** `cargo clippy -- -D warnings` must be clean. No `#[allow(...)]` without a comment saying why.
- **No stubs that pretend to work.** An unimplemented OS backend must return `PlatformError::Unsupported`, never an empty success.

## Architecture Rules

- **The daemon owns all state and OS access.** The CLI and the QML UI are clients of the wire protocol only; they never call OS APIs themselves.
- **Protocol changes are additive.** New methods get new names; existing method params/results do not change shape without a version bump and wiki update.
- **The daemon can terminate processes.** The socket lives in a 0700 directory (see `ipc::prepare`). Never widen those permissions, never listen on TCP.
- **Qt stays dynamically linked (LGPL).** Do not add GPL-only Qt modules or static Qt linking, and do not copy code from GPL projects (komorebi's license, misterdownloadmanager and beamer are GPL/restricted — read licenses before borrowing anything).
- **Sandbox-sensitive features** (Accessibility/window control, killing processes, live wallpaper windows) are documented in `docs/wiki/platform-support.md`. Keep that table accurate when behavior changes.

## Second-Order Thinking Before Every Change

**Never fix something without understanding its ripples.** Before making any change, ask:

- **What does this code talk to?** Find callers and consumers; a protocol change affects the daemon, the CLI and the UI.
- **What does this code touch on each OS?** A fix that works on macOS may be a no-op or a crash on Windows/Wayland.
- **Am I treating the symptom or the cause?** If the bug keeps appearing, the "fix" may be masking a design problem.
- **What breaks when this scales?** A poll that is fine for 50 windows may not be for 5,000 sockets.
- **Is this change reversible?** Prefer incremental, reversible changes.

If you are uncertain about the impact of a change — **stop and ask**.

## Git Discipline

- **Never commit or push directly on `main`.** All agent changes go on a dedicated branch and through a pull request, even small fixes. (The initial repository bootstrap is the only exception.)
- Atomic commits with descriptive, imperative messages using conventional-commit prefixes (`feat(ports):`, `fix(platform):`, `docs(wiki):`).
- No `target/`, `build-ui/`, `.DS_Store`, `.env` or other build artifacts.
- Branch per feature, rebase before merging.

## Documentation

Two surfaces with different purposes:

- **`CHANGELOG.md`** (repo root) — single-PR fixes and narrow entries, grouped by date descending: title, area (conventional-commit prefix), 2–4 line summary, PR reference. Default location for any new change.
- **GitHub Wiki** — the public-facing wiki, mirrored from `docs/wiki/` by `.github/workflows/sync-wiki.yml` on every merge to `main`. A new wiki page is appropriate only when a change crosses architectural boundaries (new module, new OS backend, protocol change) or teaches contributors how the system works. Manual edits on the GitHub Wiki are overwritten.

To add a wiki page: write `docs/wiki/<name>.md`, add it to `docs/wiki/index.md`, open a PR.

Wiki updates are part of the definition of done for **architecture-level changes**. **Wiki accuracy is a living concern:** if you find a page that is wrong (file name, method name, params, path, platform claim), fix it in the same PR.

## Data Safety

- **Never push secrets, API keys, or auth tokens.**
- `.env` is in `.gitignore` — use `.env.example` for templates.
- Never log process command lines or environment variables from the ports/stats modules; they can contain secrets.
