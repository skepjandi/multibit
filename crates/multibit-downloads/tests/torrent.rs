mod common;

use common::*;
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{create_torrent, CreateTorrentOptions};
use multibit_downloads::{AddRequest, Error, Kind, State};
use std::time::Duration;

async fn make_torrent(dir: &std::path::Path) -> (std::path::PathBuf, Vec<u8>) {
    let content = body(0, 300_000);
    let file = dir.join("payload.bin");
    std::fs::write(&file, &content).unwrap();
    let created = create_torrent(
        &file,
        CreateTorrentOptions {
            piece_length: Some(32 * 1024),
            ..Default::default()
        },
        &BlockingSpawner::new(1),
    )
    .await
    .unwrap();
    let bytes = created.as_bytes().unwrap().to_vec();
    let path = dir.join("payload.torrent");
    std::fs::write(&path, &bytes).unwrap();
    (path, content)
}

fn torrent_req(path: &std::path::Path, dir: &std::path::Path) -> AddRequest {
    AddRequest {
        url: path.to_string_lossy().into_owned(),
        dir: Some(dir.to_string_lossy().into_owned()),
        ..AddRequest::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn torrent_file_is_parsed_verified_and_seeded() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let (torrent, content) = make_torrent(&data).await;
    let manager = open(root.path());
    let added = manager.add(torrent_req(&torrent, &data)).unwrap();
    assert_eq!(added.kind, Kind::Torrent);
    assert_eq!(added.filename, "payload.bin");
    assert_eq!(added.total, Some(content.len() as u64));
    let files = added.files.clone().unwrap();
    assert_eq!((files.len(), files[0].size), (1, content.len() as u64));
    // The data is already in place, so the engine verifies it and goes straight to seeding.
    let seeding = wait_state(&manager, &added.id, State::Seeding, 60).await;
    assert_eq!(seeding.downloaded, content.len() as u64);
    assert_eq!(std::fs::read(&seeding.path).unwrap(), content);
    // Pausing a seed stops it; resuming seeds again.
    assert_eq!(manager.pause(&added.id).unwrap().state, State::Completed);
    wait_until("seed stopped", 10, || {
        manager
            .get(&added.id)
            .is_ok_and(|d| d.state == State::Completed)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    manager.resume(&added.id).unwrap();
    wait_state(&manager, &added.id, State::Seeding, 60).await;
    // Remove without delete_file keeps the data.
    manager.remove(&added.id, false).unwrap();
    wait_until("removed", 10, || manager.list().is_empty()).await;
    assert!(data.join("payload.bin").exists());
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn invalid_torrent_inputs_are_typed_errors() {
    let root = tempfile::tempdir().unwrap();
    let manager = open(root.path());
    let bogus = root.path().join("bogus.torrent");
    std::fs::write(&bogus, b"definitely not bencode").unwrap();
    assert!(matches!(
        manager.add(torrent_req(&bogus, root.path())),
        Err(Error::Torrent(_))
    ));
    let absent = root.path().join("absent.torrent");
    assert!(manager.add(torrent_req(&absent, root.path())).is_err());
    let mut r = torrent_req(&bogus, root.path());
    r.filename = Some("x".into());
    assert!(manager.add(r).is_err());
    let mut r = AddRequest {
        url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x".into(),
        ..AddRequest::default()
    };
    r.peers = Some(vec!["not-a-peer".into()]);
    assert!(matches!(manager.add(r), Err(Error::InvalidRequest(_))));
    assert!(manager.list().is_empty());
    manager.shutdown().await;
}

const MAGNET: &str =
    "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Example%20Name";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn magnet_with_no_way_to_find_peers_fails_with_a_clear_error() {
    let root = tempfile::tempdir().unwrap();
    let manager = open(root.path()); // DHT disabled in tests
    let added = manager
        .add(AddRequest {
            url: MAGNET.into(),
            ..AddRequest::default()
        })
        .unwrap();
    assert_eq!(added.kind, Kind::Torrent);
    assert_eq!(added.filename, "Example Name");
    let failed = wait_state(&manager, &added.id, State::Failed, 30).await;
    assert!(failed
        .error
        .unwrap()
        .contains("no known way to resolve peers"));
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn magnet_whose_only_peer_is_unreachable_fails_and_can_be_retried() {
    let root = tempfile::tempdir().unwrap();
    let manager = open(root.path());
    let added = manager
        .add(AddRequest {
            url: MAGNET.into(),
            peers: Some(vec!["127.0.0.1:9".into()]),
            ..AddRequest::default()
        })
        .unwrap();
    let failed = wait_state(&manager, &added.id, State::Failed, 30).await;
    let error = failed.error.unwrap();
    assert!(error.contains("cannot resolve the magnet link"), "{error}");
    // A failed magnet can be retried and cancelled like any other download.
    manager.resume(&added.id).unwrap();
    let cancelled = manager.cancel(&added.id).unwrap();
    assert_eq!(cancelled.error.as_deref(), Some("cancelled"));
    wait_until("task ended", 15, || {
        manager
            .get(&added.id)
            .is_ok_and(|d| d.connections == 0 && d.state == State::Failed)
    })
    .await;
    manager.shutdown().await;
}
