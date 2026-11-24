//! The remapping engine: a deterministic state machine over key events and a millisecond clock.
//!
//! Like Karabiner-Elements it is a pipeline of manipulator stages (simple modifications ->
//! complex modifications -> Fn function keys). Inside one stage the first manipulator whose
//! `from`, modifiers and conditions match wins; the events it produces continue to the next
//! stage, and modifiers are matched against what the stage has *output* so far, so a rule can
//! build on an earlier rule's output. The last stage's events are posted by the backend.
//!
//! No OS access, no threads: everything the engine wants done is returned as
//! [`openwindow_platform::InputAction`]s (synthetic input) or [`HostAction`]s (processes etc.).

use crate::compile::{
    Basic, Compiled, Condition, FromKey, FromMods, InputSourceSpec, KeyOrder, Manipulator,
    MotionToScroll, MouseKey, OpenTarget, Software, StickyState, ToEvent, VarOp,
};
use crate::keys::{is_modifier_key, ModName};
use openwindow_platform::{
    AppInfo, Handled, InputAction, InputEvent, InputSourceInfo, Key, KeyKind, KeyboardType,
    ModFlags,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Mouse-key counts are per 20 ms tick, divided by this to get pixels / wheel lines.
const MOUSE_KEY_DIVISOR: f64 = 128.0;
const MOUSE_KEY_INTERVAL_MS: u64 = 20;
/// Holding Left Shift + Right Shift + Left Control + Right Control this long disables the engine.
pub const EMERGENCY_HOLD_MS: u64 = 3000;

/// Work that is not input synthesis; the service runs it off the event thread.
#[derive(Debug, Clone, PartialEq)]
pub enum HostAction {
    Shell(String),
    Notification { id: String, text: String },
    OpenApplication(OpenTarget),
    SleepSystem { delay_ms: u64 },
    SelectInputSource(InputSourceSpec),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Output {
    pub handled: Handled,
    pub host: Vec<HostAction>,
}

/// What conditions can ask about the desktop.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub frontmost: Option<AppInfo>,
    pub input_source: Option<InputSourceInfo>,
    pub keyboard_type: Option<KeyboardType>,
}

#[derive(Debug, Clone)]
enum Ev {
    Key {
        key: Key,
        down: bool,
        repeat: bool,
        /// Produced or altered by an earlier manipulator (`event_changed_if`).
        changed: bool,
    },
    Action(InputAction),
}

struct Env {
    vars: HashMap<String, Value>,
    ctx: Context,
    host: Vec<HostAction>,
    sticky: Vec<(ModName, StickyState)>,
    now: u64,
}

fn apply_var(vars: &mut HashMap<String, Value>, name: &str, op: &VarOp) {
    match op {
        VarOp::Set(v) => {
            vars.insert(name.to_string(), v.clone());
        }
        VarOp::Add(n) => {
            let current = vars.get(name).and_then(Value::as_i64).unwrap_or(0);
            vars.insert(name.to_string(), Value::from(current.saturating_add(*n)));
        }
        VarOp::Unset => {
            vars.remove(name);
        }
    }
}

fn conditions_ok(conditions: &[Condition], env: &Env, changed: bool) -> bool {
    conditions.iter().all(|c| condition_ok(c, env, changed))
}

fn condition_ok(condition: &Condition, env: &Env, changed: bool) -> bool {
    match condition {
        Condition::FrontmostApplication {
            negate,
            bundle_ids,
            file_paths,
        } => {
            let matched = env.ctx.frontmost.as_ref().is_some_and(|app| {
                let bundle = app.bundle_id.as_deref().unwrap_or("");
                let path = app.path.as_deref().unwrap_or("");
                bundle_ids.iter().any(|r| r.is_match(bundle))
                    || file_paths.iter().any(|r| r.is_match(path))
            });
            matched != *negate
        }
        // No device identity is available: see the warning emitted at compile time.
        Condition::Device { negate, .. } => *negate,
        Condition::KeyboardType { negate, types } => {
            let matched = env.ctx.keyboard_type.is_some_and(|t| types.contains(&t));
            matched != *negate
        }
        Condition::InputSource { negate, sources } => {
            let matched = env.ctx.input_source.as_ref().is_some_and(|current| {
                sources.iter().any(|s| {
                    let field = |r: &Option<regex::Regex>, v: Option<&str>| {
                        r.as_ref()
                            .map_or(true, |r| v.is_some_and(|v| r.is_match(v)))
                    };
                    field(&s.input_source_id, current.id.as_deref())
                        && field(&s.input_mode_id, current.mode_id.as_deref())
                        && s.language
                            .as_ref()
                            .map_or(true, |r| current.languages.iter().any(|l| r.is_match(l)))
                })
            });
            matched != *negate
        }
        Condition::Variable {
            negate,
            name,
            value,
        } => {
            let current = env.vars.get(name).cloned().unwrap_or(Value::from(0));
            (current == *value) != *negate
        }
        Condition::EventChanged { negate, value } => (changed == *value) != *negate,
    }
}

/// Output keys a manipulation leaves pressed until its `from` key goes up.
#[derive(Default)]
struct Hold {
    keys: Vec<Key>,
    pressed_mods: Vec<Key>,
    repeat_key: Option<Key>,
    var_up: Vec<(String, VarOp)>,
    mouse: Vec<MouseKey>,
}

struct Active {
    id: u64,
    manip: usize,
    keys_down: Vec<Key>,
    /// Modifiers released from the output for the duration of the manipulation.
    stripped: Vec<Key>,
    down_ms: u64,
    alone: bool,
    held_deadline: Option<u64>,
    hold: Hold,
}

/// Events pressed for a key that `to_if_other_key_pressed` took over.
struct OtherHeld {
    key: Key,
    owner: u64,
    hold: Hold,
}

struct Pending {
    key: Key,
    changed: bool,
    deadline: u64,
}

struct Delayed {
    due: u64,
    invoked: Vec<ToEvent>,
    canceled: Vec<ToEvent>,
}

/// `hold_down_milliseconds`: release, then continue with the remaining events.
struct Script {
    due: u64,
    release: Vec<Key>,
    rest: Vec<ToEvent>,
}

struct Stage {
    manips: Arc<Vec<Manipulator>>,
    /// Modifiers held in what this stage *receives*: rules are matched against these.
    in_mods: HashSet<Key>,
    /// Modifiers held in what this stage has output so far.
    out_mods: HashSet<Key>,
    actives: Vec<Active>,
    others: Vec<OtherHeld>,
    pending: Vec<Pending>,
    delayed: Vec<Delayed>,
    scripts: Vec<Script>,
    /// Keys of a finished simultaneous manipulation whose `up` is still to come.
    swallow_up: HashSet<Key>,
    next_id: u64,
    mouse_acc: [f64; 4],
    mouse_last_ms: u64,
    scroll_acc: [f64; 2],
}

impl Stage {
    fn new(manips: Vec<Manipulator>) -> Self {
        Self {
            manips: Arc::new(manips),
            in_mods: HashSet::new(),
            out_mods: HashSet::new(),
            actives: Vec::new(),
            others: Vec::new(),
            pending: Vec::new(),
            delayed: Vec::new(),
            scripts: Vec::new(),
            swallow_up: HashSet::new(),
            next_id: 1,
            mouse_acc: [0.0; 4],
            mouse_last_ms: 0,
            scroll_acc: [0.0; 2],
        }
    }

    fn emit(&mut self, out: &mut Vec<Ev>, key: Key, down: bool, repeat: bool, changed: bool) {
        if is_modifier_key(key) {
            if down {
                self.out_mods.insert(key);
            } else {
                self.out_mods.remove(&key);
            }
        }
        out.push(Ev::Key {
            key,
            down,
            repeat,
            changed,
        });
    }

    /// Input modifiers that satisfy `mods`; `None` when a held modifier is neither mandatory
    /// nor allowed by `optional`, or a mandatory one is missing.
    fn test_mods(&self, mods: &FromMods) -> Option<Vec<Key>> {
        let held: Vec<Key> = self.in_mods.iter().copied().collect();
        let mut used: Vec<Key> = Vec::new();
        for m in mods.mandatory.iter().filter(|m| **m != ModName::Any) {
            let key = held
                .iter()
                .find(|h| m.keys().contains(h) && !used.contains(h))?;
            used.push(*key);
        }
        let any = mods.optional.contains(&ModName::Any);
        for h in held.iter().filter(|h| !used.contains(h)) {
            if !any && !mods.optional.iter().any(|o| o.keys().contains(h)) {
                return None;
            }
        }
        Some(used)
    }

    fn release_hold(&mut self, env: &mut Env, out: &mut Vec<Ev>, hold: Hold) {
        for key in hold.keys.into_iter().rev() {
            self.emit(out, key, false, false, true);
        }
        for key in hold.pressed_mods.into_iter().rev() {
            self.emit(out, key, false, false, true);
        }
        for (name, op) in &hold.var_up {
            apply_var(&mut env.vars, name, op);
        }
    }

    fn send(
        &mut self,
        env: &mut Env,
        out: &mut Vec<Ev>,
        events: &[ToEvent],
        mut hold: Option<&mut Hold>,
    ) {
        for (i, event) in events.iter().enumerate() {
            let last = i + 1 == events.len();
            match event {
                ToEvent::Key {
                    key,
                    modifiers,
                    repeat,
                    hold_down_ms,
                } => {
                    if key.kind == KeyKind::Keyboard && key.code == 0 {
                        continue; // vk_none
                    }
                    let mut pressed = Vec::new();
                    for m in modifiers {
                        if let Some(mk) = m.key().filter(|mk| !self.out_mods.contains(mk)) {
                            self.emit(out, mk, true, false, true);
                            pressed.push(mk);
                        }
                    }
                    self.emit(out, *key, true, false, true);
                    if let (Some(h), true) = (hold.as_deref_mut(), last) {
                        h.keys.push(*key);
                        h.pressed_mods.extend(pressed);
                        if *repeat && !is_modifier_key(*key) {
                            h.repeat_key = Some(*key);
                        }
                        continue;
                    }
                    let mut release = vec![*key];
                    release.extend(pressed.into_iter().rev());
                    if *hold_down_ms > 0 && !last {
                        self.scripts.push(Script {
                            due: env.now + hold_down_ms,
                            release,
                            rest: events[i + 1..].to_vec(),
                        });
                        return;
                    }
                    for k in release {
                        self.emit(out, k, false, false, true);
                    }
                }
                ToEvent::SetVariable {
                    name,
                    on_down,
                    on_up,
                } => {
                    if let Some(op) = on_down {
                        apply_var(&mut env.vars, name, op);
                    }
                    if let Some(op) = on_up {
                        match hold.as_deref_mut() {
                            Some(h) => h.var_up.push((name.clone(), op.clone())),
                            None => apply_var(&mut env.vars, name, op),
                        }
                    }
                }
                ToEvent::Shell(command) => env.host.push(HostAction::Shell(command.clone())),
                ToEvent::Notification { id, text } => env.host.push(HostAction::Notification {
                    id: id.clone(),
                    text: text.clone(),
                }),
                ToEvent::SelectInputSource(spec) => {
                    env.host.push(HostAction::SelectInputSource(spec.clone()));
                }
                ToEvent::MouseKey(mouse) => match hold.as_deref_mut() {
                    Some(h) => h.mouse.push(mouse.clone()),
                    None => out.push(Ev::Action(mouse_step(mouse, 1.0))),
                },
                ToEvent::Sticky { modifier, state } => env.sticky.push((*modifier, *state)),
                ToEvent::Software(function) => match function {
                    Software::SetCursor { x, y, screen } => {
                        out.push(Ev::Action(InputAction::SetCursor {
                            x: *x,
                            y: *y,
                            screen: *screen,
                        }));
                    }
                    Software::DoubleClick { button } => {
                        out.push(Ev::Action(InputAction::DoubleClick { button: *button }));
                    }
                    Software::SleepSystem { delay_ms } => {
                        env.host.push(HostAction::SleepSystem {
                            delay_ms: *delay_ms,
                        });
                    }
                    Software::OpenApplication(target) => {
                        env.host.push(HostAction::OpenApplication(target.clone()));
                    }
                },
            }
        }
    }

    /// Releases `modifiers` that a manipulation must not output, remembering them.
    fn strip(&mut self, out: &mut Vec<Ev>, keys: Vec<Key>) -> Vec<Key> {
        for key in &keys {
            self.emit(out, *key, false, false, true);
        }
        keys
    }

    fn restore(&mut self, out: &mut Vec<Ev>, keys: &[Key]) {
        for key in keys {
            self.emit(out, *key, true, false, true);
        }
    }

    fn start(
        &mut self,
        env: &mut Env,
        out: &mut Vec<Ev>,
        manip: usize,
        keys: Vec<Key>,
        mandatory: Vec<Key>,
    ) {
        let manips = Arc::clone(&self.manips);
        let Manipulator::Basic(b) = &manips[manip] else {
            return;
        };
        let stripped = self.strip(out, mandatory);
        let mut hold = Hold::default();
        self.send(env, out, &b.to, Some(&mut hold));
        let id = self.next_id;
        self.next_id += 1;
        if !b.to_delayed_invoked.is_empty() || !b.to_delayed_canceled.is_empty() {
            self.delayed.push(Delayed {
                due: env.now + b.params.to_delayed_action_delay_ms,
                invoked: b.to_delayed_invoked.clone(),
                canceled: b.to_delayed_canceled.clone(),
            });
        }
        self.actives.push(Active {
            id,
            manip,
            keys_down: keys,
            stripped,
            down_ms: env.now,
            alone: true,
            held_deadline: (!b.to_if_held_down.is_empty())
                .then(|| env.now + b.params.to_if_held_down_threshold_ms),
            hold,
        });
    }

    fn finish(&mut self, env: &mut Env, out: &mut Vec<Ev>, index: usize) {
        let mut active = self.actives.remove(index);
        let manips = Arc::clone(&self.manips);
        let Manipulator::Basic(b) = &manips[active.manip] else {
            return;
        };
        // The events of the other key this manipulation took over end with it.
        let (mine, rest): (Vec<_>, Vec<_>) =
            self.others.drain(..).partition(|o| o.owner == active.id);
        self.others = rest;
        for other in mine {
            self.swallow_up.insert(other.key);
            self.release_hold(env, out, other.hold);
        }
        let hold = std::mem::take(&mut active.hold);
        self.release_hold(env, out, hold);
        if active.alone
            && !b.to_if_alone.is_empty()
            && env.now.saturating_sub(active.down_ms) < b.params.to_if_alone_timeout_ms
        {
            self.send(env, out, &b.to_if_alone, None);
        }
        if !b.to_after_key_up.is_empty() {
            self.send(env, out, &b.to_after_key_up, None);
        }
        if !b.from.to_after_key_up.is_empty() {
            self.send(env, out, &b.from.to_after_key_up, None);
        }
        self.restore(out, &active.stripped);
        self.swallow_up.extend(active.keys_down.iter().copied());
    }

    fn key_up(&mut self, env: &mut Env, out: &mut Vec<Ev>, key: Key, changed: bool) {
        self.flush_pending(env, out);
        if let Some(i) = self.others.iter().position(|o| o.key == key) {
            let other = self.others.remove(i);
            self.release_hold(env, out, other.hold);
            return;
        }
        if let Some(i) = self.actives.iter().position(|a| a.keys_down.contains(&key)) {
            self.actives[i].keys_down.retain(|k| *k != key);
            let manips = Arc::clone(&self.manips);
            let all = matches!(&manips[self.actives[i].manip], Manipulator::Basic(b) if b.from.key_up_when_all);
            if all && !self.actives[i].keys_down.is_empty() {
                return;
            }
            self.finish(env, out, i);
            // The key that ended it is accounted for; later ups of its partners are swallowed.
            self.swallow_up.remove(&key);
            return;
        }
        if self.swallow_up.remove(&key) {
            return;
        }
        // A modifier an active manipulation stripped is physically released: nothing to restore.
        for active in &mut self.actives {
            if let Some(i) = active.stripped.iter().position(|k| *k == key) {
                active.stripped.remove(i);
                return;
            }
        }
        self.emit(out, key, false, false, changed);
    }

    fn cancel_on_other_key(&mut self, env: &mut Env, out: &mut Vec<Ev>, key: Key) -> bool {
        for delayed in std::mem::take(&mut self.delayed) {
            self.send(env, out, &delayed.canceled, None);
        }
        for active in &mut self.actives {
            active.alone = false;
            active.held_deadline = None;
        }
        self.take_over_by_other_key(env, out, key)
    }

    /// `to_if_other_key_pressed`: `key` pressed while a manipulation is held replaces what the
    /// held key output with the entry's events, which `key`'s release ends.
    fn take_over_by_other_key(&mut self, env: &mut Env, out: &mut Vec<Ev>, key: Key) -> bool {
        let manips = Arc::clone(&self.manips);
        for i in 0..self.actives.len() {
            let Manipulator::Basic(b) = &manips[self.actives[i].manip] else {
                continue;
            };
            let owner = self.actives[i].id;
            if b.to_if_other_key_pressed.is_empty() || self.others.iter().any(|o| o.owner == owner)
            {
                continue;
            }
            // Modifiers already held (including the held key itself) never block the other key.
            let Some(entry) = b.to_if_other_key_pressed.iter().find(|e| {
                e.keys.iter().any(|(fk, mods)| {
                    let mut mods = mods.clone();
                    mods.optional.push(ModName::Any);
                    fk.matches(key) && self.test_mods(&mods).is_some()
                })
            }) else {
                continue;
            };
            let previous = std::mem::take(&mut self.actives[i].hold);
            self.release_hold(env, out, previous);
            let mut hold = Hold::default();
            self.send(env, out, &entry.to, Some(&mut hold));
            self.others.push(OtherHeld { key, owner, hold });
            return true;
        }
        false
    }

    /// Simultaneous manipulations: returns `true` when `key` was consumed (started one, or is
    /// buffered waiting for its partners).
    fn try_simultaneous(
        &mut self,
        env: &mut Env,
        out: &mut Vec<Ev>,
        key: Key,
        changed: bool,
    ) -> bool {
        let manips = Arc::clone(&self.manips);
        let mut candidate: Vec<Key> = self.pending.iter().map(|p| p.key).collect();
        candidate.push(key);
        let mut wait = None;
        for (i, m) in manips.iter().enumerate() {
            let Manipulator::Basic(b) = m else { continue };
            if !b.from.simultaneous || !conditions_ok(&b.conditions, env, changed) {
                continue;
            }
            let Some(order) = assign_keys(&b.from.keys, &candidate) else {
                continue;
            };
            if order.len() == b.from.keys.len() {
                if !order_ok(b, &candidate, &order) {
                    continue;
                }
                let Some(mandatory) = self.test_mods(&b.from.mods) else {
                    continue;
                };
                self.pending.clear();
                self.start(env, out, i, candidate, mandatory);
                return true;
            }
            let deadline = env.now + b.params.simultaneous_threshold_ms;
            wait = Some(wait.map_or(deadline, |w: u64| w.max(deadline)));
        }
        match wait {
            Some(deadline) => {
                self.pending.push(Pending {
                    key,
                    changed,
                    deadline,
                });
                true
            }
            None => false,
        }
    }

    fn flush_pending(&mut self, env: &mut Env, out: &mut Vec<Ev>) {
        for pending in std::mem::take(&mut self.pending) {
            self.key_down_inner(env, out, pending.key, pending.changed, false);
        }
    }

    fn expire_pending(&mut self, env: &mut Env, out: &mut Vec<Ev>) {
        if self.pending.first().is_some_and(|p| p.deadline <= env.now) {
            self.flush_pending(env, out);
        }
    }

    fn key_down(&mut self, env: &mut Env, out: &mut Vec<Ev>, key: Key, changed: bool) {
        self.expire_pending(env, out);
        let manips = Arc::clone(&self.manips);
        let interrupting = manips.iter().any(|m| {
            matches!(m, Manipulator::Basic(b) if b.from.simultaneous
                && b.from.detect_key_down_uninterruptedly
                && !self.pending.is_empty()
                && !b.from.keys.iter().any(|k| k.matches(key)))
        });
        if interrupting {
            self.flush_pending(env, out);
        }
        self.key_down_inner(env, out, key, changed, true);
    }

    fn key_down_inner(
        &mut self,
        env: &mut Env,
        out: &mut Vec<Ev>,
        key: Key,
        changed: bool,
        defer_ok: bool,
    ) {
        if self.cancel_on_other_key(env, out, key) {
            return;
        }
        if defer_ok && self.try_simultaneous(env, out, key, changed) {
            return;
        }
        let manips = Arc::clone(&self.manips);
        for (i, m) in manips.iter().enumerate() {
            let Manipulator::Basic(b) = m else { continue };
            if b.from.simultaneous
                || !b.from.keys[0].matches(key)
                || !conditions_ok(&b.conditions, env, changed)
            {
                continue;
            }
            if let Some(mandatory) = self.test_mods(&b.from.mods) {
                self.start(env, out, i, vec![key], mandatory);
                return;
            }
        }
        self.emit(out, key, true, false, changed);
    }

    fn process(&mut self, env: &mut Env, ev: Ev, out: &mut Vec<Ev>) {
        let Ev::Key {
            key,
            down,
            repeat,
            changed,
        } = ev
        else {
            out.push(ev);
            return;
        };
        // A key is not part of the modifier state its own press is matched against.
        if !down {
            self.in_mods.remove(&key);
            self.key_up(env, out, key, changed);
        } else if repeat {
            self.key_repeat(out, key, changed);
        } else {
            self.key_down(env, out, key, changed);
        }
        if down && !repeat && is_modifier_key(key) {
            self.in_mods.insert(key);
        }
    }

    fn key_repeat(&mut self, out: &mut Vec<Ev>, key: Key, changed: bool) {
        let repeat_key = self
            .others
            .iter()
            .find(|o| o.key == key)
            .map(|o| o.hold.repeat_key)
            .or_else(|| {
                self.actives
                    .iter()
                    .find(|a| a.keys_down.contains(&key))
                    .map(|a| a.hold.repeat_key)
            });
        match repeat_key {
            Some(Some(k)) => out.push(Ev::Key {
                key: k,
                down: true,
                repeat: true,
                changed: true,
            }),
            Some(None) => {}
            None if self.pending.iter().any(|p| p.key == key) => {}
            None => out.push(Ev::Key {
                key,
                down: true,
                repeat: true,
                changed,
            }),
        }
    }

    /// Timers; the returned events continue down the pipeline.
    fn tick(&mut self, env: &mut Env, out: &mut Vec<Ev>) {
        self.expire_pending(env, out);
        let manips = Arc::clone(&self.manips);
        for i in 0..self.actives.len() {
            let due = self.actives[i]
                .held_deadline
                .is_some_and(|deadline| deadline <= env.now);
            if !due {
                continue;
            }
            self.actives[i].held_deadline = None;
            self.actives[i].alone = false;
            let Manipulator::Basic(b) = &manips[self.actives[i].manip] else {
                continue;
            };
            let previous = std::mem::take(&mut self.actives[i].hold);
            self.release_hold(env, out, previous);
            let mut hold = Hold::default();
            self.send(env, out, &b.to_if_held_down, Some(&mut hold));
            self.actives[i].hold = hold;
        }
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.delayed)
            .into_iter()
            .partition(|d| d.due <= env.now);
        self.delayed = later;
        for delayed in due {
            self.send(env, out, &delayed.invoked, None);
        }
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.scripts)
            .into_iter()
            .partition(|s| s.due <= env.now);
        self.scripts = later;
        for script in due {
            for key in script.release {
                self.emit(out, key, false, false, true);
            }
            self.send(env, out, &script.rest, None);
        }
        self.tick_mouse_keys(env, out);
    }

    fn tick_mouse_keys(&mut self, env: &Env, out: &mut Vec<Ev>) {
        let holds = self
            .actives
            .iter()
            .map(|a| &a.hold)
            .chain(self.others.iter().map(|o| &o.hold));
        let mut total = [0.0f64; 4];
        let mut any = false;
        for mouse in holds.flat_map(|h| h.mouse.iter()) {
            any = true;
            let m = mouse.speed_multiplier;
            total[0] += mouse.x * m;
            total[1] += mouse.y * m;
            total[2] += mouse.vertical_wheel * m;
            total[3] += mouse.horizontal_wheel * m;
        }
        if !any {
            self.mouse_last_ms = env.now;
            self.mouse_acc = [0.0; 4];
            return;
        }
        while env.now.saturating_sub(self.mouse_last_ms) >= MOUSE_KEY_INTERVAL_MS {
            self.mouse_last_ms += MOUSE_KEY_INTERVAL_MS;
            for (acc, value) in self.mouse_acc.iter_mut().zip(total) {
                *acc += value / MOUSE_KEY_DIVISOR;
            }
            let take = |v: &mut f64| {
                let whole = v.trunc();
                *v -= whole;
                whole as i32
            };
            let [x, y, v, h] = &mut self.mouse_acc;
            let action = InputAction::Pointer {
                dx: take(x),
                dy: take(y),
                vertical: take(v),
                horizontal: take(h),
            };
            if !matches!(
                action,
                InputAction::Pointer {
                    dx: 0,
                    dy: 0,
                    vertical: 0,
                    horizontal: 0
                }
            ) {
                out.push(Ev::Action(action));
            }
        }
    }

    /// Mouse motion becomes scrolling while a `mouse_motion_to_scroll` manipulator matches.
    fn motion(&mut self, env: &Env, dx: i32, dy: i32) -> Option<InputAction> {
        let manips = Arc::clone(&self.manips);
        let active = manips.iter().find_map(|m| match m {
            Manipulator::MotionToScroll(s)
                if conditions_ok(&s.conditions, env, false)
                    && self.test_mods(&s.mods).is_some() =>
            {
                Some(s)
            }
            _ => None,
        })?;
        let MotionToScroll {
            speed_multiplier,
            params,
            ..
        } = active;
        let scale = speed_multiplier * params.mouse_motion_to_scroll_speed / 100.0;
        self.scroll_acc[0] += f64::from(-dy) * scale;
        self.scroll_acc[1] += f64::from(-dx) * scale;
        let whole = |v: &mut f64| {
            let n = v.trunc();
            *v -= n;
            n as i32
        };
        let [v, h] = &mut self.scroll_acc;
        Some(InputAction::Pointer {
            dx: 0,
            dy: 0,
            vertical: whole(v),
            horizontal: whole(h),
        })
    }

    fn release_all(&mut self, env: &mut Env, out: &mut Vec<Ev>) {
        for active in std::mem::take(&mut self.actives) {
            self.release_hold(env, out, active.hold);
        }
        for other in std::mem::take(&mut self.others) {
            self.release_hold(env, out, other.hold);
        }
        self.pending.clear();
        self.delayed.clear();
        self.scripts.clear();
        self.swallow_up.clear();
        self.in_mods.clear();
        let held: Vec<Key> = self.out_mods.iter().copied().collect();
        for key in held {
            self.emit(out, key, false, false, true);
        }
    }
}

fn mouse_step(mouse: &MouseKey, ticks: f64) -> InputAction {
    let scale = mouse.speed_multiplier * ticks / MOUSE_KEY_DIVISOR;
    InputAction::Pointer {
        dx: (mouse.x * scale).round() as i32,
        dy: (mouse.y * scale).round() as i32,
        vertical: (mouse.vertical_wheel * scale).round() as i32,
        horizontal: (mouse.horizontal_wheel * scale).round() as i32,
    }
}

/// Assigns each pressed key to a distinct `from.simultaneous` entry; `None` if some pressed key
/// matches no free entry. The result lists, per pressed key, the entry index.
fn assign_keys(entries: &[FromKey], pressed: &[Key]) -> Option<Vec<usize>> {
    let mut taken = vec![false; entries.len()];
    let mut out = Vec::new();
    for key in pressed {
        let slot = entries
            .iter()
            .enumerate()
            .position(|(i, e)| !taken[i] && e.matches(*key))?;
        taken[slot] = true;
        out.push(slot);
    }
    Some(out)
}

fn order_ok(b: &Basic, _pressed: &[Key], assignment: &[usize]) -> bool {
    match b.from.key_down_order {
        KeyOrder::Insensitive => true,
        KeyOrder::Strict => assignment.windows(2).all(|w| w[0] < w[1]),
        KeyOrder::StrictInverse => assignment.windows(2).all(|w| w[0] > w[1]),
    }
}

/// Physical modifier tracking for the emergency stop.
#[derive(Default)]
struct Emergency {
    down: HashSet<Key>,
    since: Option<u64>,
}

const EMERGENCY_KEYS: [u16; 4] = [0xE0, 0xE1, 0xE4, 0xE5];

impl Emergency {
    fn observe(&mut self, key: Key, down: bool, now: u64) {
        if key.kind != KeyKind::Keyboard || !EMERGENCY_KEYS.contains(&key.code) {
            return;
        }
        if down {
            self.down.insert(key);
        } else {
            self.down.remove(&key);
        }
        self.since = (self.down.len() == EMERGENCY_KEYS.len()).then_some(self.since.unwrap_or(now));
    }

    fn triggered(&self, now: u64) -> bool {
        self.since
            .is_some_and(|since| now.saturating_sub(since) >= EMERGENCY_HOLD_MS)
    }
}

/// Final stage: turns pipeline events into posted actions and tracks the modifier state they
/// carry; also implements sticky modifiers.
#[derive(Default)]
struct Poster {
    mods: HashSet<Key>,
    sticky: Vec<Key>,
    /// Sticky modifiers that are released after the next non-modifier key goes up.
    sticky_release: bool,
}

impl Poster {
    fn flags(&self) -> ModFlags {
        self.mods
            .iter()
            .filter_map(|k| k.modifier())
            .fold(ModFlags::NONE, ModFlags::with)
    }

    fn track(&mut self, key: Key, down: bool) {
        if is_modifier_key(key) {
            if down {
                self.mods.insert(key);
            } else {
                self.mods.remove(&key);
            }
        }
    }

    fn post(&mut self, key: Key, down: bool, repeat: bool, actions: &mut Vec<InputAction>) {
        self.track(key, down);
        actions.push(InputAction::Key {
            key,
            down,
            repeat,
            flags: self.flags(),
        });
    }

    fn sticky(&mut self, modifier: ModName, state: StickyState, actions: &mut Vec<InputAction>) {
        let Some(key) = modifier.key() else { return };
        let on = self.sticky.contains(&key);
        let want = match state {
            StickyState::On => true,
            StickyState::Off => false,
            StickyState::Toggle => !on,
        };
        match (on, want) {
            (false, true) => {
                self.sticky.push(key);
                self.sticky_release = false;
                self.post(key, true, false, actions);
            }
            (true, false) => {
                self.sticky.retain(|k| *k != key);
                self.post(key, false, false, actions);
            }
            _ => {}
        }
    }

    fn event(&mut self, ev: Ev, actions: &mut Vec<InputAction>) {
        match ev {
            Ev::Action(action) => actions.push(action),
            Ev::Key {
                key, down, repeat, ..
            } => {
                let plain = !is_modifier_key(key);
                if plain && !self.sticky.is_empty() {
                    if down {
                        self.sticky_release = true;
                    } else if self.sticky_release {
                        self.post(key, false, repeat, actions);
                        for k in std::mem::take(&mut self.sticky) {
                            self.post(k, false, false, actions);
                        }
                        self.sticky_release = false;
                        return;
                    }
                }
                self.post(key, down, repeat, actions);
            }
        }
    }
}

pub struct Engine {
    stages: Vec<Stage>,
    poster: Poster,
    env: Env,
    emergency: Emergency,
    emergency_fired: bool,
    disabled: bool,
}

impl Engine {
    /// Stages in Karabiner-Elements order: simple modifications, complex modifications,
    /// Fn function keys.
    pub fn new(simple: Compiled, complex: Compiled, fn_keys: Compiled) -> Self {
        Self {
            stages: [simple, complex, fn_keys]
                .into_iter()
                .map(|c| Stage::new(c.manipulators))
                .collect(),
            poster: Poster::default(),
            env: Env {
                vars: HashMap::new(),
                ctx: Context::default(),
                host: Vec::new(),
                sticky: Vec::new(),
                now: 0,
            },
            emergency: Emergency::default(),
            emergency_fired: false,
            disabled: false,
        }
    }

    pub fn set_frontmost(&mut self, app: Option<AppInfo>) {
        self.env.ctx.frontmost = app;
    }

    pub fn set_input_source(&mut self, source: Option<InputSourceInfo>) {
        self.env.ctx.input_source = source;
    }

    pub fn variables(&self) -> &HashMap<String, Value> {
        &self.env.vars
    }

    pub fn set_variable(&mut self, name: &str, value: Option<Value>) {
        match value {
            Some(v) => self.env.vars.insert(name.to_string(), v),
            None => self.env.vars.remove(name),
        };
    }

    /// `true` once (until read) after the emergency chord disabled the engine.
    pub fn take_emergency(&mut self) -> bool {
        std::mem::take(&mut self.emergency_fired)
    }

    pub fn disabled(&self) -> bool {
        self.disabled
    }

    fn run_from(&mut self, first: usize, events: Vec<Ev>, actions: &mut Vec<InputAction>) {
        let mut events = events;
        for stage in self.stages.iter_mut().skip(first) {
            let mut next = Vec::new();
            for ev in events {
                stage.process(&mut self.env, ev, &mut next);
            }
            events = next;
        }
        for ev in events {
            self.poster.event(ev, actions);
        }
    }

    fn finish(&mut self, actions: &mut Vec<InputAction>) -> Output {
        for (modifier, state) in std::mem::take(&mut self.env.sticky) {
            self.poster.sticky(modifier, state, actions);
        }
        Output {
            handled: Handled {
                pass: false,
                flags: self.poster.flags(),
                actions: std::mem::take(actions),
            },
            host: std::mem::take(&mut self.env.host),
        }
    }

    pub fn input(&mut self, event: InputEvent) -> Output {
        self.env.now = event.time_ms;
        if let Some(t) = event.keyboard_type {
            self.env.ctx.keyboard_type = Some(t);
        }
        self.emergency.observe(event.key, event.down, event.time_ms);
        if self.disabled {
            return Output {
                handled: Handled {
                    pass: true,
                    flags: ModFlags::NONE,
                    actions: vec![],
                },
                host: vec![],
            };
        }
        let mut actions = Vec::new();
        let ev = Ev::Key {
            key: event.key,
            down: event.down,
            repeat: event.repeat,
            changed: false,
        };
        self.run_from(0, vec![ev], &mut actions);
        let mut out = self.finish(&mut actions);
        // The pipeline produced exactly the original event: let the OS deliver the original
        // (with the engine's modifier flags) instead of posting a copy.
        if let [InputAction::Key {
            key,
            down,
            repeat,
            flags,
        }] = out.handled.actions.as_slice()
        {
            if *key == event.key && *down == event.down && *repeat == event.repeat {
                out.handled.pass = true;
                out.handled.flags = *flags;
                out.handled.actions.clear();
            }
        }
        out
    }

    /// Mouse motion; consumed (and turned into scrolling) while a motion-to-scroll rule applies.
    pub fn motion(&mut self, dx: i32, dy: i32, now: u64) -> Output {
        self.env.now = now;
        let action = if self.disabled {
            None
        } else {
            self.stages
                .iter_mut()
                .find_map(|s| s.motion(&self.env, dx, dy))
        };
        match action {
            Some(action) => Output {
                handled: Handled {
                    pass: false,
                    flags: self.poster.flags(),
                    actions: vec![action],
                },
                host: vec![],
            },
            None => Output {
                handled: Handled {
                    pass: true,
                    flags: self.poster.flags(),
                    actions: vec![],
                },
                host: vec![],
            },
        }
    }

    /// Timers; call about every 10 ms.
    pub fn tick(&mut self, now: u64) -> Output {
        self.env.now = now;
        if !self.disabled && self.emergency.triggered(now) {
            self.disabled = true;
            self.emergency_fired = true;
            return self.release_all();
        }
        let mut actions = Vec::new();
        if !self.disabled {
            for i in 0..self.stages.len() {
                let mut out = Vec::new();
                self.stages[i].tick(&mut self.env, &mut out);
                if !out.is_empty() {
                    self.run_from(i + 1, out, &mut actions);
                }
            }
        }
        self.finish(&mut actions)
    }

    /// Releases everything the engine holds down (config reload, disable, shutdown).
    pub fn release_all(&mut self) -> Output {
        let mut actions = Vec::new();
        for i in 0..self.stages.len() {
            let mut out = Vec::new();
            self.stages[i].release_all(&mut self.env, &mut out);
            self.run_from(i + 1, out, &mut actions);
        }
        let held: Vec<Key> = self.poster.mods.iter().copied().collect();
        for key in held {
            self.poster.post(key, false, false, &mut actions);
        }
        for key in std::mem::take(&mut self.poster.sticky) {
            self.poster.post(key, false, false, &mut actions);
        }
        self.finish(&mut actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::{compile_fn_function_keys, compile_rules, compile_simple};
    use crate::keys::{key_name, parse_key};
    use serde_json::json;

    fn engine(simple: Value, rules: Value, fn_keys: Value) -> Engine {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        Engine::new(
            compile_simple(&list(&simple), "s").unwrap(),
            compile_rules(&list(&rules), &Value::Null).unwrap(),
            compile_fn_function_keys(&list(&fn_keys)).unwrap(),
        )
    }

    fn rules(manipulators: Value) -> Engine {
        engine(
            json!([]),
            json!([{"manipulators": manipulators}]),
            json!([]),
        )
    }

    fn key(name: &str) -> Key {
        parse_key(KeyKind::Keyboard, name).unwrap()
    }

    fn ev(name: &str, down: bool, at: u64) -> InputEvent {
        InputEvent {
            key: key(name),
            down,
            repeat: false,
            keyboard_type: None,
            time_ms: at,
        }
    }

    /// `+a` / `-a` strings for the key transitions in `out`; `=` marks a pass-through.
    fn trace(out: &Output) -> String {
        if out.handled.pass {
            return "=".into();
        }
        out.handled
            .actions
            .iter()
            .filter_map(|a| match a {
                InputAction::Key { key, down, .. } => Some(format!(
                    "{}{}",
                    if *down { '+' } else { '-' },
                    key_name(*key)
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn unmapped_keys_pass_through_untouched() {
        let mut e = rules(json!([]));
        assert_eq!(trace(&e.input(ev("a", true, 0))), "=");
        assert_eq!(trace(&e.input(ev("a", false, 5))), "=");
    }

    #[test]
    fn simple_modification_maps_down_and_up() {
        let mut e = engine(
            json!([{"from": {"key_code": "caps_lock"}, "to": [{"key_code": "left_control"}]}]),
            json!([]),
            json!([]),
        );
        assert_eq!(trace(&e.input(ev("caps_lock", true, 0))), "+left_control");
        assert_eq!(trace(&e.input(ev("caps_lock", false, 5))), "-left_control");
    }

    #[test]
    fn to_if_alone_fires_only_for_a_quick_tap() {
        let manip = json!([{"type":"basic","from":{"key_code":"caps_lock","modifiers":{"optional":["any"]}},
            "to":[{"key_code":"left_control"}],"to_if_alone":[{"key_code":"escape"}]}]);
        let mut e = rules(manip.clone());
        assert_eq!(trace(&e.input(ev("caps_lock", true, 0))), "+left_control");
        assert_eq!(
            trace(&e.input(ev("caps_lock", false, 80))),
            "-left_control +escape -escape"
        );

        let mut e = rules(manip.clone());
        e.input(ev("caps_lock", true, 0));
        assert_eq!(
            trace(&e.input(ev("c", true, 50))),
            "=",
            "other key: passed with control held"
        );
        assert_eq!(trace(&e.input(ev("c", false, 60))), "=");
        assert_eq!(
            trace(&e.input(ev("caps_lock", false, 100))),
            "-left_control"
        );

        let mut e = rules(manip);
        e.input(ev("caps_lock", true, 0));
        assert_eq!(
            trace(&e.input(ev("caps_lock", false, 1500))),
            "-left_control",
            "past the timeout"
        );
    }

    #[test]
    fn mandatory_modifiers_are_removed_from_the_output() {
        // command+h -> left arrow (without command).
        let mut e = rules(json!([{"type":"basic",
            "from":{"key_code":"h","modifiers":{"mandatory":["command"]}},
            "to":[{"key_code":"left_arrow"}]}]));
        assert_eq!(trace(&e.input(ev("left_command", true, 0))), "=");
        let down = e.input(ev("h", true, 10));
        assert_eq!(trace(&down), "-left_command +left_arrow");
        let up = e.input(ev("h", false, 20));
        assert_eq!(
            trace(&up),
            "-left_arrow +left_command",
            "command is restored while still held"
        );
        assert_eq!(trace(&e.input(ev("left_command", false, 30))), "=");
    }

    #[test]
    fn modifiers_in_to_wrap_the_key_and_release_with_it() {
        let mut e = rules(json!([{"type":"basic","from":{"key_code":"1"},
            "to":[{"key_code":"2","modifiers":["left_shift"]}]}]));
        assert_eq!(trace(&e.input(ev("1", true, 0))), "+left_shift +2");
        assert_eq!(trace(&e.input(ev("1", false, 5))), "-2 -left_shift");
    }

    #[test]
    fn extra_modifiers_block_a_rule_unless_optional() {
        let mut e =
            rules(json!([{"type":"basic","from":{"key_code":"a"},"to":[{"key_code":"b"}]}]));
        e.input(ev("left_shift", true, 0));
        assert_eq!(
            trace(&e.input(ev("a", true, 1))),
            "=",
            "shift is not allowed, rule skipped"
        );
        let mut e = rules(
            json!([{"type":"basic","from":{"key_code":"a","modifiers":{"optional":["shift"]}},
            "to":[{"key_code":"b"}]}]),
        );
        e.input(ev("left_shift", true, 0));
        assert_eq!(trace(&e.input(ev("a", true, 1))), "+b");
    }

    #[test]
    fn variables_and_conditions_make_layers() {
        let mut e = rules(json!([
            {"type":"basic","from":{"key_code":"spacebar"},
             "to":[{"set_variable":{"name":"nav","value":1,"key_up_value":0}}],
             "to_if_alone":[{"key_code":"spacebar"}]},
            {"type":"basic","from":{"key_code":"h"},"to":[{"key_code":"left_arrow"}],
             "conditions":[{"type":"variable_if","name":"nav","value":1}]}
        ]));
        assert_eq!(trace(&e.input(ev("h", true, 0))), "=", "layer off");
        e.input(ev("h", false, 1));
        e.input(ev("spacebar", true, 10));
        assert_eq!(trace(&e.input(ev("h", true, 20))), "+left_arrow");
        e.input(ev("h", false, 25));
        e.input(ev("spacebar", false, 30));
        assert_eq!(trace(&e.input(ev("h", true, 40))), "=", "layer off again");
    }

    #[test]
    fn frontmost_application_condition_and_unless() {
        let m = json!([{"type":"basic","from":{"key_code":"a"},"to":[{"key_code":"b"}],
            "conditions":[{"type":"frontmost_application_if","bundle_identifiers":["^com\\.apple\\.Terminal$"]}]}]);
        let mut e = rules(m);
        assert_eq!(trace(&e.input(ev("a", true, 0))), "=");
        e.input(ev("a", false, 1));
        e.set_frontmost(Some(AppInfo {
            bundle_id: Some("com.apple.Terminal".into()),
            path: None,
        }));
        assert_eq!(trace(&e.input(ev("a", true, 2))), "+b");
    }

    #[test]
    fn simultaneous_keys_trigger_one_manipulation_in_any_order() {
        let m = json!([{"type":"basic","from":{"simultaneous":[{"key_code":"j"},{"key_code":"k"}]},
            "to":[{"key_code":"escape"}]}]);
        let mut e = rules(m.clone());
        assert_eq!(
            trace(&e.input(ev("j", true, 0))),
            "",
            "first key is held back"
        );
        assert_eq!(trace(&e.input(ev("k", true, 20))), "+escape");
        assert_eq!(
            trace(&e.input(ev("j", false, 40))),
            "-escape",
            "key_up_when defaults to any"
        );
        assert_eq!(
            trace(&e.input(ev("k", false, 45))),
            "",
            "partner release is swallowed"
        );

        let mut e = rules(m.clone());
        e.input(ev("j", true, 0));
        assert_eq!(
            trace(&e.input(ev("k", true, 10))),
            "+escape",
            "order does not matter"
        );

        // Timeout: the held key is released as itself.
        let mut e = rules(m);
        e.input(ev("j", true, 0));
        let out = e.tick(60);
        assert_eq!(trace(&out), "+j");
    }

    #[test]
    fn to_if_held_down_replaces_the_tap_output() {
        let mut e = rules(
            json!([{"type":"basic","from":{"key_code":"a"},"to":[{"key_code":"a"}],
            "to_if_held_down":[{"key_code":"b"}]}]),
        );
        e.input(ev("a", true, 0));
        assert_eq!(trace(&e.tick(400)), "");
        assert_eq!(trace(&e.tick(510)), "-a +b");
        assert_eq!(trace(&e.input(ev("a", false, 600))), "-b");
    }

    #[test]
    fn to_delayed_action_invokes_or_cancels() {
        let m = json!([{"type":"basic","from":{"key_code":"a"},"to":[{"key_code":"a"}],
            "to_delayed_action":{"to_if_invoked":[{"key_code":"b"}],"to_if_canceled":[{"key_code":"c"}]}}]);
        let mut e = rules(m.clone());
        e.input(ev("a", true, 0));
        e.input(ev("a", false, 10));
        assert_eq!(trace(&e.tick(510)), "+b -b");
        let mut e = rules(m);
        e.input(ev("a", true, 0));
        e.input(ev("a", false, 10));
        let out = e.input(ev("x", true, 100));
        assert!(trace(&out).starts_with("+c -c"), "{}", trace(&out));
    }

    #[test]
    fn to_if_other_key_pressed_takes_over_while_held() {
        let mut e = rules(
            json!([{"type":"basic","from":{"key_code":"left_shift"},"to":[{"key_code":"left_shift"}],
            "to_if_other_key_pressed":[{"other_keys":[{"key_code":"h"}],"to":[{"key_code":"left_arrow"}]}]}]),
        );
        assert_eq!(trace(&e.input(ev("left_shift", true, 0))), "=");
        let out = e.input(ev("h", true, 10));
        assert_eq!(trace(&out), "-left_shift +left_arrow");
        assert_eq!(trace(&e.input(ev("h", false, 20))), "-left_arrow");
    }

    #[test]
    fn sticky_modifier_holds_until_the_next_key_is_released() {
        let mut e = rules(json!([{"type":"basic","from":{"key_code":"caps_lock"},
            "to":[{"sticky_modifier":{"left_shift":"toggle"}}]}]));
        let out = e.input(ev("caps_lock", true, 0));
        assert_eq!(trace(&out), "+left_shift");
        e.input(ev("caps_lock", false, 5));
        assert_eq!(trace(&e.input(ev("a", true, 10))), "=");
        let up = e.input(ev("a", false, 20));
        assert_eq!(trace(&up), "-a -left_shift");
    }

    #[test]
    fn passed_events_carry_the_engines_modifier_state() {
        let mut e = rules(json!([{"type":"basic","from":{"key_code":"caps_lock"},
            "to":[{"key_code":"left_control"}]}]));
        e.input(ev("caps_lock", true, 0));
        let out = e.input(ev("c", true, 5));
        assert!(out.handled.pass);
        assert!(
            out.handled.flags.contains(ModFlags::CONTROL),
            "caps acts as control"
        );
    }

    #[test]
    fn rule_output_feeds_the_next_stage() {
        // simple: caps_lock -> left_control; complex: control+h -> left arrow.
        let mut e = engine(
            json!([{"from":{"key_code":"caps_lock"},"to":[{"key_code":"left_control"}]}]),
            json!([{"manipulators":[{"type":"basic",
                "from":{"key_code":"h","modifiers":{"mandatory":["control"]}},
                "to":[{"key_code":"left_arrow"}]}]}]),
            json!([]),
        );
        e.input(ev("caps_lock", true, 0));
        let out = e.input(ev("h", true, 10));
        assert!(trace(&out).contains("+left_arrow"), "{}", trace(&out));
    }

    #[test]
    fn fn_function_keys_swap_with_fn_held() {
        let mut e = engine(
            json!([]),
            json!([]),
            json!([{"from":{"key_code":"f1"},"to":[{"consumer_key_code":"display_brightness_decrement"}]}]),
        );
        let out = e.input(ev("f1", true, 0));
        assert!(
            trace(&out).contains("+display_brightness_decrement"),
            "{}",
            trace(&out)
        );
        e.input(ev("f1", false, 5));
        let fn_down = InputEvent {
            key: parse_key(KeyKind::Keyboard, "fn").unwrap(),
            down: true,
            repeat: false,
            keyboard_type: None,
            time_ms: 10,
        };
        e.input(fn_down);
        let out = e.input(ev("f1", true, 20));
        assert!(trace(&out).contains("+f1"), "{}", trace(&out));
    }

    #[test]
    fn mouse_key_moves_the_pointer_while_held() {
        let mut e = rules(json!([{"type":"basic","from":{"key_code":"j"},
            "to":[{"mouse_key":{"x":-1536}}]}]));
        e.input(ev("j", true, 0));
        let mut dx = 0;
        for t in (10..=200).step_by(10) {
            for a in e.tick(t).handled.actions {
                if let InputAction::Pointer { dx: d, .. } = a {
                    dx += d;
                }
            }
        }
        assert!(dx < -100, "pointer moved left, got {dx}");
        e.input(ev("j", false, 210));
        assert!(e.tick(240).handled.actions.is_empty());
    }

    #[test]
    fn mouse_motion_becomes_scrolling() {
        let mut e = rules(
            json!([{"type":"mouse_motion_to_scroll","from":{"modifiers":{"mandatory":["left_option"]}}}]),
        );
        assert!(
            e.motion(0, 5, 0).handled.pass,
            "no option held: normal motion"
        );
        e.input(ev("left_option", true, 1));
        let out = e.motion(0, -4, 2);
        assert!(!out.handled.pass);
        assert!(matches!(
            out.handled.actions[0],
            InputAction::Pointer {
                vertical: 4,
                dy: 0,
                ..
            }
        ));
    }

    #[test]
    fn release_all_lets_go_of_everything_held() {
        let mut e = rules(json!([{"type":"basic","from":{"key_code":"caps_lock"},
            "to":[{"key_code":"left_control"}]}]));
        e.input(ev("caps_lock", true, 0));
        assert_eq!(trace(&e.release_all()), "-left_control");
    }

    #[test]
    fn variables_can_be_added_and_unset() {
        let mut e = rules(json!([{"type":"basic","from":{"key_code":"a"},
            "to":[{"set_variable":{"name":"n","type":"add","value":2}}]}]));
        e.input(ev("a", true, 0));
        e.input(ev("a", false, 1));
        e.input(ev("a", true, 2));
        assert_eq!(e.variables().get("n"), Some(&json!(4)));
    }

    #[test]
    fn shell_commands_become_host_actions() {
        let mut e = rules(json!([{"type":"basic","from":{"key_code":"a"},
            "to":[{"shell_command":"echo hi"}]}]));
        let out = e.input(ev("a", true, 0));
        assert_eq!(out.host, vec![HostAction::Shell("echo hi".into())]);
        assert!(!out.handled.pass);
    }

    #[test]
    fn hold_down_milliseconds_delays_the_release() {
        let mut e = rules(json!([{"type":"basic","from":{"key_code":"a"},
            "to":[{"key_code":"b","hold_down_milliseconds":100},{"key_code":"c"}]}]));
        assert_eq!(trace(&e.input(ev("a", true, 0))), "+b");
        assert_eq!(trace(&e.tick(50)), "");
        assert_eq!(trace(&e.tick(110)), "-b +c -c");
    }
}
