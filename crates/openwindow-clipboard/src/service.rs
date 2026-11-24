//! `clipboard.*` JSON methods plus the worker thread that watches the system clipboard.
//!
//! The worker owns the [`ClipboardBackend`] (it may be `!Send`, and on X11/Wayland it must stay
//! alive to serve what it copied). Requests that need the clipboard (`clipboard.copy`) are
//! forwarded to it over a channel; everything else works on the shared history directly, so
//! the history stays listable even when no clipboard is reachable.

use crate::backend::{system, BackendFactory, ClipboardBackend};
use crate::history::{Entry, History, MAX_ITEMS_LIMIT};
use crate::store::Store;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PREVIEW_CHARS: usize = 300;
const DEFAULT_LIST_LIMIT: usize = 100;
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// How often the clipboard is read. No OS offers a cross-platform change event for text.
    pub poll: Duration,
    /// How long to wait before trying to reach an unavailable clipboard again.
    pub retry: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(500),
            retry: Duration::from_secs(5),
        }
    }
}

struct State {
    history: History,
    store: Store,
    /// Last text seen on the clipboard, so an unchanged clipboard is not re-recorded.
    last_seen: Option<String>,
    backend_error: Option<String>,
    store_error: Option<String>,
}

impl State {
    fn persist(&mut self) {
        self.store_error = self.store.save(&self.history).err().map(|e| e.to_string());
    }
}

type Shared = Arc<Mutex<State>>;

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

enum Command {
    Write {
        text: String,
        reply: Sender<Result<(), String>>,
    },
    Stop,
}

pub struct ClipboardService {
    shared: Shared,
    commands: Sender<Command>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl ClipboardService {
    /// The real clipboard, history under the OpenWindow data directory.
    pub fn new() -> Self {
        Self::with_backend(
            openwindow_config::data_dir().join("clipboard"),
            Box::new(system),
            Options::default(),
        )
    }

    pub fn with_backend(
        dir: std::path::PathBuf,
        factory: BackendFactory,
        options: Options,
    ) -> Self {
        let store = Store::new(dir);
        let (history, store_error) = store.load();
        let shared: Shared = Arc::new(Mutex::new(State {
            history,
            store,
            last_seen: None,
            backend_error: None,
            store_error,
        }));
        let (commands, rx) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("openwindow-clipboard".into())
            .spawn(move || Worker::new(worker_shared, factory, options).run(rx));
        let worker = match worker {
            Ok(handle) => Some(handle),
            Err(e) => {
                lock(&shared).backend_error = Some(format!("cannot start watcher: {e}"));
                None
            }
        };
        Self {
            shared,
            commands,
            worker: Mutex::new(worker),
        }
    }

    /// `None` when `method` is outside `clipboard.*`.
    pub fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        let name = method.strip_prefix("clipboard.")?;
        Some(self.dispatch(name, params))
    }

    /// Stop watching and wait for the worker (history is saved after every change already).
    pub fn shutdown(&self) {
        let _ = self.commands.send(Command::Stop);
        let handle = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }

    fn dispatch(&self, name: &str, params: &Value) -> Result<Value, String> {
        match name {
            "list" => {
                let query = params.get("query").and_then(Value::as_str).unwrap_or("");
                let limit = match params.get("limit") {
                    None | Some(Value::Null) => DEFAULT_LIST_LIMIT,
                    Some(v) => v.as_u64().ok_or("params.limit must be a number")? as usize,
                };
                let state = lock(&self.shared);
                Ok(json!(state
                    .history
                    .search(query, limit)
                    .into_iter()
                    .map(View::from)
                    .collect::<Vec<_>>()))
            }
            "get" => {
                let state = lock(&self.shared);
                let entry = find(&state.history, id(params)?)?;
                Ok(json!({ "id": entry.id, "text": entry.text }))
            }
            "status" => Ok(self.status()),
            "copy" => self.copy(id(params)?),
            "pin" => {
                let id = id(params)?;
                let pinned = optional_bool(params, "pinned")?.unwrap_or(true);
                let mut state = lock(&self.shared);
                if !state.history.set_pinned(id, pinned) {
                    return Err(no_entry(id));
                }
                state.persist();
                Ok(json!({ "id": id, "pinned": pinned }))
            }
            "remove" => {
                let id = id(params)?;
                let mut state = lock(&self.shared);
                if !state.history.remove(id) {
                    return Err(no_entry(id));
                }
                state.persist();
                Ok(json!({ "id": id, "removed": true }))
            }
            "clear" => {
                let keep_pinned = optional_bool(params, "keep_pinned")?.unwrap_or(true);
                let mut state = lock(&self.shared);
                let removed = state.history.clear(keep_pinned);
                state.persist();
                Ok(json!({ "removed": removed }))
            }
            "pause" => {
                let paused = optional_bool(params, "paused")?.ok_or("params.paused is required")?;
                let mut state = lock(&self.shared);
                state.history.paused = paused;
                state.persist();
                Ok(json!({ "paused": paused }))
            }
            "set_limit" => {
                let max = params
                    .get("max_items")
                    .and_then(Value::as_u64)
                    .filter(|n| (1..=MAX_ITEMS_LIMIT as u64).contains(n))
                    .ok_or_else(|| {
                        format!("params.max_items must be a number from 1 to {MAX_ITEMS_LIMIT}")
                    })?;
                let mut state = lock(&self.shared);
                state.history.set_max_items(max as usize);
                state.persist();
                Ok(json!({ "max_items": state.history.max_items() }))
            }
            other => Err(format!("unknown method: clipboard.{other}")),
        }
    }

    fn status(&self) -> Value {
        let state = lock(&self.shared);
        json!({
            "paused": state.history.paused,
            "count": state.history.len(),
            "pinned": state.history.pinned_count(),
            "max_items": state.history.max_items(),
            "backend_error": state.backend_error,
            "store_error": state.store_error,
        })
    }

    /// Put an entry back on the system clipboard and move it to the top of the history.
    fn copy(&self, id: u64) -> Result<Value, String> {
        let text = find(&lock(&self.shared).history, id)?.text.clone();
        let (reply, answer) = mpsc::channel();
        self.commands
            .send(Command::Write { text, reply })
            .map_err(|_| "the clipboard watcher is not running".to_string())?;
        answer
            .recv_timeout(WRITE_TIMEOUT)
            .map_err(|_| "timed out waiting for the clipboard".to_string())??;
        let mut state = lock(&self.shared);
        state.history.bump(id, now_ms());
        state.persist();
        Ok(json!({ "id": id, "copied": true }))
    }
}

impl Default for ClipboardService {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ClipboardService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Worker {
    shared: Shared,
    factory: BackendFactory,
    options: Options,
    backend: Option<Box<dyn ClipboardBackend>>,
    last_attempt: Option<Instant>,
}

impl Worker {
    fn new(shared: Shared, factory: BackendFactory, options: Options) -> Self {
        Self {
            shared,
            factory,
            options,
            backend: None,
            last_attempt: None,
        }
    }

    fn run(mut self, commands: mpsc::Receiver<Command>) {
        loop {
            match commands.recv_timeout(self.options.poll) {
                Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(Command::Write { text, reply }) => {
                    let _ = reply.send(self.write(&text));
                }
                Err(RecvTimeoutError::Timeout) => self.poll(),
            }
        }
    }

    /// Connect to the clipboard if not connected. `force` skips the retry delay.
    fn ensure(&mut self, force: bool) -> bool {
        if self.backend.is_some() {
            return true;
        }
        let waiting = self
            .last_attempt
            .is_some_and(|at| at.elapsed() < self.options.retry);
        if waiting && !force {
            return false;
        }
        self.last_attempt = Some(Instant::now());
        match (self.factory)() {
            Ok(backend) => {
                self.backend = Some(backend);
                lock(&self.shared).backend_error = None;
                true
            }
            Err(error) => {
                lock(&self.shared).backend_error = Some(error);
                false
            }
        }
    }

    fn fail(&mut self, error: String) -> String {
        self.backend = None;
        lock(&self.shared).backend_error = Some(error.clone());
        error
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        if !self.ensure(true) {
            return Err(lock(&self.shared)
                .backend_error
                .clone()
                .unwrap_or_else(|| "clipboard unavailable".into()));
        }
        let Some(backend) = self.backend.as_mut() else {
            return Err("clipboard unavailable".into());
        };
        match backend.write_text(text) {
            Ok(()) => {
                // Set here, not by the caller, so the next poll cannot record our own write.
                lock(&self.shared).last_seen = Some(text.to_string());
                Ok(())
            }
            Err(error) => Err(self.fail(error)),
        }
    }

    fn poll(&mut self) {
        if !self.ensure(false) {
            return;
        }
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        match backend.read_text() {
            Ok(Some(text)) => {
                let mut state = lock(&self.shared);
                state.backend_error = None;
                if state.last_seen.as_deref() == Some(text.as_str()) {
                    return;
                }
                state.last_seen = Some(text.clone());
                // While paused the text is remembered as seen but never stored.
                if !state.history.paused && state.history.push(&text, now_ms()).is_some() {
                    state.persist();
                }
            }
            Ok(None) => lock(&self.shared).backend_error = None,
            Err(error) => {
                self.fail(error);
            }
        }
    }
}

/// An entry as listed: a bounded preview, not the full text (`clipboard.get` returns that).
#[derive(Serialize)]
struct View {
    id: u64,
    preview: String,
    /// Length of the full text in characters.
    length: usize,
    pinned: bool,
    copied_at: u64,
    copies: u32,
}

impl From<&Entry> for View {
    fn from(e: &Entry) -> Self {
        Self {
            id: e.id,
            preview: e.text.chars().take(PREVIEW_CHARS).collect(),
            length: e.text.chars().count(),
            pinned: e.pinned,
            copied_at: e.copied_at,
            copies: e.copies,
        }
    }
}

fn id(params: &Value) -> Result<u64, String> {
    params
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| "params.id is required (a number)".to_string())
}

fn optional_bool(params: &Value, key: &str) -> Result<Option<bool>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("params.{key} must be a boolean")),
    }
}

fn no_entry(id: u64) -> String {
    format!("no clipboard entry {id}")
}

fn find(history: &History, id: u64) -> Result<&Entry, String> {
    history.get(id).ok_or_else(|| no_entry(id))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A fake system clipboard shared with the test.
    #[derive(Clone, Default)]
    struct Fake {
        text: Arc<Mutex<Option<String>>>,
        available: Arc<AtomicBool>,
    }

    struct FakeBackend(Arc<Mutex<Option<String>>>);

    impl ClipboardBackend for FakeBackend {
        fn read_text(&mut self) -> Result<Option<String>, String> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn write_text(&mut self, text: &str) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(text.to_string());
            Ok(())
        }
    }

    impl Fake {
        fn new() -> Self {
            let fake = Self::default();
            fake.available.store(true, Ordering::SeqCst);
            fake
        }
        fn set(&self, text: &str) {
            *self.text.lock().unwrap() = Some(text.to_string());
        }
        fn get(&self) -> Option<String> {
            self.text.lock().unwrap().clone()
        }
        fn service(&self, dir: &std::path::Path) -> ClipboardService {
            let (text, available) = (self.text.clone(), self.available.clone());
            ClipboardService::with_backend(
                dir.to_path_buf(),
                Box::new(move || {
                    if available.load(Ordering::SeqCst) {
                        Ok(Box::new(FakeBackend(text.clone())) as Box<dyn ClipboardBackend>)
                    } else {
                        Err("no display".into())
                    }
                }),
                Options {
                    poll: Duration::from_millis(5),
                    retry: Duration::from_millis(5),
                },
            )
        }
    }

    fn call(s: &ClipboardService, method: &str, params: Value) -> Result<Value, String> {
        s.handle(method, &params).expect("clipboard method")
    }

    fn previews(s: &ClipboardService) -> Vec<String> {
        call(s, "clipboard.list", Value::Null)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["preview"].as_str().unwrap().to_string())
            .collect()
    }

    fn eventually(mut cond: impl FnMut() -> bool) {
        for _ in 0..600 {
            if cond() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("condition not reached in time");
    }

    #[test]
    fn only_the_clipboard_namespace_is_handled() {
        let dir = tempfile::tempdir().unwrap();
        let s = Fake::new().service(dir.path());
        assert!(s.handle("windows.list", &Value::Null).is_none());
        assert!(call(&s, "clipboard.nope", Value::Null)
            .unwrap_err()
            .contains("unknown method"));
    }

    #[test]
    fn copies_are_recorded_newest_first_without_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let s = fake.service(dir.path());
        for text in ["one", "two", "one"] {
            fake.set(text);
            eventually(|| previews(&s).first().map(String::as_str) == Some(text));
        }
        assert_eq!(previews(&s), ["one", "two"]);
    }

    #[test]
    fn paused_copies_are_not_recorded_and_resuming_does_not_backfill_them() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let s = fake.service(dir.path());
        call(&s, "clipboard.pause", json!({ "paused": true })).unwrap();
        fake.set("secret");
        std::thread::sleep(Duration::from_millis(60));
        call(&s, "clipboard.pause", json!({ "paused": false })).unwrap();
        fake.set("public");
        eventually(|| previews(&s) == ["public"]);
    }

    #[test]
    fn copy_puts_text_back_and_bumps_it_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let s = fake.service(dir.path());
        fake.set("first");
        eventually(|| previews(&s) == ["first"]);
        fake.set("second");
        eventually(|| previews(&s) == ["second", "first"]);

        let list = call(&s, "clipboard.list", Value::Null).unwrap();
        let first_id = list[1]["id"].as_u64().unwrap();
        call(&s, "clipboard.copy", json!({ "id": first_id })).unwrap();
        assert_eq!(fake.get().as_deref(), Some("first"));
        std::thread::sleep(Duration::from_millis(60));
        let list = call(&s, "clipboard.list", Value::Null).unwrap();
        assert_eq!(list[0]["preview"], "first");
        assert_eq!(list[0]["copies"], 2);
    }

    #[test]
    fn pin_remove_clear_and_get_report_unknown_ids() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let s = fake.service(dir.path());
        fake.set("keep me");
        eventually(|| previews(&s) == ["keep me"]);
        fake.set("drop me");
        eventually(|| previews(&s).len() == 2);
        let list = call(&s, "clipboard.list", json!({ "query": "keep" })).unwrap();
        let id = list[0]["id"].as_u64().unwrap();
        call(&s, "clipboard.pin", json!({ "id": id })).unwrap();
        assert_eq!(
            call(&s, "clipboard.get", json!({ "id": id })).unwrap()["text"],
            "keep me"
        );
        assert_eq!(
            call(&s, "clipboard.clear", Value::Null).unwrap()["removed"],
            1
        );
        assert_eq!(previews(&s), ["keep me"]);
        call(&s, "clipboard.remove", json!({ "id": id })).unwrap();
        for method in [
            "clipboard.get",
            "clipboard.copy",
            "clipboard.pin",
            "clipboard.remove",
        ] {
            let err = call(&s, method, json!({ "id": id })).unwrap_err();
            assert!(err.contains("no clipboard entry"), "{method}: {err}");
        }
        assert!(call(&s, "clipboard.get", json!({})).is_err());
        assert!(call(&s, "clipboard.set_limit", json!({ "max_items": 0 })).is_err());
    }

    #[test]
    fn history_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let s = fake.service(dir.path());
        fake.set("persisted");
        eventually(|| previews(&s) == ["persisted"]);
        s.shutdown();
        let again = Fake::new().service(dir.path());
        assert_eq!(previews(&again), ["persisted"]);
    }

    #[test]
    fn missing_clipboard_is_reported_then_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        fake.available.store(false, Ordering::SeqCst);
        let s = fake.service(dir.path());
        eventually(|| {
            call(&s, "clipboard.status", Value::Null).unwrap()["backend_error"] == "no display"
        });
        fake.set("late");
        fake.available.store(true, Ordering::SeqCst);
        eventually(|| previews(&s) == ["late"]);
        assert!(call(&s, "clipboard.status", Value::Null).unwrap()["backend_error"].is_null());
    }

    #[test]
    fn copy_fails_cleanly_without_a_clipboard() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let s = fake.service(dir.path());
        fake.set("x");
        eventually(|| previews(&s) == ["x"]);
        fake.available.store(false, Ordering::SeqCst);
        // Drop the live backend: a fresh service has none and cannot create one.
        s.shutdown();
        let s = fake.service(dir.path());
        let id = call(&s, "clipboard.list", Value::Null).unwrap()[0]["id"]
            .as_u64()
            .unwrap();
        let err = call(&s, "clipboard.copy", json!({ "id": id })).unwrap_err();
        assert_eq!(err, "no display");
    }
}
