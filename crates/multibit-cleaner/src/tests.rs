use super::*;
use std::fs;
use std::time::{Duration, SystemTime};

fn linux_home(root: &Path) -> Locations {
    let home = root.join("home");
    Locations {
        os: Os::Linux,
        cache: home.join(".cache"),
        data: home.join(".local/share"),
        local: home.join(".cache"),
        temp: root.join("tmp"),
        home,
    }
}

fn write(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![7u8; bytes]).unwrap();
}

fn age(path: &Path, days: u64) {
    let when = SystemTime::now() - Duration::from_secs(days * 86_400);
    fs::File::open(path).unwrap().set_modified(when).unwrap();
}

fn ids(items: &[Item]) -> Vec<&str> {
    items.iter().map(|i| i.id.as_str()).collect()
}

#[test]
fn nested_cache_targets_are_not_double_counted() {
    let dir = tempfile::tempdir().unwrap();
    let loc = linux_home(dir.path());
    write(&loc.cache.join("someapp/blob"), 10_000);
    write(&loc.cache.join("pip/wheel"), 20_000);

    let items = scan_in(&loc, &Options::default());
    let user = items.iter().find(|i| i.id == "user-cache").unwrap();
    let pip = items.iter().find(|i| i.id == "pip-cache").unwrap();
    assert_eq!(user.files, 1);
    assert_eq!(pip.files, 1);

    let report = run_in(
        &loc,
        &Options::default(),
        &["user-cache".into()],
        false,
        None,
    );
    assert_eq!(report.unknown, Vec::<String>::new());
    assert!(!loc.cache.join("someapp").exists());
    assert!(
        loc.cache.join("pip/wheel").exists(),
        "pip cache is its own item"
    );
    assert!(loc.cache.exists(), "the cache root itself stays");
}

#[test]
fn dry_run_removes_nothing_and_reports_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let loc = linux_home(dir.path());
    write(&loc.data.join("Trash/files/old.txt"), 50_000);

    let report = run_in(&loc, &Options::default(), &["trash".into()], true, None);
    assert!(report.dry_run && report.freed_bytes >= 50_000);
    assert!(loc.data.join("Trash/files/old.txt").exists());
}

#[test]
fn run_resolves_ids_from_a_fresh_scan_only() {
    let dir = tempfile::tempdir().unwrap();
    let loc = linux_home(dir.path());
    let victim = dir.path().join("victim");
    write(&victim.join("keep.txt"), 100);

    let bogus = vec![
        victim.display().to_string(),
        format!("project:{}", victim.display()),
        format!("installer:{}", victim.display()),
    ];
    let report = run_in(&loc, &Options::default(), &bogus, false, None);
    assert_eq!(report.unknown, bogus);
    assert!(victim.join("keep.txt").exists());
}

#[cfg(unix)]
#[test]
fn symlinks_are_never_followed() {
    let dir = tempfile::tempdir().unwrap();
    let loc = linux_home(dir.path());
    let outside = dir.path().join("outside");
    write(&outside.join("precious"), 1000);
    write(&loc.cache.join("app/file"), 1000);
    std::os::unix::fs::symlink(&outside, loc.cache.join("app/link")).unwrap();

    run_in(
        &loc,
        &Options::default(),
        &["user-cache".into()],
        false,
        None,
    );
    assert!(outside.join("precious").exists());
    assert!(!loc.cache.join("app").exists());
}

#[cfg(unix)]
#[test]
fn a_symlinked_cache_root_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let loc = linux_home(dir.path());
    let elsewhere = dir.path().join("elsewhere");
    write(&elsewhere.join("data"), 1000);
    fs::create_dir_all(&loc.home).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &loc.cache).unwrap();

    assert!(!ids(&scan_in(&loc, &Options::default())).contains(&"user-cache"));
}

#[test]
fn projects_need_a_marker_and_age() {
    let dir = tempfile::tempdir().unwrap();
    let loc = linux_home(dir.path());
    let projects = loc.home.join("code");
    // Real Rust project, old build output.
    write(&projects.join("app/Cargo.toml"), 10);
    write(&projects.join("app/target/debug/bin"), 5000);
    age(&projects.join("app/target"), 30);
    // `target` with no Cargo.toml next to it.
    write(&projects.join("notes/target/keep"), 5000);
    age(&projects.join("notes/target"), 30);
    // Fresh node_modules is skipped by the 7 day rule.
    write(&projects.join("web/package.json"), 10);
    write(&projects.join("web/node_modules/x/index.js"), 5000);

    let options = Options {
        groups: vec![Group::Project],
        ..Options::default()
    };
    let items = scan_in(&loc, &options);
    assert_eq!(items.len(), 1, "{:?}", ids(&items));
    assert_eq!(items[0].label, "app/target");

    let id = items[0].id.clone();
    let report = run_in(&loc, &options, &[id], false, None);
    assert!(report.freed_bytes >= 5000);
    assert!(!projects.join("app/target").exists());
    assert!(projects.join("app/Cargo.toml").exists());
    assert!(projects.join("notes/target/keep").exists());
}

#[test]
fn installers_match_only_this_os_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let loc = linux_home(dir.path());
    write(&loc.home.join("Downloads/tool.AppImage"), 1000);
    write(&loc.home.join("Downloads/pkg.deb"), 1000);
    write(&loc.home.join("Downloads/setup.exe"), 1000);
    write(&loc.home.join("Downloads/notes.txt"), 1000);

    let options = Options {
        groups: vec![Group::Installer],
        ..Options::default()
    };
    let items = scan_in(&loc, &options);
    let mut labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["pkg.deb", "tool.AppImage"]);
}

#[test]
fn run_writes_one_log_line_per_item() {
    let dir = tempfile::tempdir().unwrap();
    let loc = linux_home(dir.path());
    write(&loc.data.join("Trash/files/a"), 4096);
    let log = dir.path().join("logs/cleaner.log");

    run_in(
        &loc,
        &Options::default(),
        &["trash".into()],
        false,
        Some(&log),
    );
    let text = fs::read_to_string(&log).unwrap();
    let fields: Vec<_> = text.trim().split('\t').collect();
    assert_eq!(fields[1], "trash");
    assert_eq!(fields.len(), 4);
}

#[test]
fn analyze_ranks_children_and_largest_files() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("big/a.bin"), 200_000);
    write(&dir.path().join("big/deep/b.bin"), 100_000);
    write(&dir.path().join("small.txt"), 10);

    let result = analyze(dir.path(), 10).unwrap();
    assert_eq!(result.entries[0].name, "big");
    assert!(result.entries[0].is_dir);
    assert!(result.entries[0].bytes >= 300_000);
    assert_eq!(result.files, 3);
    assert!(result.largest_files[0].path.ends_with("a.bin"));
    assert!(!result.truncated);

    let limited = analyze(dir.path(), 1).unwrap();
    assert_eq!(limited.entries.len(), 1);
    assert_eq!(limited.total_bytes, result.total_bytes);
}

#[cfg(unix)]
#[test]
fn analyze_accepts_a_symlink_to_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    write(&real.join("a.bin"), 4096);
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let result = analyze(&link, 5).unwrap();
    assert_eq!(result.files, 1);
    assert_eq!(result.entries[0].name, "a.bin");
}

#[test]
fn analyze_rejects_files() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("f"), 1);
    assert!(matches!(
        analyze(&dir.path().join("f"), 5),
        Err(CleanError::NotADirectory(_))
    ));
}
