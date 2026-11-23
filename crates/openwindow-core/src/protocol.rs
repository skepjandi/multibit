use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod method {
    pub const PING: &str = "ping";
    pub const STATS_SNAPSHOT: &str = "stats.snapshot";
    pub const PORTS_LIST: &str = "ports.list";
    pub const PORTS_KILL: &str = "ports.kill";
    pub const WINDOWS_LIST: &str = "windows.list";
    pub const WINDOWS_MANAGED: &str = "windows.managed";
    pub const WINDOWS_SET_FRAME: &str = "windows.set_frame";
    pub const WINDOWS_FOCUS: &str = "windows.focus";
    pub const TILING_STATUS: &str = "tiling.status";
    pub const TILING_ENABLE: &str = "tiling.enable";
    pub const TILING_FOCUS: &str = "tiling.focus";
    pub const TILING_SWAP: &str = "tiling.swap";
    pub const TILING_WORKSPACE: &str = "tiling.workspace";
    pub const TILING_MOVE_TO_WORKSPACE: &str = "tiling.move_to_workspace";
    pub const TILING_LAYOUT: &str = "tiling.layout";
    pub const TILING_TOGGLE_FLOAT: &str = "tiling.toggle_float";
    pub const TILING_FOCUS_DISPLAY: &str = "tiling.focus_display";
    pub const TILING_MOVE_TO_DISPLAY: &str = "tiling.move_to_display";
    pub const TILING_BALANCE: &str = "tiling.balance";
    pub const TILING_RESIZE: &str = "tiling.resize";
    pub const TILING_CYCLE_LAYOUT: &str = "tiling.cycle_layout";
    pub const TILING_TOGGLE_ENABLED: &str = "tiling.toggle_enabled";
    pub const CONFIG_GET: &str = "config.get";
    pub const CONFIG_RELOAD: &str = "config.reload";
    pub const HOTKEYS_LIST: &str = "hotkeys.list";
    pub const HOTKEYS_STATUS: &str = "hotkeys.status";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Response {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn ok(id: u64, result: Value) -> Self {
        Self {
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, message: impl Into<String>) -> Self {
        Self {
            id,
            result: None,
            error: Some(message.into()),
        }
    }
}
