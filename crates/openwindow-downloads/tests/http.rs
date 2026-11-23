mod common;

use common::*;
use openwindow_downloads::{AddRequest, Error, Manager, State};
use std::time::{Duration, Instant};

fn req(url: String, dir: &std::path::Path) -> AddRequest {
    AddRequest {
        url,
        dir: Some(dir.to_string_lossy().into_owned()),
        ..AddRequest::default()
    }
}

fn fast(size: usize) -> ServerOpts {
    ServerOpts {
        size,
        chunk: 64 * 1024,
        delay_ms: 0,
    }
}

fn slow(size: usize) -> ServerOpts {
    ServerOpts {
        size,
        chunk: 16 * 1024,
        delay_ms: 25,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn segmented_download_is_byte_identical() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(fast(3_000_001)).await;
    let manager = open(root.path());
    let added = manager
        .add(req(server.url("/data.bin"), &root.path().join("out")))
        .unwrap();
    assert_eq!(added.filename, "data.bin");
    let done = wait_state(&manager, &added.id, State::Completed, 30).await;
    assert_eq!(done.total, Some(3_000_001));
    assert_eq!(done.downloaded, 3_000_001);
    assert_eq!(
        sha_of(std::path::Path::new(&done.path)),
        server.expected_sha()
    );
    assert!(!root.path().join("out/data.bin.part").exists());
    // Several ranged connections were used.
    assert!(
        server
            .requests()
            .iter()
            .filter(|r| r.range.is_some())
            .count()
            > 2
    );
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_without_range_support_falls_back_to_one_stream() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(fast(700_000)).await;
    let manager = open(root.path());
    let added = manager
        .add(req(server.url("/norange.bin"), &root.path().join("out")))
        .unwrap();
    let done = wait_state(&manager, &added.id, State::Completed, 30).await;
    assert_eq!(done.downloaded, 700_000);
    assert_eq!(
        sha_of(std::path::Path::new(&done.path)),
        server.expected_sha()
    );
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_resume_does_not_redownload_finished_segments() {
    let root = tempfile::tempdir().unwrap();
    let size = 2_000_000;
    let server = start_server(slow(size)).await;
    let manager = open(root.path());
    let mut request = req(server.url("/slow.bin"), &root.path().join("out"));
    request.connections = Some(2);
    let id = manager.add(request).unwrap().id;
    wait_until("40% downloaded", 30, || {
        manager
            .get(&id)
            .is_ok_and(|d| d.downloaded > size as u64 * 4 / 10)
    })
    .await;
    assert_eq!(manager.pause(&id).unwrap().state, State::Paused);
    // Let the stopping task settle, then remember what had been transferred.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let at_pause = manager.get(&id).unwrap();
    assert_eq!(at_pause.state, State::Paused);
    assert_eq!(at_pause.speed, 0);
    assert!(at_pause.downloaded > 0 && (at_pause.downloaded as usize) < size);
    let sent_before = server.sent.load(std::sync::atomic::Ordering::Relaxed);
    let requests_before = server.requests().len();
    assert_eq!(manager.resume(&id).unwrap().state, State::Downloading);
    let done = wait_state(&manager, &id, State::Completed, 60).await;
    assert_eq!(
        sha_of(std::path::Path::new(&done.path)),
        server.expected_sha()
    );
    let sent_total = server.sent.load(std::sync::atomic::Ordering::Relaxed) as usize;
    // Only in-flight, unflushed bytes may be fetched twice: far less than the 40% already done.
    assert!(
        sent_total < size + size / 10,
        "sent {sent_total} for a {size} byte file"
    );
    let _ = sent_before;
    // No post-resume request starts at byte 0 (the probe and the first segment excepted: those
    // restart only when their own segment was not yet beyond zero).
    let later = &server.requests()[requests_before..];
    assert!(
        later.iter().filter(|r| r.range_start() == Some(0)).count() <= 1,
        "{later:?}"
    );
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queue_respects_max_active_and_drains() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(slow(600_000)).await;
    let manager = open(root.path());
    assert_eq!(manager.set_max_active(1).unwrap().max_active, 1);
    let out = root.path().join("out");
    let ids: Vec<String> = (0..3)
        .map(|_| manager.add(req(server.url("/slow.bin"), &out)).unwrap().id)
        .collect();
    let states = |m: &Manager| {
        ids.iter()
            .map(|id| m.get(id).unwrap().state)
            .collect::<Vec<_>>()
    };
    let first = states(&manager);
    assert_eq!(
        first.iter().filter(|s| **s == State::Downloading).count(),
        1,
        "{first:?}"
    );
    assert_eq!(
        first.iter().filter(|s| **s == State::Queued).count(),
        2,
        "{first:?}"
    );
    // At no point do more than max_active run.
    let deadline = Instant::now() + Duration::from_secs(60);
    while states(&manager).iter().any(|s| *s != State::Completed) {
        let now = states(&manager);
        assert!(
            now.iter().filter(|s| **s == State::Downloading).count() <= 1,
            "{now:?}"
        );
        assert!(Instant::now() < deadline, "queue did not drain: {now:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Same URL three times: three distinct, collision-free files.
    let mut names: Vec<String> = ids
        .iter()
        .map(|id| manager.get(id).unwrap().filename)
        .collect();
    names.sort();
    assert_eq!(names, ["slow (1).bin", "slow (2).bin", "slow.bin"]);
    for name in &names {
        assert_eq!(sha_of(&out.join(name)), server.expected_sha());
    }
    // Raising the limit starts queued work immediately.
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn raising_max_active_starts_queued_downloads() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(slow(2_000_000)).await;
    let manager = open(root.path());
    manager.set_max_active(1).unwrap();
    let out = root.path().join("out");
    let a = manager.add(req(server.url("/slow.bin"), &out)).unwrap().id;
    let b = manager.add(req(server.url("/slow.bin"), &out)).unwrap().id;
    assert_eq!(manager.get(&b).unwrap().state, State::Queued);
    manager.set_max_active(2).unwrap();
    assert_eq!(manager.get(&b).unwrap().state, State::Downloading);
    manager.cancel(&a).unwrap();
    manager.cancel(&b).unwrap();
    assert!(manager.set_max_active(0).is_err());
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn speed_limit_throttles_the_transfer() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(fast(500_000)).await;
    let manager = open(root.path());
    assert_eq!(
        manager.set_limit(Some(250_000)).unwrap().limit,
        Some(250_000)
    );
    let start = Instant::now();
    let mut request = req(server.url("/data.bin"), &root.path().join("out"));
    request.connections = Some(2);
    let id = manager.add(request).unwrap().id;
    let done = wait_state(&manager, &id, State::Completed, 60).await;
    let elapsed = start.elapsed();
    // 500 kB at 250 kB/s with a small burst: about 1.75 s. Loose bounds on both sides.
    assert!(elapsed >= Duration::from_millis(1300), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(15), "{elapsed:?}");
    assert_eq!(
        sha_of(std::path::Path::new(&done.path)),
        server.expected_sha()
    );
    assert_eq!(manager.set_limit(None).unwrap().limit, None);
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn paused_download_survives_a_restart_and_resumes() {
    let root = tempfile::tempdir().unwrap();
    let size = 1_500_000;
    let server = start_server(slow(size)).await;
    let id = {
        let manager = open(root.path());
        let id = manager
            .add(req(server.url("/slow.bin"), &root.path().join("out")))
            .unwrap()
            .id;
        wait_until("some progress", 30, || {
            manager.get(&id).is_ok_and(|d| d.downloaded > 200_000)
        })
        .await;
        manager.pause(&id).unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        manager.shutdown().await;
        id
    };
    let manager = open(root.path());
    let reloaded = manager.get(&id).unwrap();
    assert_eq!(reloaded.state, State::Paused);
    assert!(reloaded.downloaded > 0);
    manager.set_limit(Some(5_000_000)).unwrap();
    manager.resume(&id).unwrap();
    let done = wait_state(&manager, &id, State::Completed, 60).await;
    assert_eq!(
        sha_of(std::path::Path::new(&done.path)),
        server.expected_sha()
    );
    assert!((server.sent.load(std::sync::atomic::Ordering::Relaxed) as usize) < size + size / 8);
    manager.shutdown().await;
    // Settings persist too.
    let manager = open(root.path());
    assert_eq!(manager.settings().limit, Some(5_000_000));
    assert_eq!(manager.get(&id).unwrap().state, State::Completed);
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn interrupted_download_restarts_automatically_after_reopen() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(slow(1_200_000)).await;
    let id = {
        let manager = open(root.path());
        let id = manager
            .add(req(server.url("/slow.bin"), &root.path().join("out")))
            .unwrap()
            .id;
        wait_until("some progress", 30, || {
            manager.get(&id).is_ok_and(|d| d.downloaded > 100_000)
        })
        .await;
        manager.shutdown().await; // like a daemon stop mid-transfer
        id
    };
    let manager = open(root.path());
    let done = wait_state(&manager, &id, State::Completed, 60).await;
    assert_eq!(
        sha_of(std::path::Path::new(&done.path)),
        server.expected_sha()
    );
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancel_discards_partial_data_and_remove_deletes_on_request() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(slow(2_000_000)).await;
    let manager = open(root.path());
    let out = root.path().join("out");
    let id = manager.add(req(server.url("/slow.bin"), &out)).unwrap().id;
    wait_until("some progress", 30, || {
        manager.get(&id).is_ok_and(|d| d.downloaded > 50_000)
    })
    .await;
    let cancelled = manager.cancel(&id).unwrap();
    assert_eq!(cancelled.state, State::Failed);
    assert_eq!(cancelled.error.as_deref(), Some("cancelled"));
    wait_until("part file removed", 10, || {
        !out.join("slow.bin.part").exists()
    })
    .await;
    assert_eq!(manager.get(&id).unwrap().downloaded, 0);
    assert!(manager.pause(&id).is_err());
    // A cancelled download can be started again.
    manager.set_limit(None).unwrap();
    manager.resume(&id).unwrap();
    wait_until("restart", 10, || {
        manager
            .get(&id)
            .is_ok_and(|d| d.state == State::Downloading)
    })
    .await;
    manager.cancel(&id).unwrap();
    wait_until("idle", 10, || !out.join("slow.bin.part").exists()).await;

    // Completed file: remove keeps it unless asked.
    let fast_server = start_server(fast(100_000)).await;
    let a = manager
        .add(req(fast_server.url("/data.bin"), &out))
        .unwrap()
        .id;
    let a_path =
        std::path::PathBuf::from(wait_state(&manager, &a, State::Completed, 30).await.path);
    assert!(manager.cancel(&a).is_err());
    manager.remove(&a, false).unwrap();
    assert!(a_path.exists());
    assert!(matches!(manager.get(&a), Err(Error::NotFound(_))));
    let b = manager
        .add(req(fast_server.url("/data.bin"), &out))
        .unwrap()
        .id;
    let b_path =
        std::path::PathBuf::from(wait_state(&manager, &b, State::Completed, 30).await.path);
    manager.remove(&b, true).unwrap();
    assert!(!b_path.exists());
    // Removing a running download discards its partial data and forgets it.
    let c = manager.add(req(server.url("/slow.bin"), &out)).unwrap().id;
    wait_until("progress", 30, || {
        manager.get(&c).is_ok_and(|d| d.downloaded > 50_000)
    })
    .await;
    manager.remove(&c, false).unwrap();
    assert!(manager.get(&c).is_err());
    wait_until("part removed", 10, || !out.join("slow.bin.part").exists()).await;
    assert!(manager.list().iter().all(|d| d.id != c));
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn filenames_are_sanitised_and_traversal_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(fast(50_000)).await;
    let manager = open(root.path());
    let out = root.path().join("out");

    // Content-Disposition cannot escape the target directory.
    let id = manager.add(req(server.url("/cd.bin"), &out)).unwrap().id;
    let done = wait_state(&manager, &id, State::Completed, 30).await;
    assert_eq!(done.filename, "evil.txt");
    assert_eq!(std::path::Path::new(&done.path), out.join("evil.txt"));
    assert!(!root.path().join("evil.txt").exists());

    // Caller-chosen names must be plain.
    for bad in ["../x", "a/b", "a\\b", "..", "", "   "] {
        let mut r = req(server.url("/data.bin"), &out);
        r.filename = Some(bad.to_string());
        assert!(
            matches!(manager.add(r), Err(Error::InvalidRequest(_))),
            "{bad:?}"
        );
    }
    // Reserved/illegal characters are made safe, not rejected.
    let mut r = req(server.url("/data.bin"), &out);
    r.filename = Some("CON.txt".to_string());
    let id = manager.add(r).unwrap().id;
    let done = wait_state(&manager, &id, State::Completed, 30).await;
    assert_ne!(done.filename.to_ascii_uppercase(), "CON.TXT");
    assert_eq!(
        std::path::Path::new(&done.path).parent(),
        Some(out.as_path())
    );

    // Directories must be absolute and free of `..`.
    let mut r = req(server.url("/data.bin"), &out);
    r.dir = Some("relative/dir".into());
    assert!(matches!(manager.add(r), Err(Error::InvalidRequest(_))));
    let mut r = req(server.url("/data.bin"), &out);
    r.dir = Some(format!("{}/../escape", out.display()));
    assert!(matches!(manager.add(r), Err(Error::InvalidRequest(_))));
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redirects_are_followed_but_unsafe_ones_fail() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(fast(80_000)).await;
    let manager = open(root.path());
    let out = root.path().join("out");

    let ok = manager.add(req(server.url("/redir"), &out)).unwrap().id;
    let done = wait_state(&manager, &ok, State::Completed, 30).await;
    assert_eq!(done.filename, "data.bin"); // named after the final URL
    assert_eq!(
        sha_of(std::path::Path::new(&done.path)),
        server.expected_sha()
    );

    let looping = manager.add(req(server.url("/loop"), &out)).unwrap().id;
    let failed = wait_state(&manager, &looping, State::Failed, 30).await;
    assert!(
        failed.error.unwrap().contains("redirect"),
        "loop must be reported"
    );

    let to_file = manager.add(req(server.url("/to-file"), &out)).unwrap().id;
    let failed = wait_state(&manager, &to_file, State::Failed, 30).await;
    let msg = failed.error.unwrap();
    // reqwest either hands the policy the file: URL or declines to follow it at all.
    assert!(
        msg.contains("unsupported scheme") || msg.contains("302"),
        "{msg}"
    );
    assert!(!root.path().join("out/passwd").exists());

    let missing = manager.add(req(server.url("/missing"), &out)).unwrap().id;
    let failed = wait_state(&manager, &missing, State::Failed, 30).await;
    assert!(failed.error.unwrap().contains("404"));
    // A failed download can be retried (and fails again the same way).
    manager.resume(&missing).unwrap();
    wait_state(&manager, &missing, State::Failed, 30).await;
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unsupported_schemes_and_bad_requests_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let manager = open(root.path());
    for url in [
        "file:///etc/passwd",
        "ftp://example.com/a",
        "javascript:alert(1)",
        "data:text/plain,hi",
    ] {
        let err = manager.add(req(url.into(), root.path())).unwrap_err();
        assert!(matches!(err, Error::UnsupportedScheme(_)), "{url}: {err}");
    }
    for url in [
        "",
        "   ",
        "not a url",
        "relative/path.torrent",
        "magnet:?dn=no-hash",
    ] {
        assert!(
            matches!(
                manager.add(req(url.into(), root.path())),
                Err(Error::InvalidRequest(_))
            ),
            "{url:?}"
        );
    }
    let mut r = req("http://127.0.0.1:1/x".into(), root.path());
    r.connections = Some(0);
    assert!(manager.add(r).is_err());
    let mut r = req("http://127.0.0.1:1/x".into(), root.path());
    r.headers = Some([("Range".to_string(), "bytes=0-1".to_string())].into());
    assert!(manager.add(r).is_err());
    assert!(manager.list().is_empty());
    assert!(matches!(manager.get("missing"), Err(Error::NotFound(_))));
    assert!(matches!(manager.pause("missing"), Err(Error::NotFound(_))));
    assert!(matches!(
        manager.remove("missing", false),
        Err(Error::NotFound(_))
    ));
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn custom_headers_are_sent() {
    let root = tempfile::tempdir().unwrap();
    let server = start_server(fast(10_000)).await;
    let manager = open(root.path());
    let mut r = req(server.url("/data.bin"), &root.path().join("out"));
    r.headers = Some([("X-Token".to_string(), "abc".to_string())].into());
    let id = manager.add(r).unwrap().id;
    wait_state(&manager, &id, State::Completed, 30).await;
    assert!(server
        .requests()
        .iter()
        .all(|q| q.headers.get("x-token").map(String::as_str) == Some("abc")));
    manager.shutdown().await;
}
