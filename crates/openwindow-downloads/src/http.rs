//! Segmented, resumable HTTP(S) download engine.
//!
//! A download is a list of byte-range segments over a pre-sized `.part` file. Workers claim an
//! idle segment or, when none is left, split the largest running one in half (work stealing), so
//! all connections stay busy until the last byte. Bytes are written with positional writes, and
//! `committed` per segment only advances once the data is on its way to disk, which makes the
//! persisted segment map a safe resume point after a pause, crash or daemon restart.

use crate::filename;
use crate::manager::{Inner, Live, Outcome, Seg, Tuning};
use crate::model::{HttpResume, Segment};
use futures_util::StreamExt;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT_ENCODING, CONTENT_DISPOSITION, CONTENT_RANGE, ETAG,
    IF_RANGE, LAST_MODIFIED, RANGE,
};
use reqwest::{redirect, Client, Response, StatusCode};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use url::Url;

#[derive(Debug, thiserror::Error)]
pub(crate) enum HttpError {
    #[error("{0}")]
    Fatal(String),
    #[error("{0}")]
    Transient(String),
    #[error("the remote file changed during the download: {0}")]
    Changed(String),
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
}

const FORBIDDEN_HEADERS: &[&str] = &[
    "range",
    "if-range",
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "accept-encoding",
];

pub(crate) fn build_client(tuning: &Tuning) -> Result<Client, reqwest::Error> {
    let max_redirects = tuning.max_redirects;
    let policy = redirect::Policy::custom(move |attempt| {
        match redirect_verdict(attempt.previous(), attempt.url(), max_redirects) {
            Ok(()) => attempt.follow(),
            Err(reason) => attempt.error(reason),
        }
    });
    Client::builder()
        .user_agent(concat!("openwindow/", env!("CARGO_PKG_VERSION")))
        .redirect(policy)
        .connect_timeout(tuning.connect_timeout)
        .read_timeout(tuning.read_timeout)
        .build()
}

/// Whether a redirect from the last of `previous` to `next` may be followed.
fn redirect_verdict(previous: &[Url], next: &Url, max_redirects: usize) -> Result<(), String> {
    if previous.len() >= max_redirects {
        return Err(format!("too many redirects (more than {max_redirects})"));
    }
    if !matches!(next.scheme(), "http" | "https") {
        return Err(format!(
            "redirect to unsupported scheme `{}`",
            next.scheme()
        ));
    }
    if next.scheme() == "http" && previous.last().is_some_and(|p| p.scheme() == "https") {
        return Err("refusing redirect from https to http".into());
    }
    Ok(())
}

/// Parse and validate a user-supplied URL: http(s) only.
pub(crate) fn parse_http_url(raw: &str) -> Result<Url, crate::Error> {
    let url = Url::parse(raw.trim())
        .map_err(|e| crate::Error::InvalidRequest(format!("invalid URL: {e}")))?;
    match url.scheme() {
        "http" | "https" if url.host_str().is_some() => Ok(url),
        "http" | "https" => Err(crate::Error::InvalidRequest("URL has no host".into())),
        other => Err(crate::Error::UnsupportedScheme(other.to_string())),
    }
}

pub(crate) fn build_headers(raw: &BTreeMap<String, String>) -> Result<HeaderMap, crate::Error> {
    let mut map = HeaderMap::new();
    for (name, value) in raw {
        let bad =
            |what: &str| crate::Error::InvalidRequest(format!("invalid header `{name}`: {what}"));
        if FORBIDDEN_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
            return Err(bad("managed by the download engine"));
        }
        let header_name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| bad("bad name"))?;
        let header_value = HeaderValue::from_str(value).map_err(|_| bad("bad value"))?;
        map.insert(header_name, header_value);
    }
    Ok(map)
}

fn chain(err: &dyn std::error::Error) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(inner) = source {
        text.push_str(": ");
        text.push_str(&inner.to_string());
        source = inner.source();
    }
    text
}

fn classify(err: &reqwest::Error) -> HttpError {
    let text = chain(err);
    if err.is_builder()
        || err.is_redirect()
        || err.is_request() && !err.is_connect() && !err.is_timeout()
    {
        HttpError::Fatal(text)
    } else {
        HttpError::Transient(text)
    }
}

fn status_error(status: StatusCode) -> HttpError {
    let text = format!("HTTP {status}");
    if status == StatusCode::REQUEST_TIMEOUT
        || status == StatusCode::TOO_MANY_REQUESTS
        || status.is_server_error()
    {
        HttpError::Transient(text)
    } else {
        HttpError::Fatal(text)
    }
}

fn header_string(response: &Response, name: HeaderName) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

pub(crate) struct Probe {
    pub total: Option<u64>,
    pub ranged: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub filename: Option<String>,
    pub response: Option<Response>,
}

/// `bytes 0-0/1234` -> `(0, Some(1234))`; `bytes */0` -> `(0, Some(0))` style handled by caller.
type ContentRange = (Option<(u64, u64)>, Option<u64>);

fn parse_content_range(value: &str) -> Option<ContentRange> {
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let total = total.trim().parse::<u64>().ok();
    let range = if range.trim() == "*" {
        None
    } else {
        let (a, b) = range.split_once('-')?;
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    };
    Some((range, total))
}

/// Learn size, range support, validators and filename with a one-byte ranged GET.
pub(crate) async fn probe(
    client: &Client,
    url: &Url,
    headers: &HeaderMap,
) -> Result<Probe, HttpError> {
    let response = client
        .get(url.clone())
        .headers(headers.clone())
        .header(RANGE, "bytes=0-0")
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|e| classify(&e))?;
    let status = response.status();
    let mut probe = Probe {
        total: None,
        ranged: false,
        etag: header_string(&response, ETAG),
        last_modified: header_string(&response, LAST_MODIFIED),
        filename: header_string(&response, CONTENT_DISPOSITION)
            .as_deref()
            .and_then(filename::from_content_disposition)
            .or_else(|| filename::from_url(response.url())),
        response: None,
    };
    let content_range = header_string(&response, CONTENT_RANGE)
        .as_deref()
        .and_then(parse_content_range);
    match status {
        StatusCode::PARTIAL_CONTENT => {
            probe.total = content_range.and_then(|(_, total)| total);
            probe.ranged = probe.total.is_some();
            if !probe.ranged {
                return Err(HttpError::Transient(
                    "server sent 206 without a total length".into(),
                ));
            }
        }
        StatusCode::RANGE_NOT_SATISFIABLE => {
            // Only an empty file cannot satisfy bytes=0-0.
            probe.total = content_range.and_then(|(_, total)| total).or(Some(0));
            probe.ranged = true;
        }
        StatusCode::OK => {
            probe.total = response.content_length();
            probe.response = Some(response);
        }
        other => return Err(status_error(other)),
    }
    Ok(probe)
}

async fn sleep_or_cancel(duration: Duration, cancel: &CancellationToken) -> bool {
    tokio::select! {
        () = cancel.cancelled() => false,
        () = tokio::time::sleep(duration) => true,
    }
}

fn backoff(tuning: &Tuning, failures: u32) -> Duration {
    tuning
        .retry_base
        .saturating_mul(1u32 << failures.saturating_sub(1).min(5))
        .min(Duration::from_secs(10))
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, buf, offset)
}

#[cfg(windows)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut done = 0usize;
    while done < buf.len() {
        let n = file.seek_write(&buf[done..], offset + done as u64)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        done += n;
    }
    Ok(())
}

struct ConnectionGuard<'a>(&'a Live);

impl<'a> ConnectionGuard<'a> {
    fn new(live: &'a Live) -> Self {
        live.connections.fetch_add(1, Ordering::Relaxed);
        Self(live)
    }
}

impl Drop for ConnectionGuard<'_> {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Ctx {
    client: Client,
    url: Url,
    headers: HeaderMap,
    inner: Arc<Inner>,
    file: Arc<File>,
    live: Arc<Live>,
    cancel: CancellationToken,
    ranged: bool,
    /// Strong ETag or Last-Modified, sent as `If-Range` so a changed file yields a full 200.
    validator: Option<HeaderValue>,
    total: Option<u64>,
    first_response: Mutex<Option<Response>>,
}

impl Ctx {
    fn tuning(&self) -> &Tuning {
        &self.inner.cfg.tuning
    }

    fn segs(&self) -> std::sync::MutexGuard<'_, Vec<Seg>> {
        self.live
            .segments
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Take an idle segment, or split the largest running one.
    fn claim(&self) -> Option<usize> {
        let mut segs = self.segs();
        if let Some(i) = segs.iter().position(|s| !s.active && s.committed < s.end) {
            segs[i].active = true;
            return Some(i);
        }
        if !self.ranged {
            return None;
        }
        let min_split = self.tuning().min_split;
        let (victim, remaining) = segs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.active && s.end != u64::MAX)
            .map(|(i, s)| (i, s.end - s.pos))
            .max_by_key(|&(_, remaining)| remaining)?;
        if remaining < min_split.saturating_mul(2) {
            return None;
        }
        let mid = segs[victim].pos + remaining / 2;
        let end = segs[victim].end;
        segs[victim].end = mid;
        segs.push(Seg {
            start: mid,
            end,
            pos: mid,
            committed: mid,
            active: true,
        });
        Some(segs.len() - 1)
    }

    fn release(&self, idx: usize) {
        self.segs()[idx].active = false;
    }

    fn committed(&self, idx: usize) -> u64 {
        self.segs()[idx].committed
    }

    async fn worker(self: Arc<Self>) -> Result<(), HttpError> {
        while !self.cancel.is_cancelled() {
            let Some(idx) = self.claim() else {
                return Ok(());
            };
            let result = self.run_segment(idx).await;
            self.release(idx);
            result?;
        }
        Ok(())
    }

    async fn run_segment(&self, idx: usize) -> Result<(), HttpError> {
        let mut failures = 0u32;
        loop {
            if self.cancel.is_cancelled() {
                return Ok(());
            }
            let before = self.committed(idx);
            match self.attempt(idx).await {
                Err(HttpError::Transient(msg)) => {
                    if self.committed(idx) > before {
                        failures = 0;
                    }
                    failures += 1;
                    if failures > self.tuning().max_retries {
                        return Err(HttpError::Transient(format!(
                            "{msg} (gave up after {} retries)",
                            self.tuning().max_retries
                        )));
                    }
                    if !sleep_or_cancel(backoff(self.tuning(), failures), &self.cancel).await {
                        return Ok(());
                    }
                }
                other => return other,
            }
        }
    }

    /// Write `buf` at `*buf_start` and mark it committed.
    async fn flush(
        &self,
        idx: usize,
        buf: &mut Vec<u8>,
        buf_start: &mut u64,
    ) -> Result<(), HttpError> {
        if buf.is_empty() {
            return Ok(());
        }
        let data = std::mem::take(buf);
        let (file, offset) = (self.file.clone(), *buf_start);
        let len = data.len() as u64;
        let data =
            tokio::task::spawn_blocking(move || write_at(&file, &data, offset).map(|()| data))
                .await
                .map_err(|e| HttpError::Io(io::Error::other(e)))??;
        *buf_start += len;
        self.segs()[idx].committed = *buf_start;
        *buf = data;
        buf.clear();
        Ok(())
    }

    fn request(&self, pos: u64, end: u64) -> reqwest::RequestBuilder {
        let mut request = self
            .client
            .get(self.url.clone())
            .headers(self.headers.clone())
            .header(ACCEPT_ENCODING, "identity");
        if self.ranged {
            let range = if end == u64::MAX {
                format!("bytes={pos}-")
            } else {
                format!("bytes={pos}-{}", end - 1)
            };
            request = request.header(RANGE, range);
            if let Some(validator) = &self.validator {
                request = request.header(IF_RANGE, validator.clone());
            }
        }
        request
    }

    /// One connection's worth of work on segment `idx`. Flushes what it received on every exit.
    async fn attempt(&self, idx: usize) -> Result<(), HttpError> {
        let (pos, end) = {
            let mut segs = self.segs();
            let seg = &mut segs[idx];
            if !self.ranged {
                // A plain stream cannot resume: start over.
                seg.committed = seg.start;
            }
            seg.pos = seg.committed;
            (seg.pos, seg.end)
        };
        if pos >= end {
            return Ok(());
        }
        let reused = if idx == 0 && pos == 0 {
            self.first_response
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
        } else {
            None
        };
        let response = match reused {
            Some(response) => response,
            None => tokio::select! {
                () = self.cancel.cancelled() => return Ok(()),
                sent = self.request(pos, end).send() => sent.map_err(|e| classify(&e))?,
            },
        };
        self.check_response(&response, pos, end)?;
        let _connection = ConnectionGuard::new(&self.live);
        let mut stream = response.bytes_stream();
        let flush_at = self.tuning().flush_bytes;
        let mut buf = Vec::with_capacity(flush_at + 16 * 1024);
        let mut buf_start = pos;
        let mut outcome: Result<(), HttpError> = Ok(());
        'stream: loop {
            let next = tokio::select! {
                () = self.cancel.cancelled() => break 'stream,
                next = stream.next() => next,
            };
            let chunk = match next {
                None => break 'stream,
                Some(Err(e)) => {
                    outcome = Err(classify(&e));
                    break 'stream;
                }
                Some(Ok(chunk)) => chunk,
            };
            tokio::select! {
                () = self.cancel.cancelled() => break 'stream,
                () = self.inner.limiter.acquire(chunk.len() as u64) => {}
            }
            // The end may have been lowered by a worker that stole the tail of this segment.
            let (take, finished) = {
                let mut segs = self.segs();
                let seg = &mut segs[idx];
                let take = (chunk.len() as u64).min(seg.end.saturating_sub(seg.pos));
                seg.pos += take;
                (take as usize, seg.pos >= seg.end)
            };
            buf.extend_from_slice(&chunk[..take]);
            if buf.len() >= flush_at || finished {
                self.flush(idx, &mut buf, &mut buf_start).await?;
            }
            if finished {
                return Ok(());
            }
        }
        self.flush(idx, &mut buf, &mut buf_start).await?;
        outcome?;
        if self.cancel.is_cancelled() {
            return Ok(());
        }
        // Stream ended cleanly.
        let mut segs = self.segs();
        let seg = &mut segs[idx];
        if seg.end == u64::MAX {
            seg.end = seg.committed; // length was unknown: this is it
            return Ok(());
        }
        if seg.committed < seg.end {
            return Err(HttpError::Transient(format!(
                "connection closed {} bytes early",
                seg.end - seg.committed
            )));
        }
        Ok(())
    }

    fn check_response(&self, response: &Response, pos: u64, end: u64) -> Result<(), HttpError> {
        let status = response.status();
        if !self.ranged {
            return if status == StatusCode::OK {
                Ok(())
            } else {
                Err(status_error(status))
            };
        }
        match status {
            StatusCode::PARTIAL_CONTENT => {
                let range = header_string(response, CONTENT_RANGE)
                    .as_deref()
                    .and_then(parse_content_range);
                match range {
                    Some((Some((start, _)), total)) if start == pos => {
                        if self.total.is_some() && total.is_some() && total != self.total {
                            return Err(HttpError::Changed("total length differs".into()));
                        }
                        Ok(())
                    }
                    _ => Err(HttpError::Fatal(
                        "server returned an unexpected Content-Range".into(),
                    )),
                }
            }
            StatusCode::OK => {
                let whole = pos == 0 && self.total == Some(end);
                if whole {
                    Ok(())
                } else {
                    Err(HttpError::Changed(
                        "server ignored the range request".into(),
                    ))
                }
            }
            other => Err(status_error(other)),
        }
    }
}

fn initial_segments(
    total: Option<u64>,
    ranged: bool,
    connections: u32,
    min_segment: u64,
) -> Vec<Seg> {
    let seg = |start, end| Seg {
        start,
        end,
        pos: start,
        committed: start,
        active: false,
    };
    match total {
        Some(0) => Vec::new(),
        Some(total) if ranged && connections > 1 => {
            let count = u64::from(connections)
                .min(total.div_ceil(min_segment.max(1)))
                .max(1);
            let size = total.div_ceil(count);
            (0..count)
                .map(|i| seg(i * size, ((i + 1) * size).min(total)))
                .filter(|s| s.start < s.end)
                .collect()
        }
        Some(total) => vec![seg(0, total)],
        None => vec![seg(0, u64::MAX)],
    }
}

/// Segments are only trusted if they tile `[0, total)` exactly with sane cursors.
fn segments_valid(segments: &[Segment], total: u64) -> bool {
    let mut sorted: Vec<&Segment> = segments.iter().collect();
    sorted.sort_by_key(|s| s.start);
    let mut cursor = 0;
    for s in sorted {
        if s.start != cursor || s.end <= s.start || s.pos < s.start || s.pos > s.end {
            return false;
        }
        cursor = s.end;
    }
    cursor == total
}

fn to_segs(segments: &[Segment]) -> Vec<Seg> {
    segments
        .iter()
        .map(|s| Seg {
            start: s.start,
            end: s.end,
            pos: s.pos,
            committed: s.pos,
            active: false,
        })
        .collect()
}

pub(crate) fn to_segments(segs: &[Seg]) -> Vec<Segment> {
    segs.iter()
        .map(|s| Segment {
            start: s.start,
            end: s.end,
            pos: s.committed,
        })
        .collect()
}

pub(crate) fn committed_bytes(segs: &[Seg]) -> u64 {
    segs.iter().map(|s| s.committed - s.start).sum()
}

async fn probe_with_retry(
    inner: &Inner,
    url: &Url,
    headers: &HeaderMap,
    cancel: &CancellationToken,
) -> Result<Option<Probe>, HttpError> {
    let mut failures = 0u32;
    loop {
        let attempt = tokio::select! {
            () = cancel.cancelled() => return Ok(None),
            probe = probe(&inner.client, url, headers) => probe,
        };
        match attempt {
            Ok(probe) => return Ok(Some(probe)),
            Err(HttpError::Transient(msg)) => {
                failures += 1;
                if failures > inner.cfg.tuning.max_retries {
                    return Err(HttpError::Transient(format!(
                        "{msg} (gave up after {} retries)",
                        inner.cfg.tuning.max_retries
                    )));
                }
                if !sleep_or_cancel(backoff(&inner.cfg.tuning, failures), cancel).await {
                    return Ok(None);
                }
            }
            Err(other) => return Err(other),
        }
    }
}

pub(crate) async fn run(
    inner: &Arc<Inner>,
    id: &str,
    live: &Arc<Live>,
    cancel: &CancellationToken,
) -> Outcome {
    match run_inner(inner, id, live, cancel).await {
        Ok(outcome) => outcome,
        Err(HttpError::Changed(msg)) => {
            inner.reset_http(id);
            Outcome::Failed(format!(
                "the remote file changed ({msg}); resume to start over"
            ))
        }
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

struct Prepared {
    file: File,
    filename: String,
    segs: Vec<Seg>,
}

async fn run_inner(
    inner: &Arc<Inner>,
    id: &str,
    live: &Arc<Live>,
    cancel: &CancellationToken,
) -> Result<Outcome, HttpError> {
    let record = inner
        .snapshot(id)
        .ok_or_else(|| HttpError::Fatal("download no longer exists".into()))?;
    let url = parse_http_url(&record.url).map_err(|e| HttpError::Fatal(e.to_string()))?;
    let headers = build_headers(&record.headers).map_err(|e| HttpError::Fatal(e.to_string()))?;
    let Some(mut probe) = probe_with_retry(inner, &url, &headers, cancel).await? else {
        return Ok(Outcome::Cancelled);
    };

    let prepared = {
        let (inner, record, probe_ref) = (inner.clone(), record.clone(), ProbeView::of(&probe));
        tokio::task::spawn_blocking(move || prepare(&inner, &record, &probe_ref))
            .await
            .map_err(|e| HttpError::Io(io::Error::other(e)))??
    };
    let Prepared {
        file,
        filename,
        segs,
    } = prepared;
    let resumed_bytes = committed_bytes(&segs);
    *live
        .segments
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = segs;
    let total = probe.total;
    let ranged = probe.ranged;
    inner.update(id, |r| {
        r.filename = filename.clone();
        r.total = total;
        r.downloaded = resumed_bytes;
        r.error = None;
        let segments = live
            .segments
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        r.http = Some(HttpResume {
            etag: probe.etag.clone(),
            last_modified: probe.last_modified.clone(),
            ranged,
            segments: to_segments(&segments),
        });
    });

    let validator = probe
        .etag
        .as_deref()
        .filter(|e| !e.starts_with("W/"))
        .or(probe.last_modified.as_deref())
        .and_then(|v| HeaderValue::from_str(v).ok());
    let run_cancel = cancel.child_token();
    let ctx = Arc::new(Ctx {
        client: inner.client.clone(),
        url,
        headers,
        inner: inner.clone(),
        file: Arc::new(file),
        live: live.clone(),
        cancel: run_cancel.clone(),
        ranged,
        validator,
        total,
        first_response: Mutex::new(probe.response.take()),
    });

    let workers = if ranged { record.connections.max(1) } else { 1 };
    let mut set = JoinSet::new();
    for _ in 0..workers {
        set.spawn(ctx.clone().worker());
    }
    let mut failure: Option<HttpError> = None;
    while let Some(joined) = set.join_next().await {
        let result = joined.unwrap_or_else(|e| Err(HttpError::Io(io::Error::other(e))));
        if let Err(e) = result {
            run_cancel.cancel();
            failure.get_or_insert(e);
        }
    }
    inner.persist_segments(id, live);
    if let Some(e) = failure {
        return Err(e);
    }
    if cancel.is_cancelled() {
        return Ok(Outcome::Cancelled);
    }
    finalize(inner, id, &ctx).await
}

async fn finalize(inner: &Arc<Inner>, id: &str, ctx: &Arc<Ctx>) -> Result<Outcome, HttpError> {
    let (downloaded, complete) = {
        let segs = ctx.segs();
        (
            committed_bytes(&segs),
            segs.iter().all(|s| s.committed >= s.end),
        )
    };
    if !complete || ctx.total.is_some_and(|t| t != downloaded) {
        return Err(HttpError::Transient(format!(
            "download ended incomplete ({downloaded} bytes of {})",
            ctx.total
                .map_or_else(|| "unknown".to_string(), |t| t.to_string())
        )));
    }
    let file = ctx.file.clone();
    tokio::task::spawn_blocking(move || file.sync_all())
        .await
        .map_err(|e| HttpError::Io(io::Error::other(e)))??;
    let (inner2, id2) = (inner.clone(), id.to_string());
    let final_name = tokio::task::spawn_blocking(move || inner2.finish_file(&id2))
        .await
        .map_err(|e| HttpError::Io(io::Error::other(e)))??;
    inner.update(id, |r| {
        r.filename = final_name;
        r.total = Some(downloaded);
        r.downloaded = downloaded;
        r.http = None;
    });
    Ok(Outcome::Completed)
}

/// The probe fields `prepare` needs (the `Response` is not `Send`-clonable and stays behind).
struct ProbeView {
    total: Option<u64>,
    ranged: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    filename: Option<String>,
}

impl ProbeView {
    fn of(probe: &Probe) -> Self {
        Self {
            total: probe.total,
            ranged: probe.ranged,
            etag: probe.etag.clone(),
            last_modified: probe.last_modified.clone(),
            filename: probe.filename.clone(),
        }
    }
}

/// Open the part file for a resume, or start fresh (choosing a collision-free name).
fn prepare(
    inner: &Inner,
    record: &crate::model::Record,
    probe: &ProbeView,
) -> Result<Prepared, HttpError> {
    std::fs::create_dir_all(&record.dir)?;
    if let Some(resumed) = try_resume(record, probe) {
        return Ok(resumed);
    }
    let reserved = record.http.is_some();
    let wanted = if record.user_filename {
        record.filename.clone()
    } else {
        filename::sanitize_filename(
            &probe
                .filename
                .clone()
                .unwrap_or_else(|| record.filename.clone()),
        )
    };
    let (file, name) = if reserved && wanted == record.filename {
        // Our own earlier part file: start over in place.
        let path = record.part_path();
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)?;
        (file, wanted)
    } else {
        create_part_file(inner, record, &wanted)?
    };
    if let Some(total) = probe.total.filter(|t| *t > 0) {
        file.set_len(total)?;
    }
    let segs = initial_segments(
        probe.total,
        probe.ranged,
        record.connections,
        inner.cfg.tuning.min_segment,
    );
    Ok(Prepared {
        file,
        filename: name,
        segs,
    })
}

fn try_resume(record: &crate::model::Record, probe: &ProbeView) -> Option<Prepared> {
    let resume = record.http.as_ref()?;
    let total = probe.total?;
    let same = resume.ranged
        && probe.ranged
        && record.total == Some(total)
        && resume.etag == probe.etag
        && resume.last_modified == probe.last_modified
        && !resume.segments.is_empty()
        && segments_valid(&resume.segments, total);
    if !same {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(record.part_path())
        .ok()?;
    if file.metadata().ok()?.len() != total {
        return None;
    }
    Some(Prepared {
        file,
        filename: record.filename.clone(),
        segs: to_segs(&resume.segments),
    })
}

fn create_part_file(
    inner: &Inner,
    record: &crate::model::Record,
    wanted: &str,
) -> Result<(File, String), HttpError> {
    let mut taken = inner.taken_names(&record.dir, &record.id);
    loop {
        let name = filename::unique_name(wanted, |candidate| {
            taken.contains(candidate)
                || record.dir.join(candidate).exists()
                || crate::model::part_path(&record.dir, candidate).exists()
        });
        let path = crate::model::part_path(&record.dir, &name);
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((file, name)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                taken.insert(name);
            }
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects_never_leave_http_or_downgrade() {
        let u = |s: &str| Url::parse(s).unwrap();
        let https = [u("https://a.example/x")];
        assert!(redirect_verdict(&https, &u("https://b.example/y"), 10).is_ok());
        assert!(redirect_verdict(&[u("http://a.example/")], &u("https://b.example/"), 10).is_ok());
        assert!(redirect_verdict(&[u("http://a.example/")], &u("http://b.example/"), 10).is_ok());
        let down = redirect_verdict(&https, &u("http://b.example/y"), 10).unwrap_err();
        assert!(down.contains("https to http"), "{down}");
        assert!(redirect_verdict(&https, &u("file:///etc/passwd"), 10).is_err());
        assert!(redirect_verdict(&https, &u("ftp://h/x"), 10).is_err());
        let many = vec![u("http://a.example/"); 3];
        assert!(redirect_verdict(&many, &u("http://a.example/"), 3).is_err());
        assert!(redirect_verdict(&many, &u("http://a.example/"), 4).is_ok());
    }

    #[test]
    fn content_range_parsing() {
        assert_eq!(
            parse_content_range("bytes 0-0/1234"),
            Some((Some((0, 0)), Some(1234)))
        );
        assert_eq!(parse_content_range("bytes */0"), Some((None, Some(0))));
        assert_eq!(
            parse_content_range("bytes 5-9/*"),
            Some((Some((5, 9)), None))
        );
        assert_eq!(parse_content_range("items 0-1/2"), None);
    }

    #[test]
    fn initial_segments_tile_the_file() {
        let segs = initial_segments(Some(10_000_003), true, 8, 1 << 20);
        assert_eq!(segs.len(), 8);
        assert_eq!(segs[0].start, 0);
        assert_eq!(segs.last().map(|s| s.end), Some(10_000_003));
        assert!(segs.windows(2).all(|w| w[0].end == w[1].start));
        let small = initial_segments(Some(100), true, 8, 1 << 20);
        assert_eq!(small.len(), 1);
        assert_eq!(initial_segments(Some(0), true, 8, 1 << 20).len(), 0);
        assert_eq!(initial_segments(None, false, 8, 1 << 20)[0].end, u64::MAX);
        assert_eq!(initial_segments(Some(50), false, 8, 1).len(), 1);
    }

    #[test]
    fn segment_validation_rejects_gaps_and_overruns() {
        let seg = |start, end, pos| Segment { start, end, pos };
        assert!(segments_valid(&[seg(0, 5, 5), seg(5, 10, 7)], 10));
        assert!(!segments_valid(&[seg(0, 5, 5), seg(6, 10, 7)], 10));
        assert!(!segments_valid(&[seg(0, 5, 6)], 5));
        assert!(!segments_valid(&[seg(0, 5, 5)], 10));
    }

    #[test]
    fn user_headers_cannot_override_engine_headers() {
        let mut h = BTreeMap::new();
        h.insert("Range".to_string(), "bytes=0-1".to_string());
        assert!(build_headers(&h).is_err());
        let mut ok = BTreeMap::new();
        ok.insert("Authorization".to_string(), "Bearer x".to_string());
        assert_eq!(build_headers(&ok).map(|m| m.len()).ok(), Some(1));
        let mut bad = BTreeMap::new();
        bad.insert("bad name".to_string(), "x".to_string());
        assert!(build_headers(&bad).is_err());
    }

    #[test]
    fn only_http_schemes_are_accepted() {
        assert!(parse_http_url("https://example.com/a").is_ok());
        assert!(matches!(
            parse_http_url("file:///etc/passwd"),
            Err(crate::Error::UnsupportedScheme(_))
        ));
        assert!(matches!(
            parse_http_url("ftp://h/x"),
            Err(crate::Error::UnsupportedScheme(_))
        ));
        assert!(parse_http_url("not a url").is_err());
    }
}
