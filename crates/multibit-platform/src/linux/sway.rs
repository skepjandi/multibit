//! Sway backend over the i3-ipc socket (`$SWAYSOCK`).
//!
//! Sway already tiles, so windows the engine places are switched to floating first
//! (`floating enable`) and put back (`floating disable`) when the backend is dropped.

use super::common::{mark_primary, primary_area, px};
use super::i3ipc::{self, GET_TREE, RUN_COMMAND};
use crate::{DisplayInfo, PlatformError, Rect, WindowBackend, WindowId, WindowInfo};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Default, Deserialize)]
struct RawRect {
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    width: f64,
    #[serde(default)]
    height: f64,
}

impl RawRect {
    fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }
}

#[derive(Debug, Default, Deserialize)]
struct WindowProperties {
    #[serde(default)]
    class: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Node {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    rect: RawRect,
    #[serde(default)]
    window_rect: RawRect,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    visible: bool,
    #[serde(default)]
    pid: Option<i64>,
    #[serde(default)]
    app_id: Option<String>,
    #[serde(default)]
    window: Option<i64>,
    #[serde(default)]
    window_properties: Option<WindowProperties>,
    #[serde(default)]
    fullscreen_mode: u8,
    #[serde(default)]
    current_workspace: Option<String>,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    floating_nodes: Vec<Node>,
}

impl Node {
    fn is_window(&self) -> bool {
        (self.kind == "con" || self.kind == "floating_con")
            && self.nodes.is_empty()
            && self.floating_nodes.is_empty()
            && (self.app_id.is_some() || self.window.is_some() || self.pid.unwrap_or(0) > 0)
    }
}

/// A window from `GET_TREE` with the extra state the backend needs.
#[derive(Debug, Clone)]
pub(super) struct SwayWindow {
    pub info: WindowInfo,
    pub floating: bool,
    pub fullscreen: bool,
    pub focused: bool,
    /// Decoration around the content (`rect` minus `window_rect`); `resize set` takes content size.
    pub chrome: (f64, f64),
}

#[derive(Debug, Default)]
pub(super) struct SwayTree {
    pub windows: Vec<SwayWindow>,
    pub displays: Vec<DisplayInfo>,
}

pub(super) fn parse_tree(json: &[u8]) -> Result<SwayTree, PlatformError> {
    let root: Node = serde_json::from_slice(json)
        .map_err(|e| PlatformError::Backend(format!("unreadable sway tree: {e}")))?;
    let mut tree = SwayTree::default();
    for output in root.nodes.iter().filter(|n| n.kind == "output") {
        let name = output.name.as_deref().unwrap_or("");
        if name.starts_with("__i3") {
            continue;
        }
        let current = output.current_workspace.as_deref();
        // The workspace rect excludes layer-shell panels (bars); fall back to the output rect.
        let mut area = output.rect.rect();
        for workspace in output.nodes.iter().filter(|n| n.kind == "workspace") {
            let is_current = current.is_some_and(|c| Some(c) == workspace.name.as_deref())
                || (current.is_none() && workspace.visible);
            if is_current {
                area = workspace.rect.rect();
            }
        }
        tree.displays.push(DisplayInfo {
            id: output.id.max(0) as u64,
            primary: false,
            area,
        });
        for workspace in output.nodes.iter().filter(|n| n.kind == "workspace") {
            if workspace.name.as_deref() == Some("__i3_scratch") {
                continue;
            }
            collect_windows(workspace, &mut tree.windows);
        }
    }
    mark_primary(&mut tree.displays);
    Ok(tree)
}

fn collect_windows(node: &Node, out: &mut Vec<SwayWindow>) {
    for child in node.nodes.iter().chain(node.floating_nodes.iter()) {
        if child.is_window() {
            out.push(to_window(child));
        } else {
            collect_windows(child, out);
        }
    }
}

fn to_window(node: &Node) -> SwayWindow {
    let app = node
        .app_id
        .clone()
        .filter(|a| !a.is_empty())
        .or_else(|| {
            node.window_properties
                .as_ref()
                .and_then(|p| p.class.clone())
        })
        .unwrap_or_default();
    let frame = node.rect.rect();
    SwayWindow {
        info: WindowInfo {
            id: node.id.max(0) as u64,
            pid: node.pid.unwrap_or(0).clamp(0, i64::from(u32::MAX)) as u32,
            app,
            title: node.name.clone().unwrap_or_default(),
            frame,
            on_screen: node.visible,
        },
        floating: node.kind == "floating_con",
        fullscreen: node.fullscreen_mode != 0,
        focused: node.focused,
        chrome: (
            (frame.width - node.window_rect.width).max(0.0),
            (frame.height - node.window_rect.height).max(0.0),
        ),
    }
}

/// Commands that place one window at `target` (outer frame). Floats it first when needed.
pub(super) fn frame_commands(window: &SwayWindow, target: Rect) -> Vec<String> {
    let criteria = format!("[con_id={}]", window.info.id);
    let mut commands = Vec::with_capacity(3);
    if !window.floating {
        commands.push(format!("{criteria} floating enable"));
    }
    let width = px((target.width - window.chrome.0).max(1.0));
    let height = px((target.height - window.chrome.1).max(1.0));
    commands.push(format!(
        "{criteria} resize set width {width} px height {height} px"
    ));
    commands.push(format!(
        "{criteria} move absolute position {} {}",
        px(target.x),
        px(target.y)
    ));
    commands
}

#[derive(Deserialize)]
struct CommandResult {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    error: Option<String>,
}

/// Validate a `RUN_COMMAND` reply. A command naming a container that no longer exists is not
/// an error (windows may close between listing and moving).
pub(super) fn check_command_reply(reply: &[u8]) -> Result<(), PlatformError> {
    let results: Vec<CommandResult> = serde_json::from_slice(reply)
        .map_err(|e| PlatformError::Backend(format!("unreadable sway command reply: {e}")))?;
    for result in results {
        if result.success {
            continue;
        }
        let message = result.error.unwrap_or_else(|| "unknown error".into());
        if message.to_ascii_lowercase().contains("no matching node") {
            continue;
        }
        return Err(PlatformError::Backend(format!("sway: {message}")));
    }
    Ok(())
}

pub struct SwayBackend {
    socket: PathBuf,
    /// Windows this backend switched from tiled to floating.
    floated: Mutex<HashSet<u64>>,
}

impl SwayBackend {
    pub(super) fn new(socket: PathBuf) -> Self {
        Self {
            socket,
            floated: Mutex::new(HashSet::new()),
        }
    }

    fn tree(&self) -> Result<SwayTree, PlatformError> {
        parse_tree(&i3ipc::request(&self.socket, GET_TREE, b"")?)
    }

    fn run(&self, commands: &[String]) -> Result<(), PlatformError> {
        if commands.is_empty() {
            return Ok(());
        }
        let reply = i3ipc::request(&self.socket, RUN_COMMAND, commands.join("; ").as_bytes())?;
        check_command_reply(&reply)
    }

    fn floated_set(&self) -> std::sync::MutexGuard<'_, HashSet<u64>> {
        self.floated
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl WindowBackend for SwayBackend {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        Ok(self.tree()?.windows.into_iter().map(|w| w.info).collect())
    }

    fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        Ok(self
            .tree()?
            .windows
            .into_iter()
            .filter(|w| w.info.on_screen && !w.fullscreen)
            .map(|w| w.info)
            .collect())
    }

    fn set_frames(&self, frames: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
        if frames.is_empty() {
            return Ok(());
        }
        let tree = self.tree()?;
        let mut commands = Vec::new();
        for (id, target) in frames {
            let Some(window) = tree.windows.iter().find(|w| w.info.id == *id) else {
                continue;
            };
            if !window.floating {
                self.floated_set().insert(*id);
            }
            commands.extend(frame_commands(window, *target));
        }
        self.run(&commands)
    }

    fn focus_window(&self, id: WindowId) -> Result<(), PlatformError> {
        self.run(&[format!("[con_id={id}] focus")])
    }

    fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
        Ok(self
            .tree()?
            .windows
            .iter()
            .find(|w| w.focused)
            .map(|w| w.info.id))
    }

    fn display_area(&self) -> Result<Rect, PlatformError> {
        primary_area(&self.tree()?.displays)
    }

    fn release(&self) -> Result<(), PlatformError> {
        self.retile_floated()
    }

    fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        Ok(self.tree()?.displays)
    }
}

impl SwayBackend {
    /// Re-tile every window we floated.
    fn retile_floated(&self) -> Result<(), PlatformError> {
        let ids: Vec<u64> = self.floated_set().drain().collect();
        let commands: Vec<String> = ids
            .iter()
            .map(|id| format!("[con_id={id}] floating disable"))
            .collect();
        self.run(&commands)
    }
}

impl Drop for SwayBackend {
    /// Best effort: re-tile what we floated. A daemon killed with SIGKILL cannot do this.
    fn drop(&mut self) {
        let _ = self.retile_floated();
    }
}

#[cfg(test)]
pub(super) const TREE_FIXTURE: &str = r#"{
  "id": 1, "name": "root", "type": "root", "rect": {"x":0,"y":0,"width":3840,"height":1080},
  "nodes": [
    {"id": 2, "name": "__i3", "type": "output", "rect": {"x":0,"y":0,"width":3840,"height":1080},
     "nodes": [{"id": 3, "name": "__i3_scratch", "type": "workspace",
       "rect": {"x":0,"y":0,"width":3840,"height":1080}, "nodes": [], "floating_nodes": [
         {"id": 90, "name": "hidden scratch", "type": "floating_con", "pid": 999, "app_id": "scratchy",
          "visible": false, "focused": false, "fullscreen_mode": 0,
          "rect": {"x":0,"y":0,"width":100,"height":100}, "window_rect": {"x":0,"y":0,"width":100,"height":100},
          "nodes": [], "floating_nodes": []}]}]},
    {"id": 4, "name": "DP-1", "type": "output", "active": true, "current_workspace": "1",
     "rect": {"x":0,"y":0,"width":1920,"height":1080},
     "nodes": [
       {"id": 5, "name": "1", "type": "workspace", "visible": true, "focused": false,
        "rect": {"x":0,"y":28,"width":1920,"height":1052},
        "nodes": [
          {"id": 6, "name": null, "type": "con", "layout": "splith", "pid": null,
           "rect": {"x":0,"y":28,"width":1920,"height":1052},
           "nodes": [
             {"id": 10, "name": "~ : foot", "type": "con", "pid": 1234, "app_id": "foot",
              "visible": true, "focused": true, "fullscreen_mode": 0,
              "rect": {"x":0,"y":28,"width":960,"height":1052},
              "window_rect": {"x":2,"y":2,"width":956,"height":1048},
              "nodes": [], "floating_nodes": []},
             {"id": 11, "name": "Mozilla Firefox", "type": "con", "pid": 2222, "app_id": null,
              "window": 77, "window_properties": {"class": "firefox", "instance": "Navigator"},
              "visible": true, "focused": false, "fullscreen_mode": 0,
              "rect": {"x":960,"y":28,"width":960,"height":1052},
              "window_rect": {"x":0,"y":0,"width":960,"height":1052},
              "nodes": [], "floating_nodes": []}],
           "floating_nodes": []}],
        "floating_nodes": [
          {"id": 12, "name": "Settings", "type": "floating_con", "pid": 3333, "app_id": "pavucontrol",
           "visible": true, "focused": false, "fullscreen_mode": 0,
           "rect": {"x":400,"y":300,"width":500,"height":400},
           "window_rect": {"x":0,"y":0,"width":500,"height":400},
           "nodes": [], "floating_nodes": []}]},
       {"id": 7, "name": "2", "type": "workspace", "visible": false,
        "rect": {"x":0,"y":28,"width":1920,"height":1052},
        "nodes": [
          {"id": 13, "name": "Other workspace", "type": "con", "pid": 4444, "app_id": "mpv",
           "visible": false, "focused": false, "fullscreen_mode": 1,
           "rect": {"x":0,"y":0,"width":1920,"height":1080},
           "window_rect": {"x":0,"y":0,"width":1920,"height":1080},
           "nodes": [], "floating_nodes": []}],
        "floating_nodes": []}],
     "floating_nodes": []},
    {"id": 8, "name": "HDMI-A-1", "type": "output", "active": true, "current_workspace": "3",
     "rect": {"x":1920,"y":0,"width":1920,"height":1080},
     "nodes": [{"id": 9, "name": "3", "type": "workspace", "visible": true,
        "rect": {"x":1920,"y":0,"width":1920,"height":1080}, "nodes": [], "floating_nodes": []}],
     "floating_nodes": []}
  ],
  "floating_nodes": []
}"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::testutil::TempDir;
    use std::io::Read;
    use std::os::unix::net::UnixListener;
    use std::sync::Arc;

    #[test]
    fn parses_windows_and_displays() {
        let tree = parse_tree(TREE_FIXTURE.as_bytes()).unwrap();
        let ids: Vec<u64> = tree.windows.iter().map(|w| w.info.id).collect();
        assert_eq!(ids, vec![10, 11, 12, 13]); // scratchpad window excluded

        let foot = &tree.windows[0];
        assert_eq!(foot.info.app, "foot");
        assert_eq!(foot.info.pid, 1234);
        assert_eq!(foot.info.title, "~ : foot");
        assert_eq!(foot.info.frame, Rect::new(0.0, 28.0, 960.0, 1052.0));
        assert!(foot.focused && !foot.floating && foot.info.on_screen);
        assert_eq!(foot.chrome, (4.0, 4.0));

        let firefox = &tree.windows[1];
        assert_eq!(firefox.info.app, "firefox"); // XWayland: class from window_properties
        assert!(tree.windows[2].floating);
        assert!(tree.windows[3].fullscreen && !tree.windows[3].info.on_screen);

        assert_eq!(tree.displays.len(), 2); // __i3 pseudo output skipped
        assert_eq!(tree.displays[0].id, 4);
        assert!(tree.displays[0].primary && !tree.displays[1].primary);
        // workspace rect (bar excluded), not the raw output rect
        assert_eq!(tree.displays[0].area, Rect::new(0.0, 28.0, 1920.0, 1052.0));
        assert_eq!(
            tree.displays[1].area,
            Rect::new(1920.0, 0.0, 1920.0, 1080.0)
        );
    }

    #[test]
    fn rejects_garbage_tree() {
        assert!(parse_tree(b"not json").is_err());
    }

    #[test]
    fn commands_float_tiled_windows_and_subtract_chrome() {
        let tree = parse_tree(TREE_FIXTURE.as_bytes()).unwrap();
        let cmds = frame_commands(&tree.windows[0], Rect::new(10.0, 20.0, 504.0, 304.0));
        assert_eq!(
            cmds,
            vec![
                "[con_id=10] floating enable",
                "[con_id=10] resize set width 500 px height 300 px",
                "[con_id=10] move absolute position 10 20",
            ]
        );
        let floating = frame_commands(&tree.windows[2], Rect::new(0.0, 0.0, 100.4, 100.6));
        assert_eq!(floating.len(), 2);
        assert!(floating[0].contains("width 100 px height 101 px"));
    }

    #[test]
    fn command_reply_handling() {
        assert!(check_command_reply(br#"[{"success":true},{"success":true}]"#).is_ok());
        assert!(check_command_reply(br#"[{"success":false,"error":"No matching node."}]"#).is_ok());
        let err = check_command_reply(br#"[{"success":false,"error":"Invalid size"}]"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Invalid size"));
        assert!(check_command_reply(b"nope").is_err());
    }

    /// In-process fake sway: serves GET_TREE and records RUN_COMMAND payloads.
    fn fake_sway(dir: &TempDir) -> (PathBuf, Arc<Mutex<Vec<String>>>) {
        let path = dir.path().join("sway.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&commands);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut header = [0u8; i3ipc::HEADER_LEN];
                if stream.read_exact(&mut header).is_err() {
                    continue;
                }
                let Ok((len, kind)) = i3ipc::decode_header(&header) else {
                    continue;
                };
                let mut body = vec![0u8; len];
                if stream.read_exact(&mut body).is_err() {
                    continue;
                }
                let reply: Vec<u8> = match kind {
                    GET_TREE => TREE_FIXTURE.as_bytes().to_vec(),
                    RUN_COMMAND => {
                        recorded
                            .lock()
                            .unwrap()
                            .push(String::from_utf8_lossy(&body).into_owned());
                        br#"[{"success":true}]"#.to_vec()
                    }
                    _ => b"[]".to_vec(),
                };
                let _ = std::io::Write::write_all(&mut stream, &i3ipc::encode(kind, &reply));
            }
        });
        (path, commands)
    }

    #[test]
    fn backend_talks_to_a_fake_sway() {
        let dir = TempDir::new();
        let (socket, commands) = fake_sway(&dir);
        let backend = SwayBackend::new(socket);

        assert_eq!(backend.list_windows().unwrap().len(), 4);
        let managed: Vec<u64> = backend
            .managed_windows()
            .unwrap()
            .iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(managed, vec![10, 11, 12]); // off-workspace fullscreen window dropped
        assert_eq!(backend.focused_window().unwrap(), Some(10));
        assert_eq!(
            backend.display_area().unwrap(),
            Rect::new(0.0, 28.0, 1920.0, 1052.0)
        );
        assert_eq!(backend.displays().unwrap().len(), 2);

        backend.focus_window(11).unwrap();
        backend
            .set_frames(&[
                (10, Rect::new(0.0, 28.0, 960.0, 1052.0)),
                (12, Rect::new(960.0, 28.0, 960.0, 1052.0)),
                (4242, Rect::new(0.0, 0.0, 10.0, 10.0)), // unknown window: skipped
            ])
            .unwrap();

        let sent = commands.lock().unwrap().clone();
        assert_eq!(sent[0], "[con_id=11] focus");
        assert_eq!(
            sent[1],
            "[con_id=10] floating enable; \
             [con_id=10] resize set width 956 px height 1048 px; \
             [con_id=10] move absolute position 0 28; \
             [con_id=12] resize set width 960 px height 1052 px; \
             [con_id=12] move absolute position 960 28"
        );
        assert_eq!(backend.floated_set().len(), 1);
        // Stopping tiling hands the window back to Sway's own layout right away.
        backend.release().unwrap();
        assert!(backend.floated_set().is_empty());
        let sent = commands.lock().unwrap().clone();
        assert_eq!(sent.last().unwrap(), "[con_id=10] floating disable");
    }

    #[test]
    fn unreachable_socket_is_a_typed_error() {
        let dir = TempDir::new();
        let backend = SwayBackend::new(dir.path().join("missing.sock"));
        assert!(matches!(
            backend.list_windows(),
            Err(PlatformError::Backend(_))
        ));
    }
}
