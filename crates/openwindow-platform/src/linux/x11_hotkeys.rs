//! Global hotkeys on X11 via passive `XGrabKey` on the root window.

use super::keys::{self, LOCK_VARIANTS};
use crate::{Chord, HotkeyBinding, HotkeyCallback, HotkeyGuard, PlatformError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode,
    ModMask, Window, WindowClass,
};
use x11rb::protocol::ErrorKind;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::COPY_DEPTH_FROM_PARENT;

struct Grab {
    id: u32,
    keycode: u8,
    modifiers: u16,
    chord: String,
}

fn describe(chord: &Chord) -> String {
    let mut parts = Vec::new();
    for (on, name) in [
        (chord.ctrl, "ctrl"),
        (chord.alt, "alt"),
        (chord.shift, "shift"),
        (chord.super_key, "super"),
    ] {
        if on {
            parts.push(name);
        }
    }
    parts.push(&chord.key);
    parts.join("+")
}

fn err(context: &str, error: impl std::fmt::Display) -> PlatformError {
    PlatformError::Backend(format!("X11 hotkeys: {context}: {error}"))
}

fn resolve(conn: &RustConnection, bindings: &[HotkeyBinding]) -> Result<Vec<Grab>, PlatformError> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let mapping = conn
        .get_keyboard_mapping(min, max - min + 1)
        .map_err(|e| err("reading the keyboard mapping", e))?
        .reply()
        .map_err(|e| err("reading the keyboard mapping", e))?;
    let per = usize::from(mapping.keysyms_per_keycode);
    let mut grabs: Vec<Grab> = Vec::with_capacity(bindings.len());
    for binding in bindings {
        let text = describe(&binding.chord);
        let keysym = keys::keysym_for_key(&binding.chord.key)
            .ok_or_else(|| err(&text, "unsupported key"))?;
        let keycode = keys::keycode_for_keysym(&mapping.keysyms, per, min, keysym)
            .ok_or_else(|| err(&text, "the key is not in the current keyboard layout"))?;
        let modifiers = keys::modifiers_for(&binding.chord);
        if grabs
            .iter()
            .any(|g| g.keycode == keycode && g.modifiers == modifiers)
        {
            return Err(err(&text, "bound twice"));
        }
        grabs.push(Grab {
            id: binding.id,
            keycode,
            modifiers,
            chord: text,
        });
    }
    Ok(grabs)
}

fn ungrab(conn: &RustConnection, root: Window, grab: &Grab) {
    for lock in LOCK_VARIANTS {
        let _ = conn.ungrab_key(grab.keycode, root, ModMask::from(grab.modifiers | lock));
    }
}

fn grab_all(conn: &RustConnection, root: Window, grabs: &[Grab]) -> Result<(), PlatformError> {
    for (done, grab) in grabs.iter().enumerate() {
        for lock in LOCK_VARIANTS {
            let result = conn
                .grab_key(
                    false,
                    root,
                    ModMask::from(grab.modifiers | lock),
                    grab.keycode,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .map_err(|e| err(&grab.chord, e))?
                .check();
            if let Err(error) = result {
                for g in &grabs[..=done] {
                    ungrab(conn, root, g);
                }
                let _ = conn.flush();
                return Err(match error {
                    ReplyError::X11Error(e) if e.error_kind == ErrorKind::Access => {
                        PlatformError::Backend(format!(
                            "X11 hotkeys: `{}` is already grabbed by another program (BadAccess); \
                         free it or choose another chord",
                            grab.chord
                        ))
                    }
                    other => err(&grab.chord, other),
                });
            }
        }
    }
    Ok(())
}

pub struct X11Hotkeys {
    conn: Arc<RustConnection>,
    root: Window,
    wake_window: Window,
    grabs: Vec<Grab>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

pub(super) fn register(
    bindings: Vec<HotkeyBinding>,
    on_trigger: HotkeyCallback,
) -> Result<HotkeyGuard, PlatformError> {
    let (conn, screen_num) = x11rb::connect(None)
        .map_err(|e| err("cannot connect to the X server named by $DISPLAY", e))?;
    let root = conn.setup().roots[screen_num].root;
    let grabs = resolve(&conn, &bindings)?;
    grab_all(&conn, root, &grabs)?;

    // An unmapped window we can send ourselves an event through, to wake the event thread.
    let wake_window = match conn.generate_id() {
        Ok(id) => id,
        Err(e) => {
            grabs.iter().for_each(|g| ungrab(&conn, root, g));
            return Err(err("allocating a window id", e));
        }
    };
    let created = conn
        .create_window(
            COPY_DEPTH_FROM_PARENT,
            wake_window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )
        .map_err(|e| err("creating the helper window", e))
        .and_then(|c| c.check().map_err(|e| err("creating the helper window", e)));
    if let Err(e) = created.and_then(|()| conn.flush().map_err(|e| err("flushing", e))) {
        grabs.iter().for_each(|g| ungrab(&conn, root, g));
        let _ = conn.flush();
        return Err(e);
    }

    let conn = Arc::new(conn);
    let stop = Arc::new(AtomicBool::new(false));
    let table: Vec<(u8, u16, u32)> = grabs
        .iter()
        .map(|g| (g.keycode, g.modifiers, g.id))
        .collect();
    let thread_conn = Arc::clone(&conn);
    let thread_stop = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("openwindow-x11-hotkeys".into())
        .spawn(move || {
            while let Ok(event) = thread_conn.wait_for_event() {
                if thread_stop.load(Ordering::Acquire) {
                    break;
                }
                if let Event::KeyPress(press) = event {
                    let state = keys::normalize_state(u16::from(press.state));
                    if let Some((_, _, id)) = table
                        .iter()
                        .find(|(code, mods, _)| *code == press.detail && *mods == state)
                    {
                        on_trigger(*id);
                    }
                }
            }
        })
        .map_err(|e| err("starting the event thread", e))?;

    Ok(HotkeyGuard::new(X11Hotkeys {
        conn,
        root,
        wake_window,
        grabs,
        stop,
        thread: Some(thread),
    }))
}

impl Drop for X11Hotkeys {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Ungrab synchronously so a re-registration right after drop cannot hit BadAccess.
        for grab in &self.grabs {
            ungrab(&self.conn, self.root, grab);
        }
        let wake =
            ClientMessageEvent::new(32, self.wake_window, u32::from(AtomEnum::STRING), [0u32; 5]);
        let _ = self
            .conn
            .send_event(false, self.wake_window, EventMask::NO_EVENT, wake);
        let _ = self.conn.sync();
        if let Some(thread) = self.thread.take() {
            // A callback may drop the guard from the event thread itself; never self-join.
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
        let _ = self.conn.destroy_window(self.wake_window);
        let _ = self.conn.flush();
    }
}
