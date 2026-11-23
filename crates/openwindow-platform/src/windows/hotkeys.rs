//! Global hotkeys via `RegisterHotKey` on a dedicated message-loop thread.

use std::sync::mpsc;
use std::thread::JoinHandle;

use windows::core::HRESULT;
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY, WM_QUIT,
};

use super::logic;
use crate::{HotkeyBackend, HotkeyBinding, HotkeyCallback, HotkeyGuard, PlatformError};

// The pure logic duplicates the MOD_* values so it can be tested off-Windows; keep them honest.
const _: () = {
    assert!(logic::MOD_ALT == MOD_ALT.0);
    assert!(logic::MOD_CONTROL == MOD_CONTROL.0);
    assert!(logic::MOD_SHIFT == MOD_SHIFT.0);
    assert!(logic::MOD_WIN == MOD_WIN.0);
    assert!(logic::MOD_NOREPEAT == MOD_NOREPEAT.0);
};

pub struct WindowsHotkeys;

/// Stops the message loop and joins the thread on drop; the thread unregisters the hotkeys.
struct HotkeyThread {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl Drop for HotkeyThread {
    fn drop(&mut self) {
        // SAFETY: posts WM_QUIT to the hotkey thread, whose queue exists (created before
        // `register` returned).
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct Resolved {
    id: u32,
    chord: String,
    vk: u32,
    mods: u32,
}

fn describe(c: &crate::Chord) -> String {
    let mut s = String::new();
    for (on, name) in [
        (c.ctrl, "ctrl"),
        (c.alt, "alt"),
        (c.shift, "shift"),
        (c.super_key, "win"),
    ] {
        if on {
            s.push_str(name);
            s.push('+');
        }
    }
    s.push_str(&c.key);
    s
}

fn resolve(bindings: &[HotkeyBinding]) -> Result<Vec<Resolved>, PlatformError> {
    bindings
        .iter()
        .map(|b| {
            let chord = describe(&b.chord);
            if b.id > logic::MAX_HOTKEY_ID {
                return Err(PlatformError::Backend(format!(
                    "hotkey id {} for `{chord}` exceeds the Windows limit {}",
                    b.id,
                    logic::MAX_HOTKEY_ID
                )));
            }
            let vk = logic::vk_for_key(&b.chord.key).ok_or_else(|| {
                PlatformError::Backend(format!("chord `{chord}` has no Windows virtual key"))
            })?;
            let mods =
                logic::modifier_flags(b.chord.ctrl, b.chord.alt, b.chord.shift, b.chord.super_key);
            Ok(Resolved {
                id: b.id,
                chord,
                vk,
                mods,
            })
        })
        .collect()
}

fn run_loop(
    keys: Vec<Resolved>,
    on_trigger: HotkeyCallback,
    ready: mpsc::Sender<Result<u32, PlatformError>>,
) {
    // SAFETY: standard thread-message-queue hotkey loop; all registrations are made and
    // removed on this same thread, as RegisterHotKey requires.
    unsafe {
        // Force creation of this thread's message queue so WM_QUIT/WM_HOTKEY cannot be lost.
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);

        let mut registered: Vec<i32> = Vec::new();
        for k in &keys {
            let res = RegisterHotKey(None, k.id as i32, HOT_KEY_MODIFIERS(k.mods), k.vk);
            match res {
                Ok(()) => registered.push(k.id as i32),
                Err(e) => {
                    for id in &registered {
                        let _ = UnregisterHotKey(None, *id);
                    }
                    let msg = if e.code() == HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED.0)
                    {
                        format!(
                            "hotkey `{}` is already registered by another application \
                             (or reserved by Windows)",
                            k.chord
                        )
                    } else {
                        format!("RegisterHotKey failed for `{}`: {e}", k.chord)
                    };
                    let _ = ready.send(Err(PlatformError::Backend(msg)));
                    return;
                }
            }
        }
        let _ = ready.send(Ok(GetCurrentThreadId()));

        // GetMessageW returns 0 on WM_QUIT and -1 on error; both end the loop.
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_HOTKEY {
                on_trigger(msg.wParam.0 as u32);
            }
        }
        for id in registered {
            let _ = UnregisterHotKey(None, id);
        }
    }
}

impl HotkeyBackend for WindowsHotkeys {
    fn register(
        &self,
        bindings: Vec<HotkeyBinding>,
        on_trigger: HotkeyCallback,
    ) -> Result<HotkeyGuard, PlatformError> {
        let keys = resolve(&bindings)?;
        let (tx, rx) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name("openwindow-hotkeys".into())
            .spawn(move || run_loop(keys, on_trigger, tx))
            .map_err(|e| PlatformError::Backend(format!("spawning hotkey thread: {e}")))?;
        match rx.recv() {
            Ok(Ok(thread_id)) => Ok(HotkeyGuard::new(HotkeyThread {
                thread_id,
                join: Some(join),
            })),
            Ok(Err(e)) => {
                let _ = join.join();
                Err(e)
            }
            Err(_) => Err(PlatformError::Backend(
                "hotkey thread exited before registering".into(),
            )),
        }
    }
}
