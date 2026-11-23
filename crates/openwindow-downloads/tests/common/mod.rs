//! A tiny Range-capable HTTP/1.1 test server and polling helpers.
#![allow(dead_code)] // each test binary uses a subset

use openwindow_downloads::{Config, Download, Manager, State, Tuning};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone)]
pub struct Req {
    pub path: String,
    pub range: Option<String>,
    pub headers: BTreeMap<String, String>,
}

impl Req {
    /// First byte of the requested range, if any.
    pub fn range_start(&self) -> Option<u64> {
        let r = self.range.as_deref()?.strip_prefix("bytes=")?;
        r.split('-').next()?.parse().ok()
    }
}

#[derive(Clone)]
pub struct ServerOpts {
    pub size: usize,
    /// `/slow.bin` writes `chunk` bytes then sleeps `delay_ms`.
    pub chunk: usize,
    pub delay_ms: u64,
}

pub struct Server {
    pub addr: SocketAddr,
    pub log: Arc<Mutex<Vec<Req>>>,
    /// Body bytes written to sockets.
    pub sent: Arc<AtomicU64>,
    pub size: usize,
}

impl Server {
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

    pub fn expected_sha(&self) -> String {
        hex(&Sha256::digest(body(0, self.size)))
    }
}

pub fn body(start: usize, end: usize) -> Vec<u8> {
    (start..end)
        .map(|i| ((i as u32).wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha_of(path: &Path) -> String {
    hex(&Sha256::digest(std::fs::read(path).unwrap()))
}

pub async fn start_server(opts: ServerOpts) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::new(AtomicU64::new(0));
    let (l, s, o) = (log.clone(), sent.clone(), opts.clone());
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let (l, s, o) = (l.clone(), s.clone(), o.clone());
            tokio::spawn(async move {
                let _ = serve(stream, l, s, o).await;
            });
        }
    });
    Server {
        addr,
        log,
        sent,
        size: opts.size,
    }
}

async fn read_head(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).await? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buf.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

async fn serve(
    mut stream: TcpStream,
    log: Arc<Mutex<Vec<Req>>>,
    sent: Arc<AtomicU64>,
    opts: ServerOpts,
) -> std::io::Result<()> {
    let head = read_head(&mut stream).await?;
    let mut lines = head.split("\r\n");
    let path = lines
        .next()
        .unwrap_or("")
        .split(' ')
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let range = headers.get("range").cloned();
    log.lock().unwrap().push(Req {
        path: path.clone(),
        range: range.clone(),
        headers: headers.clone(),
    });

    let size = opts.size;
    match path.as_str() {
        "/redir" => {
            stream
                .write_all(b"HTTP/1.1 302 Found\r\nLocation: /data.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
        }
        "/loop" => {
            stream
                .write_all(b"HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
        }
        "/to-file" => {
            stream
                .write_all(b"HTTP/1.1 302 Found\r\nLocation: file:///etc/passwd\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
        }
        "/missing" => {
            stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
        }
        "/norange.bin" => {
            let data = body(0, size);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n");
            stream.write_all(head.as_bytes()).await?;
            sent.fetch_add(size as u64, Ordering::Relaxed);
            stream.write_all(&data).await
        }
        "/data.bin" | "/slow.bin" | "/cd.bin" | "/changing.bin" => {
            let slow = path == "/slow.bin";
            let extra = if path == "/cd.bin" {
                "Content-Disposition: attachment; filename=\"../../evil.txt\"\r\n"
            } else {
                ""
            };
            let etag = "\"v1\"";
            let if_range_ok = headers.get("if-range").map_or(true, |v| v == etag);
            let parsed = range.as_deref().and_then(|r| r.strip_prefix("bytes=")).and_then(|r| {
                let (a, b) = r.split_once('-')?;
                let a: usize = a.parse().ok()?;
                let b: usize = if b.is_empty() { size - 1 } else { b.parse::<usize>().ok()?.min(size - 1) };
                Some((a, b))
            });
            let (status, start, end, content_range) = match parsed {
                Some((a, _)) if a >= size => {
                    let head = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    return stream.write_all(head.as_bytes()).await;
                }
                Some((a, b)) if if_range_ok => {
                    ("206 Partial Content", a, b + 1, format!("Content-Range: bytes {a}-{b}/{size}\r\n"))
                }
                _ => ("200 OK", 0, size, String::new()),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nAccept-Ranges: bytes\r\nETag: {etag}\r\n{extra}{content_range}Content-Length: {}\r\nConnection: close\r\n\r\n",
                end - start
            );
            stream.write_all(head.as_bytes()).await?;
            let step = if slow { opts.chunk } else { 64 * 1024 };
            let mut at = start;
            while at < end {
                let next = (at + step).min(end);
                stream.write_all(&body(at, next)).await?;
                sent.fetch_add((next - at) as u64, Ordering::Relaxed);
                at = next;
                if slow {
                    tokio::time::sleep(Duration::from_millis(opts.delay_ms)).await;
                }
            }
            Ok(())
        }
        _ => {
            stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
        }
    }
}

pub fn fast_tuning() -> Tuning {
    Tuning {
        tick: Duration::from_millis(50),
        retry_base: Duration::from_millis(20),
        max_retries: 2,
        min_segment: 64 * 1024,
        min_split: 32 * 1024,
        flush_bytes: 16 * 1024,
        connect_timeout: Duration::from_secs(5),
        read_timeout: Duration::from_secs(10),
        ..Tuning::default()
    }
}

pub fn config(root: &Path) -> Config {
    let mut cfg = Config::new(root.join("state"), root.join("downloads"));
    cfg.tuning = fast_tuning();
    cfg.torrent.enable_dht = false;
    cfg
}

pub fn open(root: &Path) -> Manager {
    Manager::open(config(root), tokio::runtime::Handle::current()).unwrap()
}

pub async fn wait_until(what: &str, secs: u64, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

pub async fn wait_state(manager: &Manager, id: &str, state: State, secs: u64) -> Download {
    wait_until(&format!("{state:?}"), secs, || {
        manager.get(id).is_ok_and(|d| d.state == state)
    })
    .await;
    manager.get(id).unwrap()
}
