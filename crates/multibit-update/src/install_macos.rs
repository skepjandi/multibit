//! Installing into the running `MultiBit.app`.
//!
//! The new bundle is mounted from the verified DMG, copied next to the installed one (same
//! volume, so the final swap is a rename), checked, and only then swapped in by a detached
//! shell script after the app and daemon have exited. The old bundle is kept until the new one
//! is in place and is restored if the swap fails.

use crate::UpdateError;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BUNDLE_ID: &str = "io.github.skepjandi.multibit";
const BUNDLE_NAME: &str = "MultiBit.app";
const LAUNCHER: &str = "/usr/bin/open";

/// Positional arguments: launcher, app, staged, old, then pids to stop. Everything is passed
/// as arguments, never interpolated into the script.
const SWAP_SCRIPT: &str = r#"
launcher="$1"; app="$2"; staged="$3"; old="$4"; shift 4
sleep 1
alive() { for pid in "$@"; do [ "$pid" -gt 1 ] 2>/dev/null && kill -0 "$pid" 2>/dev/null && return 0; done; return 1; }
for pid in "$@"; do [ "$pid" -gt 1 ] 2>/dev/null && kill -TERM "$pid" 2>/dev/null; done
n=0
while alive "$@" && [ "$n" -lt 100 ]; do sleep 0.2; n=$((n+1)); done
# A daemon that outlives the swap would keep serving the old code and block the new one.
for pid in "$@"; do [ "$pid" -gt 1 ] 2>/dev/null && kill -KILL "$pid" 2>/dev/null; done
rm -rf "$old"
if ! mv "$app" "$old"; then
  echo "cannot move the installed app aside" >&2
  rm -rf "$staged"
  exec "$launcher" "$app"
fi
if ! mv "$staged" "$app"; then
  echo "cannot move the new app into place; restoring the old one" >&2
  mv "$old" "$app"
  exec "$launcher" "$app"
fi
rm -rf "$old"
exec "$launcher" "$app"
"#;

fn io(context: &str, error: impl std::fmt::Display) -> UpdateError {
    UpdateError::Io(format!("{context}: {error}"))
}

fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<String, UpdateError> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| io(program, e))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    Err(UpdateError::Io(format!(
        "{program} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

/// The installed bundle this daemon belongs to, when it can be replaced.
pub fn target() -> Result<PathBuf, UpdateError> {
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|e| io("cannot locate the daemon", e))?;
    // .../MultiBit.app/Contents/MacOS/multibitd
    let bundle = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app") && p.join("Contents/MacOS").is_dir())
        .ok_or_else(|| {
            UpdateError::Unsupported(
                "this daemon does not run from MultiBit.app (a development or command-line install); download the new version from the release page"
                    .into(),
            )
        })?;
    let parent = bundle
        .parent()
        .ok_or_else(|| UpdateError::Unsupported("the app has no parent folder".into()))?;
    if !writable(parent) {
        return Err(UpdateError::Unsupported(format!(
            "{} is not writable by this user; replace the app by hand from the release page",
            parent.display()
        )));
    }
    Ok(bundle.to_path_buf())
}

fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(dir.as_os_str().as_bytes())
        // SAFETY: `path` is a valid NUL-terminated string that outlives the call.
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

fn staging_path(target: &Path) -> PathBuf {
    target.with_file_name(format!(".{BUNDLE_NAME}.update"))
}

fn old_path(target: &Path) -> PathBuf {
    target.with_file_name(format!(".{BUNDLE_NAME}.old"))
}

/// Detaches the image on drop so an early error never leaves it mounted.
struct Mounted<'a>(&'a Path);

impl Drop for Mounted<'_> {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-force", "-quiet"])
            .arg(self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Copies the app out of `dmg` beside `target` and verifies it: valid signature, this app's
/// bundle identifier, exactly `version`. Returns the staged bundle.
pub fn stage(
    dmg: &Path,
    target: &Path,
    version: &str,
    work: &Path,
) -> Result<PathBuf, UpdateError> {
    let mount = work.join("mount");
    drop(Mounted(&mount));
    std::fs::create_dir_all(&mount).map_err(|e| io("cannot create the mount point", e))?;
    let staged = staging_path(target);
    let copied = copy_app(dmg, &mount, &staged).and_then(|()| verify(&staged, version));
    let _ = std::fs::remove_dir(&mount);
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&staged);
    }
    copied.map(|()| staged)
}

fn copy_app(dmg: &Path, mount: &Path, staged: &Path) -> Result<(), UpdateError> {
    run(
        "/usr/bin/hdiutil",
        &[
            "attach".as_ref(),
            "-nobrowse".as_ref(),
            "-readonly".as_ref(),
            "-noverify".as_ref(),
            "-noautoopen".as_ref(),
            "-mountpoint".as_ref(),
            mount.as_os_str(),
            dmg.as_os_str(),
        ],
    )?;
    let _mounted = Mounted(mount);
    let source = mount.join(BUNDLE_NAME);
    if !source.is_dir() {
        return Err(UpdateError::Invalid(format!(
            "the disk image has no {BUNDLE_NAME}"
        )));
    }
    let _ = std::fs::remove_dir_all(staged);
    run("/usr/bin/ditto", &[source.as_os_str(), staged.as_os_str()])?;
    Ok(())
}

fn plist_value(app: &Path, key: &str) -> Result<String, UpdateError> {
    run(
        "/usr/libexec/PlistBuddy",
        &[
            "-c".as_ref(),
            format!("Print :{key}").as_ref(),
            app.join("Contents/Info.plist").as_os_str(),
        ],
    )
}

fn verify(app: &Path, version: &str) -> Result<(), UpdateError> {
    run(
        "/usr/bin/codesign",
        &[
            "--verify".as_ref(),
            "--deep".as_ref(),
            "--strict".as_ref(),
            app.as_os_str(),
        ],
    )?;
    let id = plist_value(app, "CFBundleIdentifier")?;
    if id != BUNDLE_ID {
        return Err(UpdateError::Invalid(format!(
            "the new app is {id:?}, not {BUNDLE_ID:?}"
        )));
    }
    let found = plist_value(app, "CFBundleShortVersionString")?;
    if found != version {
        return Err(UpdateError::Invalid(format!(
            "the new app is version {found}, the release says {version}"
        )));
    }
    Ok(())
}

/// Pids of every running app window process of the bundle at `target`. The CLI cannot name
/// the app's pid, and an old app left running would survive the swap: `open` would then only
/// re-activate it instead of starting the new one.
fn app_pids(target: &Path) -> Vec<u32> {
    use sysinfo::{ProcessesToUpdate, System};
    let ui = target.join("Contents/MacOS/multibit-ui");
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::All, true);
    system
        .processes()
        .values()
        .filter(|p| p.exe().is_some_and(|exe| exe == ui))
        .map(|p| p.pid().as_u32())
        .collect()
}

/// Starts the detached swap: it stops this daemon, the app (`ui_pid` when the caller knows it,
/// plus any other running copy of the bundle's app), replaces the bundle with `staged`, and
/// opens it.
pub fn apply(target: &Path, staged: &Path, work: &Path, ui_pid: u32) -> Result<(), UpdateError> {
    if !staged.is_dir() {
        return Err(UpdateError::Invalid("the downloaded update is gone".into()));
    }
    let mut pids = vec![std::process::id(), ui_pid];
    pids.extend(app_pids(target));
    pids.sort_unstable();
    pids.dedup();
    spawn_swap(LAUNCHER, target, staged, work, &pids)
}

fn spawn_swap(
    launcher: &str,
    target: &Path,
    staged: &Path,
    work: &Path,
    pids: &[u32],
) -> Result<(), UpdateError> {
    use std::os::unix::process::CommandExt;
    let log =
        std::fs::File::create(work.join("apply.log")).map_err(|e| io("cannot write the log", e))?;
    let log_err = log.try_clone().map_err(|e| io("cannot write the log", e))?;
    Command::new("/bin/sh")
        .args(["-c", SWAP_SCRIPT, "multibit-update", launcher])
        .arg(target)
        .arg(staged)
        .arg(old_path(target))
        .args(pids.iter().map(u32::to_string))
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err)
        // Its own process group: it must outlive the daemon it is about to stop.
        .process_group(0)
        .spawn()
        .map(drop)
        .map_err(|e| io("cannot start the installer", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn fake_app(dir: &Path, version: &str, id: &str) -> PathBuf {
        let app = dir.join(BUNDLE_NAME);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleExecutable</key><string>multibit-ui</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
</dict></plist>"#
            ),
        )
        .unwrap();
        std::fs::write(app.join("Contents/MacOS/multibit-ui"), "#!/bin/sh\n").unwrap();
        run(
            "/usr/bin/codesign",
            &[
                "--force".as_ref(),
                "--sign".as_ref(),
                "-".as_ref(),
                app.as_os_str(),
            ],
        )
        .unwrap();
        app
    }

    fn make_dmg(version: &str, id: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let content = dir.path().join("content");
        std::fs::create_dir(&content).unwrap();
        fake_app(&content, version, id);
        let dmg = dir.path().join("update.dmg");
        run(
            "/usr/bin/hdiutil",
            &[
                "create".as_ref(),
                "-quiet".as_ref(),
                "-srcfolder".as_ref(),
                content.as_os_str(),
                "-format".as_ref(),
                "UDZO".as_ref(),
                dmg.as_os_str(),
            ],
        )
        .unwrap();
        (dir, dmg)
    }

    fn marker(app: &Path) -> Option<String> {
        std::fs::read_to_string(app.join("marker")).ok()
    }

    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    #[test]
    fn stages_a_verified_app_from_a_disk_image() {
        let (_dmg_dir, dmg) = make_dmg("9.9.9", BUNDLE_ID);
        let install = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let target = install.path().join(BUNDLE_NAME);
        let staged = stage(&dmg, &target, "9.9.9", work.path()).unwrap();
        assert_eq!(staged, staging_path(&target));
        assert_eq!(
            plist_value(&staged, "CFBundleShortVersionString").unwrap(),
            "9.9.9"
        );
        assert!(!work.path().join("mount").exists());
    }

    #[test]
    fn refuses_the_wrong_version_or_a_foreign_app_and_cleans_up() {
        let install = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let target = install.path().join(BUNDLE_NAME);
        let (_a, wrong_version) = make_dmg("9.9.8", BUNDLE_ID);
        let error = stage(&wrong_version, &target, "9.9.9", work.path()).unwrap_err();
        assert!(error.to_string().contains("9.9.8"), "{error}");
        assert!(!staging_path(&target).exists());
        let (_b, foreign) = make_dmg("9.9.9", "com.example.other");
        let error = stage(&foreign, &target, "9.9.9", work.path()).unwrap_err();
        assert!(error.to_string().contains("com.example.other"), "{error}");
        assert!(!staging_path(&target).exists());
    }

    #[test]
    fn finds_a_running_app_of_the_bundle_without_being_told_its_pid() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().canonicalize().unwrap().join(BUNDLE_NAME);
        let ui = bundle.join("Contents/MacOS/multibit-ui");
        std::fs::create_dir_all(ui.parent().unwrap()).unwrap();
        std::fs::copy("/bin/sleep", &ui).unwrap();
        let mut child = Command::new(&ui).arg("30").spawn().unwrap();
        let found = app_pids(&bundle);
        let other = tempfile::tempdir().unwrap();
        let none = app_pids(&other.path().join(BUNDLE_NAME));
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(found, [child.id()]);
        assert!(none.is_empty());
    }

    #[test]
    fn swap_replaces_the_app_and_launches_it() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join(BUNDLE_NAME);
        let staged = staging_path(&app);
        for (path, text) in [(&app, "old"), (&staged, "new")] {
            std::fs::create_dir_all(path).unwrap();
            std::fs::write(path.join("marker"), text).unwrap();
        }
        let launched = dir.path().join("launched");
        let launcher = dir.path().join("launcher.sh");
        std::fs::write(
            &launcher,
            format!("#!/bin/sh\necho \"$1\" > '{}'\n", launched.display()),
        )
        .unwrap();
        run("/bin/chmod", &["+x".as_ref(), launcher.as_os_str()]).unwrap();
        spawn_swap(launcher.to_str().unwrap(), &app, &staged, dir.path(), &[0]).unwrap();
        wait_for("the launch", || launched.exists());
        assert_eq!(marker(&app).as_deref(), Some("new"));
        assert!(!staged.exists() && !old_path(&app).exists());
    }

    #[test]
    fn swap_restores_the_old_app_when_the_new_one_cannot_be_moved() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join(BUNDLE_NAME);
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("marker"), "old").unwrap();
        let missing = staging_path(&app);
        let launched = dir.path().join("launched");
        let launcher = dir.path().join("launcher.sh");
        std::fs::write(
            &launcher,
            format!("#!/bin/sh\necho \"$1\" > '{}'\n", launched.display()),
        )
        .unwrap();
        run("/bin/chmod", &["+x".as_ref(), launcher.as_os_str()]).unwrap();
        spawn_swap(launcher.to_str().unwrap(), &app, &missing, dir.path(), &[0]).unwrap();
        wait_for("the launch", || launched.exists());
        assert_eq!(marker(&app).as_deref(), Some("old"));
        assert!(!old_path(&app).exists());
    }
}
