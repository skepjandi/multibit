//! `karabiner.json` rule JSON -> typed manipulators the [`crate::Engine`] runs.
//!
//! Anything Karabiner-Elements accepts that this backend cannot execute is dropped with a
//! warning (never silently): see [`Compiled::warnings`]. Malformed input is an error naming the
//! JSON path.

use crate::keys::{field_kind, parse_key, ModName, KEY_FIELDS};
use openwindow_platform::{Key, KeyKind, KeyboardType};
use regex::Regex;
use serde_json::{Map, Value};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct CompileError(pub String);

type Result<T, E = CompileError> = std::result::Result<T, E>;

fn err<T>(path: &str, message: impl std::fmt::Display) -> Result<T> {
    Err(CompileError(format!("{path}: {message}")))
}

/// The `basic.*` parameters (Karabiner-Elements defaults).
#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    pub to_if_alone_timeout_ms: u64,
    pub to_if_held_down_threshold_ms: u64,
    pub to_delayed_action_delay_ms: u64,
    pub simultaneous_threshold_ms: u64,
    pub mouse_motion_to_scroll_speed: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            to_if_alone_timeout_ms: 1000,
            to_if_held_down_threshold_ms: 500,
            to_delayed_action_delay_ms: 500,
            simultaneous_threshold_ms: 50,
            mouse_motion_to_scroll_speed: 100.0,
        }
    }
}

impl Params {
    fn apply(&mut self, path: &str, value: &Value) -> Result<()> {
        let Some(obj) = value.as_object() else {
            return err(path, "must be an object");
        };
        for (name, v) in obj {
            let number = v.as_f64().filter(|n| *n >= 0.0);
            let ms = number.map(|n| n as u64);
            match (name.as_str(), ms, number) {
                ("basic.to_if_alone_timeout_milliseconds", Some(n), _) => {
                    self.to_if_alone_timeout_ms = n;
                }
                ("basic.to_if_held_down_threshold_milliseconds", Some(n), _) => {
                    self.to_if_held_down_threshold_ms = n;
                }
                ("basic.to_delayed_action_delay_milliseconds", Some(n), _) => {
                    self.to_delayed_action_delay_ms = n;
                }
                ("basic.simultaneous_threshold_milliseconds", Some(n), _) => {
                    self.simultaneous_threshold_ms = n;
                }
                ("mouse_motion_to_scroll.speed", _, Some(n)) => {
                    self.mouse_motion_to_scroll_speed = n;
                }
                (
                    "basic.to_if_alone_timeout_milliseconds"
                    | "basic.to_if_held_down_threshold_milliseconds"
                    | "basic.to_delayed_action_delay_milliseconds"
                    | "basic.simultaneous_threshold_milliseconds"
                    | "mouse_motion_to_scroll.speed",
                    _,
                    _,
                ) => return err(&format!("{path}.{name}"), "must be a non-negative number"),
                _ => {}
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FromKey {
    Key(Key),
    /// `{"any": "key_code"}` etc.: every key of one kind.
    Any(KeyKind),
}

impl FromKey {
    pub fn matches(self, key: Key) -> bool {
        match self {
            Self::Key(k) => k == key && key.code != 0,
            Self::Any(kind) => key.kind == kind,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FromMods {
    pub mandatory: Vec<ModName>,
    pub optional: Vec<ModName>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyOrder {
    #[default]
    Insensitive,
    Strict,
    StrictInverse,
}

#[derive(Debug, Clone, PartialEq)]
pub struct From {
    pub keys: Vec<FromKey>,
    pub simultaneous: bool,
    pub mods: FromMods,
    pub detect_key_down_uninterruptedly: bool,
    pub key_down_order: KeyOrder,
    /// `key_up_when: "all"`: the `to` events are released when the last key goes up.
    pub key_up_when_all: bool,
    pub to_after_key_up: Vec<ToEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StickyState {
    On,
    Off,
    Toggle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VarOp {
    Set(Value),
    /// Adds the integer to the current value (missing = 0).
    Add(i64),
    Unset,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MouseKey {
    pub x: f64,
    pub y: f64,
    pub vertical_wheel: f64,
    pub horizontal_wheel: f64,
    pub speed_multiplier: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Software {
    SetCursor { x: f64, y: f64, screen: Option<u32> },
    DoubleClick { button: u16 },
    SleepSystem { delay_ms: u64 },
    OpenApplication(OpenTarget),
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpenTarget {
    BundleId(String),
    Path(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputSourceSpec {
    pub language: Option<String>,
    pub input_source_id: Option<String>,
    pub input_mode_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToEvent {
    Key {
        key: Key,
        modifiers: Vec<ModName>,
        /// `false`: the held key is not repeated while the from-key stays down.
        repeat: bool,
        hold_down_ms: u64,
    },
    SetVariable {
        name: String,
        on_down: Option<VarOp>,
        on_up: Option<VarOp>,
    },
    Shell(String),
    Notification {
        id: String,
        text: String,
    },
    MouseKey(MouseKey),
    Sticky {
        modifier: ModName,
        state: StickyState,
    },
    Software(Software),
    SelectInputSource(InputSourceSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct OtherKey {
    pub keys: Vec<(FromKey, FromMods)>,
    pub to: Vec<ToEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceId {
    pub vendor_id: Option<u32>,
    pub product_id: Option<u32>,
    pub location_id: Option<u32>,
    pub is_keyboard: Option<bool>,
    pub is_pointing_device: Option<bool>,
}

#[derive(Debug, Clone)]
pub enum Condition {
    FrontmostApplication {
        negate: bool,
        bundle_ids: Vec<Regex>,
        file_paths: Vec<Regex>,
    },
    Device {
        negate: bool,
        /// `device_exists_*`: asks whether such a device is connected at all.
        exists: bool,
        ids: Vec<DeviceId>,
    },
    KeyboardType {
        negate: bool,
        types: Vec<KeyboardType>,
    },
    InputSource {
        negate: bool,
        sources: Vec<InputSourceMatcher>,
    },
    Variable {
        negate: bool,
        name: String,
        value: Value,
    },
    EventChanged {
        negate: bool,
        value: bool,
    },
}

#[derive(Debug, Clone)]
pub struct InputSourceMatcher {
    pub language: Option<Regex>,
    pub input_source_id: Option<Regex>,
    pub input_mode_id: Option<Regex>,
}

#[derive(Debug, Clone)]
pub struct Basic {
    pub from: From,
    pub to: Vec<ToEvent>,
    pub to_if_alone: Vec<ToEvent>,
    pub to_if_held_down: Vec<ToEvent>,
    pub to_after_key_up: Vec<ToEvent>,
    pub to_delayed_invoked: Vec<ToEvent>,
    pub to_delayed_canceled: Vec<ToEvent>,
    pub to_if_other_key_pressed: Vec<OtherKey>,
    pub conditions: Vec<Condition>,
    pub params: Params,
}

#[derive(Debug, Clone)]
pub struct MotionToScroll {
    pub mods: FromMods,
    pub speed_multiplier: f64,
    pub conditions: Vec<Condition>,
    pub params: Params,
}

#[derive(Debug, Clone)]
pub enum Manipulator {
    Basic(Box<Basic>),
    MotionToScroll(MotionToScroll),
}

/// A compiled rule list plus what had to be left out.
#[derive(Debug, Clone, Default)]
pub struct Compiled {
    pub manipulators: Vec<Manipulator>,
    pub warnings: Vec<String>,
}

impl Compiled {
    pub fn conditions(&self) -> impl Iterator<Item = &Condition> {
        self.manipulators.iter().flat_map(|m| match m {
            Manipulator::Basic(b) => b.conditions.iter(),
            Manipulator::MotionToScroll(s) => s.conditions.iter(),
        })
    }
}

struct Ctx<'a> {
    warnings: &'a mut Vec<String>,
}

impl Ctx<'_> {
    fn warn(&mut self, path: &str, message: impl std::fmt::Display) {
        self.warnings.push(format!("{path}: {message}"));
    }
}

/// Compiles the enabled rules of `complex_modifications.rules`.
pub fn compile_rules(rules: &[Value], parameters: &Value) -> Result<Compiled> {
    let mut base = Params::default();
    if !parameters.is_null() {
        base.apply("complex_modifications.parameters", parameters)?;
    }
    let mut out = Compiled::default();
    for (ri, rule) in rules.iter().enumerate() {
        let path = format!("rules[{ri}]");
        let Some(obj) = rule.as_object() else {
            return err(&path, "must be an object");
        };
        if obj.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(list) = obj.get("manipulators").and_then(Value::as_array) else {
            return err(&path, "`manipulators` must be an array");
        };
        for (mi, m) in list.iter().enumerate() {
            let mpath = format!("{path}.manipulators[{mi}]");
            let mut cx = Ctx {
                warnings: &mut out.warnings,
            };
            if let Some(manipulator) = compile_manipulator(&mut cx, &mpath, m, &base)? {
                out.manipulators.push(manipulator);
            }
        }
    }
    Ok(out)
}

/// `simple_modifications`: `from` key -> `to` events, applied regardless of modifiers.
pub fn compile_simple(entries: &[Value], what: &str) -> Result<Compiled> {
    let mut out = Compiled::default();
    for (i, entry) in entries.iter().enumerate() {
        let path = format!("{what}[{i}]");
        let Some(obj) = entry.as_object() else {
            return err(&path, "must be an object");
        };
        let mut cx = Ctx {
            warnings: &mut out.warnings,
        };
        let from_obj = require_obj(obj, "from", &path)?;
        let key = single_from_key(from_obj, &format!("{path}.from"))?;
        let to = to_list(&mut cx, obj.get("to"), &format!("{path}.to"))?;
        out.manipulators
            .push(Manipulator::Basic(Box::new(basic_for_key(
                key,
                FromMods {
                    mandatory: vec![],
                    optional: vec![ModName::Any],
                },
                to,
            ))));
    }
    Ok(out)
}

/// `fn_function_keys`: `from` is the function key; it maps only while Fn is up, and Fn+key
/// types the plain function key.
pub fn compile_fn_function_keys(entries: &[Value]) -> Result<Compiled> {
    let mut simple = compile_simple(entries, "fn_function_keys")?;
    let mut with_fn = Vec::new();
    for m in &simple.manipulators {
        if let Manipulator::Basic(b) = m {
            if let Some(FromKey::Key(key)) = b.from.keys.first() {
                let mut passthrough = b.as_ref().clone();
                passthrough.from.mods = FromMods {
                    mandatory: vec![ModName::Fn],
                    optional: vec![ModName::Any],
                };
                passthrough.to = vec![ToEvent::Key {
                    key: *key,
                    modifiers: vec![],
                    repeat: true,
                    hold_down_ms: 0,
                }];
                with_fn.push(Manipulator::Basic(Box::new(passthrough)));
            }
        }
    }
    with_fn.append(&mut simple.manipulators);
    simple.manipulators = with_fn;
    Ok(simple)
}

fn basic_for_key(key: FromKey, mods: FromMods, to: Vec<ToEvent>) -> Basic {
    Basic {
        from: From {
            keys: vec![key],
            simultaneous: false,
            mods,
            detect_key_down_uninterruptedly: false,
            key_down_order: KeyOrder::Insensitive,
            key_up_when_all: false,
            to_after_key_up: vec![],
        },
        to,
        to_if_alone: vec![],
        to_if_held_down: vec![],
        to_after_key_up: vec![],
        to_delayed_invoked: vec![],
        to_delayed_canceled: vec![],
        to_if_other_key_pressed: vec![],
        conditions: vec![],
        params: Params::default(),
    }
}

fn require_obj<'a>(
    obj: &'a Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<&'a Map<String, Value>> {
    match obj.get(key) {
        Some(Value::Object(o)) => Ok(o),
        Some(_) => err(&format!("{path}.{key}"), "must be an object"),
        None => err(path, format!("`{key}` is required")),
    }
}

fn compile_manipulator(
    cx: &mut Ctx,
    path: &str,
    value: &Value,
    base: &Params,
) -> Result<Option<Manipulator>> {
    let Some(obj) = value.as_object() else {
        return err(path, "must be an object");
    };
    let mut params = base.clone();
    if let Some(p) = obj.get("parameters") {
        params.apply(&format!("{path}.parameters"), p)?;
    }
    let conditions = conditions(cx, obj.get("conditions"), &format!("{path}.conditions"))?;
    match obj.get("type").and_then(Value::as_str).unwrap_or("basic") {
        "basic" => {}
        "mouse_motion_to_scroll" => {
            return compile_motion_to_scroll(cx, path, obj, conditions, params).map(Some);
        }
        other => {
            cx.warn(
                path,
                format!("manipulator type `{other}` is not supported; skipped"),
            );
            return Ok(None);
        }
    }
    let from_obj = require_obj(obj, "from", path)?;
    let from = compile_from(cx, from_obj, &format!("{path}.from"))?;
    let mut basic = Basic {
        from,
        to: to_list(cx, obj.get("to"), &format!("{path}.to"))?,
        to_if_alone: to_list(cx, obj.get("to_if_alone"), &format!("{path}.to_if_alone"))?,
        to_if_held_down: to_list(
            cx,
            obj.get("to_if_held_down"),
            &format!("{path}.to_if_held_down"),
        )?,
        to_after_key_up: to_list(
            cx,
            obj.get("to_after_key_up"),
            &format!("{path}.to_after_key_up"),
        )?,
        to_delayed_invoked: vec![],
        to_delayed_canceled: vec![],
        to_if_other_key_pressed: vec![],
        conditions,
        params,
    };
    if let Some(d) = obj.get("to_delayed_action") {
        let dpath = format!("{path}.to_delayed_action");
        let Some(d) = d.as_object() else {
            return err(&dpath, "must be an object");
        };
        basic.to_delayed_invoked = to_list(
            cx,
            d.get("to_if_invoked"),
            &format!("{dpath}.to_if_invoked"),
        )?;
        basic.to_delayed_canceled = to_list(
            cx,
            d.get("to_if_canceled"),
            &format!("{dpath}.to_if_canceled"),
        )?;
    }
    if let Some(list) = obj.get("to_if_other_key_pressed") {
        basic.to_if_other_key_pressed =
            other_keys(cx, list, &format!("{path}.to_if_other_key_pressed"))?;
    }
    Ok(Some(Manipulator::Basic(Box::new(basic))))
}

fn compile_motion_to_scroll(
    cx: &mut Ctx,
    path: &str,
    obj: &Map<String, Value>,
    conditions: Vec<Condition>,
    params: Params,
) -> Result<Manipulator> {
    let mods = match obj.get("from").and_then(Value::as_object) {
        Some(f) => from_mods(f.get("modifiers"), &format!("{path}.from.modifiers"))?,
        None => FromMods::default(),
    };
    let mut speed_multiplier = 1.0;
    if let Some(options) = obj.get("options").and_then(Value::as_object) {
        if let Some(s) = options.get("speed_multiplier").and_then(Value::as_f64) {
            speed_multiplier = s;
        }
        for name in options.keys() {
            if name != "speed_multiplier" {
                cx.warn(
                    path,
                    format!("option `{name}` is ignored (only speed_multiplier is applied)"),
                );
            }
        }
    }
    Ok(Manipulator::MotionToScroll(MotionToScroll {
        mods,
        speed_multiplier,
        conditions,
        params,
    }))
}

fn other_keys(cx: &mut Ctx, value: &Value, path: &str) -> Result<Vec<OtherKey>> {
    let Some(list) = value.as_array() else {
        return err(path, "must be an array");
    };
    let mut out = Vec::new();
    for (i, entry) in list.iter().enumerate() {
        let p = format!("{path}[{i}]");
        let Some(obj) = entry.as_object() else {
            return err(&p, "must be an object");
        };
        let mut keys = Vec::new();
        for (j, k) in obj
            .get("other_keys")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .enumerate()
        {
            let kp = format!("{p}.other_keys[{j}]");
            let Some(ko) = k.as_object() else {
                return err(&kp, "must be an object");
            };
            keys.push((
                single_from_key(ko, &kp)?,
                from_mods(ko.get("modifiers"), &kp)?,
            ));
        }
        out.push(OtherKey {
            keys,
            to: to_list(cx, obj.get("to"), &format!("{p}.to"))?,
        });
    }
    Ok(out)
}

fn single_from_key(obj: &Map<String, Value>, path: &str) -> Result<FromKey> {
    match event_key(obj, path)? {
        Some(k) => Ok(k),
        None => err(
            path,
            "needs one of key_code, consumer_key_code, pointing_button, any ...",
        ),
    }
}

/// The key a `from` / `to` object names, or `None` when it names no key.
fn event_key(obj: &Map<String, Value>, path: &str) -> Result<Option<FromKey>> {
    for (field, kind) in KEY_FIELDS {
        if let Some(v) = obj.get(*field) {
            let Some(name) = v.as_str() else {
                return err(&format!("{path}.{field}"), "must be a string");
            };
            return match parse_key(*kind, name) {
                Some(key) => Ok(Some(FromKey::Key(key))),
                None => err(&format!("{path}.{field}"), format!("unknown key `{name}`")),
            };
        }
    }
    if let Some(v) = obj.get("any") {
        let kind = v.as_str().and_then(field_kind);
        return match kind {
            Some(kind) => Ok(Some(FromKey::Any(kind))),
            None => err(
                &format!("{path}.any"),
                "must be a key field name such as `key_code`",
            ),
        };
    }
    Ok(None)
}

fn from_mods(value: Option<&Value>, path: &str) -> Result<FromMods> {
    let Some(value) = value else {
        return Ok(FromMods::default());
    };
    let Some(obj) = value.as_object() else {
        return err(path, "must be an object");
    };
    Ok(FromMods {
        mandatory: mod_list(obj.get("mandatory"), &format!("{path}.mandatory"))?,
        optional: mod_list(obj.get("optional"), &format!("{path}.optional"))?,
    })
}

fn mod_list(value: Option<&Value>, path: &str) -> Result<Vec<ModName>> {
    let Some(value) = value else {
        return Ok(vec![]);
    };
    let Some(list) = value.as_array() else {
        return err(path, "must be an array");
    };
    list.iter()
        .map(|v| {
            v.as_str()
                .and_then(ModName::parse)
                .map_or_else(|| err(path, format!("unknown modifier {v}")), Ok)
        })
        .collect()
}

fn compile_from(cx: &mut Ctx, obj: &Map<String, Value>, path: &str) -> Result<From> {
    let mods = from_mods(obj.get("modifiers"), path)?;
    let mut from = From {
        keys: vec![],
        simultaneous: false,
        mods,
        detect_key_down_uninterruptedly: false,
        key_down_order: KeyOrder::Insensitive,
        key_up_when_all: false,
        to_after_key_up: vec![],
    };
    if let Some(list) = obj.get("simultaneous") {
        let Some(list) = list.as_array().filter(|l| l.len() >= 2) else {
            return err(
                &format!("{path}.simultaneous"),
                "must list at least two keys",
            );
        };
        for (i, k) in list.iter().enumerate() {
            let kp = format!("{path}.simultaneous[{i}]");
            let Some(ko) = k.as_object() else {
                return err(&kp, "must be an object");
            };
            from.keys.push(single_from_key(ko, &kp)?);
        }
        from.simultaneous = true;
        if let Some(options) = obj.get("simultaneous_options") {
            simultaneous_options(
                cx,
                &mut from,
                options,
                &format!("{path}.simultaneous_options"),
            )?;
        }
    } else {
        from.keys.push(single_from_key(obj, path)?);
    }
    Ok(from)
}

fn simultaneous_options(cx: &mut Ctx, from: &mut From, value: &Value, path: &str) -> Result<()> {
    let Some(obj) = value.as_object() else {
        return err(path, "must be an object");
    };
    for (name, v) in obj {
        let p = format!("{path}.{name}");
        match name.as_str() {
            "detect_key_down_uninterruptedly" => {
                from.detect_key_down_uninterruptedly = v.as_bool().unwrap_or(false);
            }
            "key_down_order" => {
                from.key_down_order = match v.as_str() {
                    Some("insensitive") => KeyOrder::Insensitive,
                    Some("strict") => KeyOrder::Strict,
                    Some("strict_inverse") => KeyOrder::StrictInverse,
                    _ => return err(&p, "must be insensitive, strict or strict_inverse"),
                };
            }
            "key_up_order" => {
                if v.as_str() != Some("insensitive") {
                    cx.warn(
                        &p,
                        "key_up_order is not enforced; any release order is accepted",
                    );
                }
            }
            "key_up_when" => {
                from.key_up_when_all = match v.as_str() {
                    Some("any") => false,
                    Some("all") => true,
                    _ => return err(&p, "must be any or all"),
                };
            }
            "to_after_key_up" => from.to_after_key_up = to_list(cx, Some(v), &p)?,
            _ => {}
        }
    }
    Ok(())
}

/// `to` lists: an array of event objects (a single object is accepted, as older
/// `simple_modifications` wrote it).
fn to_list(cx: &mut Ctx, value: Option<&Value>, path: &str) -> Result<Vec<ToEvent>> {
    let Some(value) = value else {
        return Ok(vec![]);
    };
    let single;
    let list: &[Value] = match value {
        Value::Array(a) => a,
        Value::Object(_) => {
            single = [value.clone()];
            &single
        }
        _ => return err(path, "must be an array of events"),
    };
    let mut out = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let p = format!("{path}[{i}]");
        if let Some(event) = to_event(cx, v, &p)? {
            out.push(event);
        }
    }
    Ok(out)
}

fn to_event(cx: &mut Ctx, value: &Value, path: &str) -> Result<Option<ToEvent>> {
    let Some(obj) = value.as_object() else {
        return err(path, "must be an object");
    };
    if let Some(key) = event_key(obj, path)? {
        let FromKey::Key(key) = key else {
            return err(path, "`any` cannot be used in `to`");
        };
        return Ok(Some(ToEvent::Key {
            key,
            modifiers: mod_list(obj.get("modifiers"), &format!("{path}.modifiers"))?,
            repeat: obj.get("repeat").and_then(Value::as_bool).unwrap_or(true),
            hold_down_ms: obj
                .get("hold_down_milliseconds")
                .or_else(|| obj.get("held_down_milliseconds"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
        }));
    }
    if let Some(v) = obj.get("shell_command") {
        return match v.as_str() {
            Some(s) => Ok(Some(ToEvent::Shell(s.to_string()))),
            None => err(&format!("{path}.shell_command"), "must be a string"),
        };
    }
    if let Some(v) = obj.get("set_variable") {
        return set_variable(v, &format!("{path}.set_variable")).map(Some);
    }
    if let Some(v) = obj.get("set_notification_message") {
        let p = format!("{path}.set_notification_message");
        let (Some(id), Some(text)) = (
            v.get("id").and_then(Value::as_str),
            v.get("text").and_then(Value::as_str),
        ) else {
            return err(&p, "needs string `id` and `text`");
        };
        return Ok(Some(ToEvent::Notification {
            id: id.to_string(),
            text: text.to_string(),
        }));
    }
    if let Some(v) = obj.get("mouse_key") {
        let num = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        return Ok(Some(ToEvent::MouseKey(MouseKey {
            x: num("x"),
            y: num("y"),
            vertical_wheel: num("vertical_wheel"),
            horizontal_wheel: num("horizontal_wheel"),
            speed_multiplier: v
                .get("speed_multiplier")
                .and_then(Value::as_f64)
                .unwrap_or(1.0),
        })));
    }
    if let Some(v) = obj.get("sticky_modifier") {
        return sticky(v, &format!("{path}.sticky_modifier")).map(Some);
    }
    if let Some(v) = obj.get("software_function") {
        return software(cx, v, &format!("{path}.software_function"));
    }
    if let Some(v) = obj.get("select_input_source") {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        return Ok(Some(ToEvent::SelectInputSource(InputSourceSpec {
            language: s("language"),
            input_source_id: s("input_source_id"),
            input_mode_id: s("input_mode_id"),
        })));
    }
    for unsupported in [
        "set_caps_lock_led",
        "send_user_command",
        "generic_desktop",
        "logitech_hidpp_button",
        "from_event",
    ] {
        if obj.contains_key(unsupported) {
            cx.warn(
                path,
                format!("`{unsupported}` events are not supported; dropped"),
            );
            return Ok(None);
        }
    }
    if obj
        .keys()
        .all(|k| matches!(k.as_str(), "description" | "halt" | "lazy" | "conditions"))
    {
        return Ok(None);
    }
    err(path, "unknown event type")
}

fn set_variable(v: &Value, path: &str) -> Result<ToEvent> {
    let Some(obj) = v.as_object() else {
        return err(path, "must be an object");
    };
    let Some(name) = obj.get("name").and_then(Value::as_str) else {
        return err(path, "`name` is required");
    };
    if obj.contains_key("expression") || obj.contains_key("key_up_expression") {
        return err(path, "expressions are not supported; use `value`");
    }
    let kind = obj.get("type").and_then(Value::as_str).unwrap_or("set");
    let op = |value: Option<&Value>| -> Result<Option<VarOp>> {
        let Some(value) = value else {
            return Ok(None);
        };
        match kind {
            "set" => Ok(Some(VarOp::Set(var_value(value, path)?))),
            "add" => match value.as_i64() {
                Some(n) => Ok(Some(VarOp::Add(n))),
                None => err(path, "`add` needs an integer value"),
            },
            "unset" => Ok(Some(VarOp::Unset)),
            other => err(path, format!("unknown type `{other}`")),
        }
    };
    let on_down = if kind == "unset" {
        Some(VarOp::Unset)
    } else {
        op(obj.get("value"))?
    };
    let on_up = match obj.get("key_up_value") {
        Some(Value::String(s)) if s == "unset" => Some(VarOp::Unset),
        other => op(other)?,
    };
    if on_down.is_none() && on_up.is_none() {
        return err(path, "needs `value` or `key_up_value`");
    }
    Ok(ToEvent::SetVariable {
        name: name.to_string(),
        on_down,
        on_up,
    })
}

fn var_value(v: &Value, path: &str) -> Result<Value> {
    match v {
        Value::Bool(_) | Value::String(_) => Ok(v.clone()),
        Value::Number(n) if n.is_i64() => Ok(v.clone()),
        _ => err(
            path,
            "variable values must be integers, booleans or strings",
        ),
    }
}

fn sticky(v: &Value, path: &str) -> Result<ToEvent> {
    let Some(obj) = v.as_object().filter(|o| o.len() == 1) else {
        return err(path, "must be {\"<modifier>\": \"on|off|toggle\"}");
    };
    let (name, state) = obj
        .iter()
        .next()
        .map_or(("", &Value::Null), |(k, v)| (k.as_str(), v));
    let Some(modifier) = ModName::parse(name).filter(|m| m.key().is_some()) else {
        return err(path, format!("unknown modifier `{name}`"));
    };
    let state = match state.as_str() {
        Some("on") => StickyState::On,
        Some("off") => StickyState::Off,
        Some("toggle") => StickyState::Toggle,
        _ => return err(path, "state must be on, off or toggle"),
    };
    Ok(ToEvent::Sticky { modifier, state })
}

fn software(cx: &mut Ctx, v: &Value, path: &str) -> Result<Option<ToEvent>> {
    let Some(obj) = v.as_object().filter(|o| o.len() == 1) else {
        return err(path, "must hold exactly one function");
    };
    let Some((name, arg)) = obj.iter().next() else {
        return Ok(None);
    };
    let num = |k: &str| arg.get(k).and_then(Value::as_f64);
    let function = match name.as_str() {
        "set_mouse_cursor_position" => {
            let (Some(x), Some(y)) = (num("x"), num("y")) else {
                return err(path, "set_mouse_cursor_position needs x and y");
            };
            Software::SetCursor {
                x,
                y,
                screen: arg.get("screen").and_then(Value::as_u64).map(|s| s as u32),
            }
        }
        "cg_event_double_click" => Software::DoubleClick {
            button: arg
                .get("button")
                .and_then(Value::as_u64)
                .map_or(1, |b| b as u16 + 1),
        },
        "iokit_power_management_sleep_system" => Software::SleepSystem {
            delay_ms: arg
                .get("delay_milliseconds")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        },
        "open_application" => {
            if let Some(id) = arg.get("bundle_identifier").and_then(Value::as_str) {
                Software::OpenApplication(OpenTarget::BundleId(id.to_string()))
            } else if let Some(p) = arg.get("file_path").and_then(Value::as_str) {
                Software::OpenApplication(OpenTarget::Path(p.to_string()))
            } else {
                cx.warn(
                    path,
                    "open_application needs bundle_identifier or file_path; dropped",
                );
                return Ok(None);
            }
        }
        other => {
            cx.warn(
                path,
                format!("software function `{other}` is not supported; dropped"),
            );
            return Ok(None);
        }
    };
    Ok(Some(ToEvent::Software(function)))
}

fn regexes(value: Option<&Value>, path: &str) -> Result<Vec<Regex>> {
    let Some(list) = value.and_then(Value::as_array) else {
        return Ok(vec![]);
    };
    list.iter()
        .map(|v| {
            let s = v.as_str().unwrap_or_default();
            Regex::new(s).or_else(|e| err(path, format!("bad regex `{s}`: {e}")))
        })
        .collect()
}

fn opt_regex(v: &Value, key: &str, path: &str) -> Result<Option<Regex>> {
    match v.get(key).and_then(Value::as_str) {
        Some(s) => Regex::new(s)
            .map(Some)
            .or_else(|e| err(path, format!("bad regex `{s}`: {e}"))),
        None => Ok(None),
    }
}

fn conditions(cx: &mut Ctx, value: Option<&Value>, path: &str) -> Result<Vec<Condition>> {
    let Some(list) = value else {
        return Ok(vec![]);
    };
    let Some(list) = list.as_array() else {
        return err(path, "must be an array");
    };
    let mut out = Vec::new();
    for (i, c) in list.iter().enumerate() {
        let p = format!("{path}[{i}]");
        let Some(kind) = c.get("type").and_then(Value::as_str) else {
            return err(&p, "`type` is required");
        };
        let negate = kind.ends_with("_unless");
        let condition = match kind {
            "frontmost_application_if" | "frontmost_application_unless" => {
                Condition::FrontmostApplication {
                    negate,
                    bundle_ids: regexes(c.get("bundle_identifiers"), &p)?,
                    file_paths: regexes(c.get("file_paths"), &p)?,
                }
            }
            "device_if" | "device_unless" | "device_exists_if" | "device_exists_unless" => {
                cx.warn(
                    &p,
                    "device identity is not available from the OS event stream on this backend: \
                     device_if / device_exists_if never match, device_unless / device_exists_unless always match",
                );
                Condition::Device {
                    negate,
                    exists: kind.starts_with("device_exists"),
                    ids: device_ids(c.get("identifiers")),
                }
            }
            "keyboard_type_if" | "keyboard_type_unless" => Condition::KeyboardType {
                negate,
                types: c
                    .get("keyboard_types")
                    .and_then(Value::as_array)
                    .map_or(&[][..], Vec::as_slice)
                    .iter()
                    .filter_map(|t| match t.as_str() {
                        Some("ansi") => Some(KeyboardType::Ansi),
                        Some("iso") => Some(KeyboardType::Iso),
                        Some("jis") => Some(KeyboardType::Jis),
                        _ => None,
                    })
                    .collect(),
            },
            "input_source_if" | "input_source_unless" => {
                let mut sources = Vec::new();
                for s in c
                    .get("input_sources")
                    .and_then(Value::as_array)
                    .map_or(&[][..], Vec::as_slice)
                {
                    sources.push(InputSourceMatcher {
                        language: opt_regex(s, "language", &p)?,
                        input_source_id: opt_regex(s, "input_source_id", &p)?,
                        input_mode_id: opt_regex(s, "input_mode_id", &p)?,
                    });
                }
                Condition::InputSource { negate, sources }
            }
            "variable_if" | "variable_unless" => {
                let Some(name) = c.get("name").and_then(Value::as_str) else {
                    return err(&p, "`name` is required");
                };
                let value = c.get("value").cloned().unwrap_or(Value::from(0));
                Condition::Variable {
                    negate,
                    name: name.to_string(),
                    value: var_value(&value, &p)?,
                }
            }
            "event_changed_if" | "event_changed_unless" => Condition::EventChanged {
                negate,
                value: c.get("value").and_then(Value::as_bool).unwrap_or(true),
            },
            other => {
                return err(&p, format!("unsupported condition type `{other}`"));
            }
        };
        out.push(condition);
    }
    Ok(out)
}

fn device_ids(value: Option<&Value>) -> Vec<DeviceId> {
    value
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|d| {
            let n = |k: &str| d.get(k).and_then(Value::as_u64).map(|n| n as u32);
            let b = |k: &str| d.get(k).and_then(Value::as_bool);
            DeviceId {
                vendor_id: n("vendor_id"),
                product_id: n("product_id"),
                location_id: n("location_id"),
                is_keyboard: b("is_keyboard"),
                is_pointing_device: b("is_pointing_device"),
            }
        })
        .collect()
}
