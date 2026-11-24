//! macOS global hotkeys: a `CGEventTap` on its own thread that consumes registered chords.
//!
//! * Needs the Accessibility permission (an active tap); without it `register` returns
//!   [`PlatformError::PermissionDenied`] and the caller may retry later.
//! * The tap callback must return quickly or macOS disables the tap, so matched chords are
//!   queued to a worker thread that runs the user callback. If macOS disables the tap anyway
//!   (timeout, user input) it is re-enabled from the callback.
//! * Keys are matched by physical key code (ANSI layout positions), modifiers exactly.

use crate::{Chord, HotkeyBackend, HotkeyBinding, HotkeyCallback, HotkeyGuard, PlatformError};
use accessibility_sys::{AXIsProcessTrusted, AXIsProcessTrustedWithOptions};
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::runloop::{kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRunLoop};
use core_foundation::string::CFString;
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

/// How often the tap thread checks whether it has been asked to stop.
const STOP_POLL: Duration = Duration::from_millis(100);

pub struct MacHotkeys;

/// ANSI virtual key code of a normalized key name (see [`Chord`]); `None` for keys macOS
/// does not have (`f21`..`f24`).
pub(crate) fn key_code(key: &str) -> Option<u16> {
    let code = match key {
        "a" => 0x00,
        "s" => 0x01,
        "d" => 0x02,
        "f" => 0x03,
        "h" => 0x04,
        "g" => 0x05,
        "z" => 0x06,
        "x" => 0x07,
        "c" => 0x08,
        "v" => 0x09,
        "b" => 0x0B,
        "q" => 0x0C,
        "w" => 0x0D,
        "e" => 0x0E,
        "r" => 0x0F,
        "y" => 0x10,
        "t" => 0x11,
        "1" => 0x12,
        "2" => 0x13,
        "3" => 0x14,
        "4" => 0x15,
        "6" => 0x16,
        "5" => 0x17,
        "equal" => 0x18,
        "9" => 0x19,
        "7" => 0x1A,
        "minus" => 0x1B,
        "8" => 0x1C,
        "0" => 0x1D,
        "rbracket" => 0x1E,
        "o" => 0x1F,
        "u" => 0x20,
        "lbracket" => 0x21,
        "i" => 0x22,
        "p" => 0x23,
        "return" => 0x24,
        "l" => 0x25,
        "j" => 0x26,
        "quote" => 0x27,
        "k" => 0x28,
        "semicolon" => 0x29,
        "backslash" => 0x2A,
        "comma" => 0x2B,
        "slash" => 0x2C,
        "n" => 0x2D,
        "m" => 0x2E,
        "period" => 0x2F,
        "tab" => 0x30,
        "space" => 0x31,
        "grave" => 0x32,
        "backspace" => 0x33,
        "escape" => 0x35,
        "left" => 0x7B,
        "right" => 0x7C,
        "down" => 0x7D,
        "up" => 0x7E,
        "f1" => 0x7A,
        "f2" => 0x78,
        "f3" => 0x63,
        "f4" => 0x76,
        "f5" => 0x60,
        "f6" => 0x61,
        "f7" => 0x62,
        "f8" => 0x64,
        "f9" => 0x65,
        "f10" => 0x6D,
        "f11" => 0x67,
        "f12" => 0x6F,
        "f13" => 0x69,
        "f14" => 0x6B,
        "f15" => 0x71,
        "f16" => 0x6A,
        "f17" => 0x40,
        "f18" => 0x4F,
        "f19" => 0x50,
        "f20" => 0x5A,
        _ => return None,
    };
    Some(code)
}

const MOD_MASK: u64 = CGEventFlags::CGEventFlagShift.bits()
    | CGEventFlags::CGEventFlagControl.bits()
    | CGEventFlags::CGEventFlagAlternate.bits()
    | CGEventFlags::CGEventFlagCommand.bits();

fn modifier_bits(chord: &Chord) -> u64 {
    let mut bits = 0;
    if chord.shift {
        bits |= CGEventFlags::CGEventFlagShift.bits();
    }
    if chord.ctrl {
        bits |= CGEventFlags::CGEventFlagControl.bits();
    }
    if chord.alt {
        bits |= CGEventFlags::CGEventFlagAlternate.bits();
    }
    if chord.super_key {
        bits |= CGEventFlags::CGEventFlagCommand.bits();
    }
    bits
}

/// Lookup from (key code, modifier flags) to binding id.
struct Table(Vec<(u16, u64, u32)>);

impl Table {
    fn build(bindings: &[HotkeyBinding]) -> Result<Table, PlatformError> {
        let mut rows = Vec::with_capacity(bindings.len());
        for binding in bindings {
            let code = key_code(&binding.chord.key).ok_or_else(|| {
                PlatformError::Backend(format!(
                    "key `{}` does not exist on macOS",
                    binding.chord.key
                ))
            })?;
            rows.push((code, modifier_bits(&binding.chord), binding.id));
        }
        Ok(Table(rows))
    }

    fn lookup(&self, code: u16, flags: u64) -> Option<u32> {
        let mods = flags & MOD_MASK;
        self.0
            .iter()
            .find(|(c, m, _)| *c == code && *m == mods)
            .map(|(_, _, id)| *id)
    }
}

struct TapThread {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for TapThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Asks macOS to show its Accessibility prompt for this process, once per process. Without it a
/// background daemon fails silently and never appears in System Settings under its own name.
fn prompt_accessibility_once() {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if ASKED.swap(true, Ordering::SeqCst) {
        return;
    }
    let key = CFString::from_static_string("AXTrustedCheckOptionPrompt");
    let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
    // SAFETY: `options` is a valid CFDictionary that outlives the call.
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) };
}

impl HotkeyBackend for MacHotkeys {
    fn register(
        &self,
        bindings: Vec<HotkeyBinding>,
        on_trigger: HotkeyCallback,
    ) -> Result<HotkeyGuard, PlatformError> {
        if !unsafe { AXIsProcessTrusted() } {
            prompt_accessibility_once();
            return Err(PlatformError::PermissionDenied("Accessibility"));
        }
        let table = Table::build(&bindings)?;
        let (fire, queue) = mpsc::channel::<u32>();
        std::thread::Builder::new()
            .name("openwindow-hotkey-dispatch".into())
            .spawn(move || {
                // Ends when the tap thread drops the sender.
                while let Ok(id) = queue.recv() {
                    on_trigger(id);
                }
            })
            .map_err(|e| PlatformError::Backend(e.to_string()))?;

        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), PlatformError>>(1);
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("openwindow-hotkey-tap".into())
            .spawn(move || run_tap(table, fire, thread_stop, ready_tx))
            .map_err(|e| PlatformError::Backend(e.to_string()))?;
        let guard = TapThread {
            stop,
            thread: Some(thread),
        };
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(HotkeyGuard::new(guard)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(PlatformError::Backend(
                "the hotkey thread exited before it started".into(),
            )),
        }
    }
}

fn run_tap(
    table: Table,
    fire: mpsc::Sender<u32>,
    stop: Arc<AtomicBool>,
    ready: mpsc::SyncSender<Result<(), PlatformError>>,
) {
    // Key codes whose KeyDown we consumed; their KeyUp is consumed too.
    let held: Mutex<HashSet<i64>> = Mutex::new(HashSet::new());
    let port = Arc::new(AtomicUsize::new(0));
    let callback_port = Arc::clone(&port);
    let tap = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![CGEventType::KeyDown, CGEventType::KeyUp],
        move |_proxy, kind, event| match kind {
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                let port = callback_port.load(Ordering::SeqCst);
                if port != 0 {
                    unsafe { CGEventTapEnable(port as *mut c_void, true) };
                }
                CallbackResult::Keep
            }
            CGEventType::KeyDown => {
                let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                let id = u16::try_from(code)
                    .ok()
                    .and_then(|c| table.lookup(c, event.get_flags().bits()));
                match id {
                    Some(id) => {
                        if let Ok(mut held) = held.lock() {
                            held.insert(code);
                        }
                        let _ = fire.send(id);
                        CallbackResult::Drop
                    }
                    None => CallbackResult::Keep,
                }
            }
            CGEventType::KeyUp => {
                let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                let consumed = held.lock().is_ok_and(|mut held| held.remove(&code));
                if consumed {
                    CallbackResult::Drop
                } else {
                    CallbackResult::Keep
                }
            }
            _ => CallbackResult::Keep,
        },
    );
    let tap = match tap {
        Ok(tap) => tap,
        Err(()) => {
            let _ = ready.send(Err(PlatformError::PermissionDenied("Input Monitoring")));
            return;
        }
    };
    let Ok(source) = tap.mach_port().create_runloop_source(0) else {
        let _ = ready.send(Err(PlatformError::Backend(
            "cannot create the event tap run-loop source".into(),
        )));
        return;
    };
    CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
    port.store(
        tap.mach_port().as_concrete_TypeRef() as usize,
        Ordering::SeqCst,
    );
    tap.enable();
    let _ = ready.send(Ok(()));
    while !stop.load(Ordering::SeqCst) {
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, STOP_POLL, false);
    }
    port.store(0, Ordering::SeqCst);
    CFRunLoop::get_current().remove_source(&source, unsafe { kCFRunLoopCommonModes });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(id: u32, chord: &str) -> HotkeyBinding {
        HotkeyBinding {
            id,
            chord: Chord::parse(chord).unwrap(),
        }
    }

    #[test]
    fn every_parseable_key_except_f21_to_f24_has_a_code() {
        let mut keys: Vec<String> = ('a'..='z').map(String::from).collect();
        keys.extend((0..=9).map(|d| d.to_string()));
        keys.extend((1..=20).map(|n| format!("f{n}")));
        for k in [
            "left",
            "right",
            "up",
            "down",
            "space",
            "return",
            "tab",
            "escape",
            "backspace",
            "comma",
            "period",
            "minus",
            "equal",
            "slash",
            "backslash",
            "semicolon",
            "quote",
            "grave",
            "lbracket",
            "rbracket",
        ] {
            keys.push(k.into());
        }
        let mut seen = HashSet::new();
        for key in &keys {
            let code = key_code(key).unwrap_or_else(|| panic!("no code for {key}"));
            assert!(seen.insert(code), "duplicate code for {key}");
        }
        assert_eq!(key_code("f21"), None);
    }

    #[test]
    fn well_known_codes_match_the_ansi_layout() {
        assert_eq!(key_code("h"), Some(0x04));
        assert_eq!(key_code("1"), Some(0x12));
        assert_eq!(key_code("comma"), Some(0x2B));
        assert_eq!(key_code("f19"), Some(0x50));
        assert_eq!(key_code("left"), Some(0x7B));
    }

    #[test]
    fn lookup_requires_exactly_the_chord_modifiers() {
        let table = Table::build(&[
            binding(1, "alt+h"),
            binding(2, "alt+shift+h"),
            binding(3, "ctrl+alt+shift+f19"),
        ])
        .unwrap();
        let alt = CGEventFlags::CGEventFlagAlternate.bits();
        let shift = CGEventFlags::CGEventFlagShift.bits();
        let ctrl = CGEventFlags::CGEventFlagControl.bits();
        assert_eq!(table.lookup(0x04, alt), Some(1));
        assert_eq!(table.lookup(0x04, alt | shift), Some(2));
        assert_eq!(table.lookup(0x04, 0), None);
        assert_eq!(table.lookup(0x04, alt | ctrl), None);
        // Unrelated flag bits (caps lock, fn, numpad) do not matter.
        let noise = CGEventFlags::CGEventFlagAlphaShift.bits()
            | CGEventFlags::CGEventFlagSecondaryFn.bits();
        assert_eq!(table.lookup(0x04, alt | noise), Some(1));
        assert_eq!(table.lookup(0x50, ctrl | alt | shift), Some(3));
    }

    #[test]
    fn a_chord_with_a_key_macos_lacks_is_rejected() {
        let err = Table::build(&[binding(1, "alt+f22")]).err().unwrap();
        assert!(err.to_string().contains("f22"));
    }
}
