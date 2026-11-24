//! Hyprland backend: JSON over the `.socket.sock` request socket.
//!
//! Hyprland already tiles, so a window the engine places is first switched to floating
//! (`setfloating`) and re-tiled (`settiled`) when the backend is dropped. Every request uses
//! a fresh connection: Hyprland answers one request per connection and closes it.

use super::common::{backend_err, mark_primary, primary_area, px, IPC_TIMEOUT};
use crate::{DisplayInfo, PlatformError, Rect, WindowBackend, WindowId, WindowInfo};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;

fn one() -> f64 {
    1.0
}

#[derive(Debug, Default, Deserialize)]
struct WorkspaceRef {
    #[serde(default)]
    id: i64,
}

#[derive(Debug, Deserialize)]
struct RawMonitor {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    width: f64,
    #[serde(default)]
    height: f64,
    #[serde(default = "one")]
    scale: f64,
    #[serde(default)]
    transform: u32,
    /// Logical pixels taken by layer-shell panels: left, top, right, bottom.
    #[serde(default)]
    reserved: [f64; 4],
    #[serde(default, rename = "activeWorkspace")]
    active_workspace: WorkspaceRef,
    #[serde(default, rename = "specialWorkspace")]
    special_workspace: WorkspaceRef,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Monitor {
    pub id: i64,
    pub display: DisplayInfo,
    pub active_workspace: i64,
    /// 0 when no special workspace is shown.
    pub special_workspace: i64,
}

pub(super) fn parse_monitors(json: &str) -> Result<Vec<Monitor>, PlatformError> {
    let raw: Vec<RawMonitor> = serde_json::from_str(json)
        .map_err(|e| PlatformError::Backend(format!("unreadable Hyprland monitors: {e}")))?;
    let mut monitors: Vec<Monitor> = raw
        .into_iter()
        .map(|m| {
            let scale = if m.scale > 0.0 { m.scale } else { 1.0 };
            // Transforms 1, 3, 5, 7 rotate by 90/270 degrees and swap the axes.
            let (w, h) = if m.transform % 2 == 1 {
                (m.height, m.width)
            } else {
                (m.width, m.height)
            };
            let [left, top, right, bottom] = m.reserved;
            Monitor {
                id: m.id,
                display: DisplayInfo {
                    id: m.id.max(0) as u64,
                    primary: false,
                    area: Rect::new(
                        m.x + left,
                        m.y + top,
                        (w / scale - left - right).max(0.0),
                        (h / scale - top - bottom).max(0.0),
                    ),
                },
                active_workspace: m.active_workspace.id,
                special_workspace: m.special_workspace.id,
            }
        })
        .collect();
    monitors.sort_by_key(|m| m.id);
    let mut displays: Vec<DisplayInfo> = monitors.iter().map(|m| m.display.clone()).collect();
    mark_primary(&mut displays);
    for (monitor, display) in monitors.iter_mut().zip(displays) {
        monitor.display = display;
    }
    Ok(monitors)
}

#[derive(Debug, Deserialize)]
struct RawClient {
    address: String,
    #[serde(default = "yes")]
    mapped: bool,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    at: [f64; 2],
    #[serde(default)]
    size: [f64; 2],
    #[serde(default)]
    workspace: WorkspaceRef,
    #[serde(default)]
    floating: bool,
    #[serde(default)]
    monitor: i64,
    #[serde(default)]
    class: String,
    #[serde(default, rename = "initialClass")]
    initial_class: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    pid: i64,
    /// `bool` on old versions, fullscreen mode (0/1/2) on new ones.
    #[serde(default)]
    fullscreen: Value,
    #[serde(default = "far", rename = "focusHistoryID")]
    focus_history: i64,
}

fn yes() -> bool {
    true
}

fn far() -> i64 {
    i64::MAX
}

#[derive(Debug, Clone)]
pub(super) struct Client {
    pub info: WindowInfo,
    pub floating: bool,
    pub fullscreen: bool,
}

/// `0x55d0c8a4b6f0` -> number.
pub(super) fn parse_address(address: &str) -> Option<u64> {
    u64::from_str_radix(address.strip_prefix("0x").unwrap_or(address), 16).ok()
}

pub(super) fn address_arg(id: u64) -> String {
    format!("address:0x{id:x}")
}

fn is_fullscreen(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().unwrap_or(0) > 0,
        _ => false,
    }
}

/// Mapped, non-hidden windows ordered most recently focused first. `on_screen` is true when
/// the window's workspace is the one currently shown on its monitor.
pub(super) fn parse_clients(
    json: &str,
    monitors: &[Monitor],
) -> Result<Vec<Client>, PlatformError> {
    let mut raw: Vec<RawClient> = serde_json::from_str(json)
        .map_err(|e| PlatformError::Backend(format!("unreadable Hyprland clients: {e}")))?;
    raw.retain(|c| c.mapped && !c.hidden);
    raw.sort_by_key(|c| c.focus_history);
    let mut clients = Vec::with_capacity(raw.len());
    for c in raw {
        let Some(id) = parse_address(&c.address) else {
            continue;
        };
        let on_screen = match monitors.iter().find(|m| m.id == c.monitor) {
            Some(m) => {
                c.workspace.id == m.active_workspace
                    || (m.special_workspace != 0 && c.workspace.id == m.special_workspace)
            }
            None => true,
        };
        let app = if c.class.is_empty() {
            c.initial_class
        } else {
            c.class
        };
        clients.push(Client {
            info: WindowInfo {
                id,
                pid: c.pid.clamp(0, i64::from(u32::MAX)) as u32,
                app,
                title: c.title,
                frame: Rect::new(c.at[0], c.at[1], c.size[0], c.size[1]),
                on_screen,
            },
            floating: c.floating,
            fullscreen: is_fullscreen(&c.fullscreen),
        });
    }
    Ok(clients)
}

/// `j/activewindow` returns `{}` (or nothing useful) when no window has focus.
pub(super) fn parse_active_address(json: &str) -> Option<u64> {
    let value: Value = serde_json::from_str(json).ok()?;
    let id = parse_address(value.get("address")?.as_str()?)?;
    (id != 0).then_some(id)
}

pub(super) fn move_command(id: u64, frame: Rect) -> String {
    format!(
        "dispatch movewindowpixel exact {} {},{}",
        px(frame.x),
        px(frame.y),
        address_arg(id)
    )
}

pub(super) fn resize_command(id: u64, frame: Rect) -> String {
    format!(
        "dispatch resizewindowpixel exact {} {},{}",
        px(frame.width.max(1.0)),
        px(frame.height.max(1.0)),
        address_arg(id)
    )
}

/// Hyprland answers `ok` on success, otherwise an error sentence. A window that vanished
/// between listing and moving is not an error.
pub(super) fn check_reply(reply: &str) -> Result<(), PlatformError> {
    let reply = reply.trim();
    let lower = reply.to_ascii_lowercase();
    if reply == "ok" || lower.contains("not found") || lower.contains("no such window") {
        Ok(())
    } else {
        Err(PlatformError::Backend(format!("Hyprland: {reply}")))
    }
}

pub struct HyprlandBackend {
    sockets: Vec<PathBuf>,
    /// Windows this backend switched from tiled to floating.
    floated: Mutex<HashSet<u64>>,
}

impl HyprlandBackend {
    pub(super) fn new(sockets: Vec<PathBuf>) -> Self {
        Self {
            sockets,
            floated: Mutex::new(HashSet::new()),
        }
    }

    fn request(&self, command: &str) -> Result<String, PlatformError> {
        let socket = self
            .sockets
            .iter()
            .find(|p| p.exists())
            .or_else(|| self.sockets.first())
            .ok_or_else(|| PlatformError::Backend("no Hyprland socket path".into()))?;
        let mut stream = UnixStream::connect(socket)
            .map_err(|e| backend_err(&format!("connecting to {}", socket.display()), e))?;
        stream
            .set_read_timeout(Some(IPC_TIMEOUT))
            .and_then(|()| stream.set_write_timeout(Some(IPC_TIMEOUT)))
            .map_err(|e| backend_err("configuring the Hyprland socket", e))?;
        stream
            .write_all(command.as_bytes())
            .map_err(|e| backend_err("sending Hyprland request", e))?;
        let mut reply = String::new();
        stream
            .read_to_string(&mut reply)
            .map_err(|e| backend_err("reading Hyprland reply", e))?;
        Ok(reply)
    }

    fn dispatch(&self, command: &str) -> Result<(), PlatformError> {
        check_reply(&self.request(command)?)
    }

    fn monitors(&self) -> Result<Vec<Monitor>, PlatformError> {
        parse_monitors(&self.request("j/monitors")?)
    }

    fn clients(&self) -> Result<Vec<Client>, PlatformError> {
        let monitors = self.monitors()?;
        parse_clients(&self.request("j/clients")?, &monitors)
    }

    fn floated_set(&self) -> std::sync::MutexGuard<'_, HashSet<u64>> {
        self.floated
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl WindowBackend for HyprlandBackend {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        Ok(self.clients()?.into_iter().map(|c| c.info).collect())
    }

    fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        Ok(self
            .clients()?
            .into_iter()
            .filter(|c| c.info.on_screen && !c.fullscreen)
            .map(|c| c.info)
            .collect())
    }

    fn set_frames(&self, frames: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
        if frames.is_empty() {
            return Ok(());
        }
        let clients = self.clients()?;
        for (id, frame) in frames {
            let Some(client) = clients.iter().find(|c| c.info.id == *id) else {
                continue;
            };
            if !client.floating {
                self.dispatch(&format!("dispatch setfloating {}", address_arg(*id)))?;
                self.floated_set().insert(*id);
            }
            self.dispatch(&resize_command(*id, *frame))?;
            self.dispatch(&move_command(*id, *frame))?;
        }
        Ok(())
    }

    fn focus_window(&self, id: WindowId) -> Result<(), PlatformError> {
        self.dispatch(&format!("dispatch focuswindow {}", address_arg(id)))
    }

    fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
        Ok(parse_active_address(&self.request("j/activewindow")?))
    }

    fn display_area(&self) -> Result<Rect, PlatformError> {
        let displays: Vec<DisplayInfo> = self.monitors()?.into_iter().map(|m| m.display).collect();
        primary_area(&displays)
    }

    fn release(&self) -> Result<(), PlatformError> {
        self.retile_floated()
    }

    fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        Ok(self.monitors()?.into_iter().map(|m| m.display).collect())
    }
}

impl HyprlandBackend {
    /// Re-tile every window we floated.
    fn retile_floated(&self) -> Result<(), PlatformError> {
        let ids: Vec<u64> = self.floated_set().drain().collect();
        let mut result = Ok(());
        for id in ids {
            if let Err(e) = self.dispatch(&format!("dispatch settiled {}", address_arg(id))) {
                result = Err(e);
            }
        }
        result
    }
}

impl Drop for HyprlandBackend {
    /// Best effort: re-tile what we floated. A daemon killed with SIGKILL cannot do this.
    fn drop(&mut self) {
        let _ = self.retile_floated();
    }
}

#[cfg(test)]
const MONITORS_FIXTURE: &str = r#"[
 {"id":0,"name":"DP-1","description":"Dell","make":"Dell","model":"U2720Q","serial":"x",
  "width":3840,"height":2160,"refreshRate":59.99,"x":0,"y":0,
  "activeWorkspace":{"id":1,"name":"1"},"specialWorkspace":{"id":0,"name":""},
  "reserved":[0,34,0,0],"scale":2.00,"transform":0,"focused":true,"dpmsStatus":true,
  "vrr":false,"disabled":false},
 {"id":1,"name":"HDMI-A-1","width":1080,"height":1920,"refreshRate":60.0,"x":1920,"y":0,
  "activeWorkspace":{"id":4,"name":"4"},"specialWorkspace":{"id":0,"name":""},
  "reserved":[0,0,0,0],"scale":1.00,"transform":1,"focused":false}
]"#;

#[cfg(test)]
const CLIENTS_FIXTURE: &str = r#"[
 {"address":"0x55d0c8a4b6f0","mapped":true,"hidden":false,"at":[10,44],"size":[950,1000],
  "workspace":{"id":1,"name":"1"},"floating":false,"pseudo":false,"monitor":0,
  "class":"kitty","title":"~/src","initialClass":"kitty","initialTitle":"kitty",
  "pid":4242,"xwayland":false,"pinned":false,"fullscreen":0,"fullscreenClient":0,
  "grouped":[],"tags":[],"swallowing":"0x0","focusHistoryID":1,"inhibitingIdle":false},
 {"address":"0x55d0c8a50010","mapped":true,"hidden":false,"at":[970,44],"size":[940,1000],
  "workspace":{"id":1,"name":"1"},"floating":true,"monitor":0,
  "class":"","title":"Firefox","initialClass":"firefox","pid":5151,"xwayland":true,
  "pinned":false,"fullscreen":0,"focusHistoryID":0},
 {"address":"0x55d0c8a60020","mapped":true,"hidden":false,"at":[1920,0],"size":[1080,1920],
  "workspace":{"id":2,"name":"2"},"floating":false,"monitor":1,
  "class":"mpv","title":"movie","pid":6161,"fullscreen":2,"focusHistoryID":2},
 {"address":"0x55d0c8a70030","mapped":true,"hidden":false,"at":[0,0],"size":[100,100],
  "workspace":{"id":4,"name":"4"},"floating":false,"monitor":1,
  "class":"foot","title":"t","pid":-1,"fullscreen":false,"focusHistoryID":3},
 {"address":"0x55d0c8a80040","mapped":false,"hidden":false,"at":[0,0],"size":[1,1],
  "workspace":{"id":-1,"name":""},"monitor":-1,"class":"ghost","title":"","pid":1,"focusHistoryID":9},
 {"address":"0x55d0c8a90050","mapped":true,"hidden":true,"at":[0,0],"size":[1,1],
  "workspace":{"id":1,"name":"1"},"monitor":0,"class":"grouped","title":"","pid":2,"focusHistoryID":8}
]"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testutil::TempDir;
    use std::os::unix::net::UnixListener;
    use std::sync::Arc;

    #[test]
    fn parses_monitors_with_scale_reserved_area_and_rotation() {
        let monitors = parse_monitors(MONITORS_FIXTURE).unwrap();
        assert_eq!(monitors.len(), 2);
        // 3840x2160 @2x = 1920x1080 logical, minus 34px top bar
        assert_eq!(
            monitors[0].display.area,
            Rect::new(0.0, 34.0, 1920.0, 1046.0)
        );
        assert!(monitors[0].display.primary && !monitors[1].display.primary);
        assert_eq!(monitors[0].active_workspace, 1);
        // transform 1: 1080x1920 becomes 1920x1080
        assert_eq!(
            monitors[1].display.area,
            Rect::new(1920.0, 0.0, 1920.0, 1080.0)
        );
        assert_eq!(monitors[1].display.id, 1);
    }

    #[test]
    fn parses_clients_realistic_sample() {
        let monitors = parse_monitors(MONITORS_FIXTURE).unwrap();
        let clients = parse_clients(CLIENTS_FIXTURE, &monitors).unwrap();
        // unmapped and hidden clients dropped; ordered by focusHistoryID
        let ids: Vec<u64> = clients.iter().map(|c| c.info.id).collect();
        assert_eq!(
            ids,
            vec![
                0x55d0c8a50010,
                0x55d0c8a4b6f0,
                0x55d0c8a60020,
                0x55d0c8a70030
            ]
        );
        let firefox = &clients[0];
        assert_eq!(firefox.info.app, "firefox"); // initialClass when class is empty
        assert!(firefox.floating && firefox.info.on_screen);
        let kitty = &clients[1];
        assert_eq!(kitty.info.pid, 4242);
        assert_eq!(kitty.info.frame, Rect::new(10.0, 44.0, 950.0, 1000.0));
        assert!(!kitty.floating && !kitty.fullscreen);
        let mpv = &clients[2];
        assert!(mpv.fullscreen);
        assert!(!mpv.info.on_screen); // workspace 2 is not active on monitor 1
        let foot = &clients[3];
        assert_eq!(foot.info.pid, 0);
        assert!(foot.info.on_screen && !foot.fullscreen);
    }

    #[test]
    fn special_workspace_windows_are_visible_only_when_shown() {
        let mut monitors = parse_monitors(MONITORS_FIXTURE).unwrap();
        let json = r#"[{"address":"0x10","mapped":true,"hidden":false,"at":[0,0],"size":[5,5],
            "workspace":{"id":-98,"name":"special:s"},"monitor":0,"class":"c","title":"","pid":1}]"#;
        assert!(!parse_clients(json, &monitors).unwrap()[0].info.on_screen);
        monitors[0].special_workspace = -98;
        assert!(parse_clients(json, &monitors).unwrap()[0].info.on_screen);
    }

    #[test]
    fn address_and_active_window_parsing() {
        assert_eq!(parse_address("0x1f"), Some(31));
        assert_eq!(parse_address("zz"), None);
        assert_eq!(address_arg(31), "address:0x1f");
        assert_eq!(
            parse_active_address(r#"{"address":"0x1f","class":"x"}"#),
            Some(31)
        );
        assert_eq!(parse_active_address("{}"), None);
        assert_eq!(parse_active_address(r#"{"address":"0x0"}"#), None);
        assert_eq!(parse_active_address("Invalid"), None);
    }

    #[test]
    fn dispatch_commands_and_replies() {
        let f = Rect::new(10.4, 20.6, 800.0, 600.0);
        assert_eq!(
            move_command(255, f),
            "dispatch movewindowpixel exact 10 21,address:0xff"
        );
        assert_eq!(
            resize_command(255, f),
            "dispatch resizewindowpixel exact 800 600,address:0xff"
        );
        assert!(check_reply("ok").is_ok());
        assert!(check_reply("Window not found").is_ok());
        assert!(check_reply("Invalid dispatcher").is_err());
    }

    /// In-process fake Hyprland: one request per connection, replies and closes.
    fn fake_hyprland(dir: &TempDir) -> (PathBuf, Arc<Mutex<Vec<String>>>) {
        let path = dir.path().join(".socket.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf) else {
                    continue;
                };
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let reply = match request.as_str() {
                    "j/monitors" => MONITORS_FIXTURE,
                    "j/clients" => CLIENTS_FIXTURE,
                    "j/activewindow" => r#"{"address":"0x55d0c8a4b6f0"}"#,
                    _ => "ok",
                };
                recorded.lock().unwrap().push(request);
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (path, requests)
    }

    #[test]
    fn backend_talks_to_a_fake_hyprland() {
        let dir = TempDir::new();
        let (socket, requests) = fake_hyprland(&dir);
        let backend = HyprlandBackend::new(vec![dir.path().join("nope"), socket]);

        let managed: Vec<u64> = backend
            .managed_windows()
            .unwrap()
            .iter()
            .map(|w| w.id)
            .collect();
        // fullscreen mpv (also off-workspace) dropped
        assert_eq!(
            managed,
            vec![0x55d0c8a50010, 0x55d0c8a4b6f0, 0x55d0c8a70030]
        );
        assert_eq!(backend.list_windows().unwrap().len(), 4);
        assert_eq!(backend.focused_window().unwrap(), Some(0x55d0c8a4b6f0));
        assert_eq!(
            backend.display_area().unwrap(),
            Rect::new(0.0, 34.0, 1920.0, 1046.0)
        );
        assert_eq!(backend.displays().unwrap().len(), 2);

        requests.lock().unwrap().clear();
        backend.focus_window(0x55d0c8a4b6f0).unwrap();
        backend
            .set_frames(&[
                (0x55d0c8a4b6f0, Rect::new(0.0, 34.0, 960.0, 1046.0)), // tiled -> float first
                (0x55d0c8a50010, Rect::new(960.0, 34.0, 960.0, 1046.0)), // already floating
                (0xdead, Rect::new(0.0, 0.0, 1.0, 1.0)),               // unknown: skipped
            ])
            .unwrap();
        let sent = requests.lock().unwrap().clone();
        assert_eq!(sent[0], "dispatch focuswindow address:0x55d0c8a4b6f0");
        let dispatches: Vec<&str> = sent
            .iter()
            .filter(|r| r.starts_with("dispatch"))
            .map(String::as_str)
            .collect();
        assert_eq!(
            dispatches,
            vec![
                "dispatch focuswindow address:0x55d0c8a4b6f0",
                "dispatch setfloating address:0x55d0c8a4b6f0",
                "dispatch resizewindowpixel exact 960 1046,address:0x55d0c8a4b6f0",
                "dispatch movewindowpixel exact 0 34,address:0x55d0c8a4b6f0",
                "dispatch resizewindowpixel exact 960 1046,address:0x55d0c8a50010",
                "dispatch movewindowpixel exact 960 34,address:0x55d0c8a50010",
            ]
        );

        drop(backend);
        let sent = requests.lock().unwrap().clone();
        assert_eq!(
            sent.last().unwrap(),
            "dispatch settiled address:0x55d0c8a4b6f0"
        );
    }

    #[test]
    fn unreachable_socket_is_a_typed_error() {
        let dir = TempDir::new();
        let backend = HyprlandBackend::new(vec![dir.path().join("missing.sock")]);
        assert!(matches!(
            backend.list_windows(),
            Err(PlatformError::Backend(_))
        ));
    }
}
