//! X11 backend (EWMH over x11rb). Also used for XWayland-only sessions, where it can only
//! see and move XWayland clients.

use super::common::{mark_primary, primary_area};
use super::ewmh::{self, FrameExtents, Strut, WmAtoms, WmState, STATE_REMOVE};
use crate::{DisplayInfo, PlatformError, Rect, WindowBackend, WindowId, WindowInfo};
use std::sync::{Mutex, MutexGuard};
use x11rb::connection::Connection;
use x11rb::errors::{ConnectionError, ReplyError};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask,
    GetPropertyReply, Window,
};
use x11rb::rust_connection::RustConnection;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        _NET_SUPPORTED,
        _NET_SUPPORTING_WM_CHECK,
        _NET_CLIENT_LIST,
        _NET_CLIENT_LIST_STACKING,
        _NET_ACTIVE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_WORKAREA,
        _NET_WM_DESKTOP,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_FRAME_EXTENTS,
        _NET_MOVERESIZE_WINDOW,
        _NET_WM_STRUT,
        _NET_WM_STRUT_PARTIAL,
    }
}

#[derive(Debug, thiserror::Error)]
enum X11Error {
    #[error(transparent)]
    Reply(#[from] ReplyError),
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error("{0}")]
    Other(String),
}

impl X11Error {
    fn connection_lost(&self) -> bool {
        matches!(
            self,
            X11Error::Connection(_) | X11Error::Reply(ReplyError::ConnectionError(_))
        )
    }

    /// The window was destroyed between listing and querying it.
    fn window_gone(&self) -> bool {
        matches!(self, X11Error::Reply(ReplyError::X11Error(_)))
    }
}

type XResult<T> = Result<T, X11Error>;

struct Session {
    conn: RustConnection,
    screen_num: usize,
    root: Window,
    atoms: Atoms,
}

/// Raw per-window properties before filtering.
struct Probe {
    id: Window,
    types: Vec<u32>,
    state: WmState,
    class: Vec<u8>,
    title: String,
    pid: u32,
    extents: FrameExtents,
    desktop: Option<u32>,
    client: Rect,
}

fn cardinals(reply: &GetPropertyReply) -> Vec<u32> {
    reply.value32().map(Iterator::collect).unwrap_or_default()
}

impl Session {
    fn connect() -> XResult<Session> {
        let (conn, screen_num) = x11rb::connect(None).map_err(|e| {
            X11Error::Other(format!(
                "cannot connect to the X server named by $DISPLAY: {e}"
            ))
        })?;
        let root = conn.setup().roots[screen_num].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        Ok(Session {
            conn,
            screen_num,
            root,
            atoms,
        })
    }

    fn wm_atoms(&self) -> WmAtoms {
        WmAtoms {
            type_normal: self.atoms._NET_WM_WINDOW_TYPE_NORMAL,
            type_dialog: self.atoms._NET_WM_WINDOW_TYPE_DIALOG,
            state_hidden: self.atoms._NET_WM_STATE_HIDDEN,
            state_fullscreen: self.atoms._NET_WM_STATE_FULLSCREEN,
            state_skip_taskbar: self.atoms._NET_WM_STATE_SKIP_TASKBAR,
            state_max_horz: self.atoms._NET_WM_STATE_MAXIMIZED_HORZ,
            state_max_vert: self.atoms._NET_WM_STATE_MAXIMIZED_VERT,
        }
    }

    /// First reply of a property, `None` when the property is not set.
    fn property(&self, window: Window, atom: u32) -> XResult<Option<GetPropertyReply>> {
        let reply = self
            .conn
            .get_property(false, window, atom, AtomEnum::ANY, 0, 4096)?
            .reply()?;
        Ok((reply.type_ != u32::from(AtomEnum::NONE)).then_some(reply))
    }

    fn root_cardinals(&self, atom: u32) -> XResult<Vec<u32>> {
        Ok(self
            .property(self.root, atom)?
            .map(|r| cardinals(&r))
            .unwrap_or_default())
    }

    fn require_ewmh(&self) -> XResult<()> {
        if self
            .root_cardinals(self.atoms._NET_SUPPORTING_WM_CHECK)?
            .is_empty()
        {
            return Err(X11Error::Other(
                "no EWMH-compliant window manager is running on this X display".into(),
            ));
        }
        Ok(())
    }

    fn client_ids(&self, atom: u32) -> XResult<Vec<Window>> {
        self.root_cardinals(atom)
    }

    fn probe(&self, id: Window) -> XResult<Probe> {
        let a = &self.atoms;
        let get = |atom: u32| {
            self.conn
                .get_property(false, id, atom, AtomEnum::ANY, 0, 4096)
        };
        let types = get(a._NET_WM_WINDOW_TYPE)?;
        let state = get(a._NET_WM_STATE)?;
        let class = get(AtomEnum::WM_CLASS.into())?;
        let net_name = get(a._NET_WM_NAME)?;
        let name = get(AtomEnum::WM_NAME.into())?;
        let pid = get(a._NET_WM_PID)?;
        let extents = get(a._NET_FRAME_EXTENTS)?;
        let desktop = get(a._NET_WM_DESKTOP)?;
        let geometry = self.conn.get_geometry(id)?;
        let origin = self.conn.translate_coordinates(id, self.root, 0, 0)?;

        let types = cardinals(&types.reply()?);
        let state = WmState::decode(&cardinals(&state.reply()?), &self.wm_atoms());
        let class = class.reply()?.value;
        let net_name = net_name.reply()?.value;
        let title = if net_name.is_empty() {
            ewmh::decode_text(&name.reply()?.value)
        } else {
            ewmh::decode_text(&net_name)
        };
        let pid = cardinals(&pid.reply()?).first().copied().unwrap_or(0);
        let extents =
            FrameExtents::from_property(&cardinals(&extents.reply()?)).unwrap_or_default();
        let desktop = cardinals(&desktop.reply()?).first().copied();
        let geometry = geometry.reply()?;
        let origin = origin.reply()?;
        Ok(Probe {
            id,
            types,
            state,
            class,
            title,
            pid,
            extents,
            desktop,
            client: Rect::new(
                f64::from(origin.dst_x),
                f64::from(origin.dst_y),
                f64::from(geometry.width),
                f64::from(geometry.height),
            ),
        })
    }

    /// Normal/dialog windows front to back, with `fullscreen` alongside.
    fn windows(&self) -> XResult<Vec<(WindowInfo, bool)>> {
        let mut ids = self.client_ids(self.atoms._NET_CLIENT_LIST_STACKING)?;
        if ids.is_empty() {
            ids = self.client_ids(self.atoms._NET_CLIENT_LIST)?;
            if ids.is_empty() {
                self.require_ewmh()?;
            }
        } else {
            ids.reverse(); // bottom-to-top -> front-to-back
        }
        let current = self
            .root_cardinals(self.atoms._NET_CURRENT_DESKTOP)?
            .first()
            .copied();
        let atoms = self.wm_atoms();
        let mut windows = Vec::with_capacity(ids.len());
        for id in ids {
            let probe = match self.probe(id) {
                Ok(p) => p,
                Err(e) if e.window_gone() => continue,
                Err(e) => return Err(e),
            };
            if !ewmh::is_normal_or_dialog(&probe.types, &atoms) || probe.state.skip_taskbar {
                continue;
            }
            let on_screen = !probe.state.hidden && ewmh::on_desktop(probe.desktop, current);
            windows.push((
                WindowInfo {
                    id: u64::from(probe.id),
                    pid: probe.pid,
                    app: ewmh::app_name(&probe.class),
                    title: probe.title,
                    frame: ewmh::client_to_outer(probe.client, probe.extents),
                    on_screen,
                },
                probe.state.fullscreen,
            ));
        }
        Ok(windows)
    }

    /// Flush and wait until the X server has handled everything sent so far. Without the round
    /// trip, a daemon that exits right after restoring windows can lose its last request.
    fn flush_and_wait(&self) -> XResult<()> {
        self.conn.flush()?;
        self.conn.get_input_focus()?.reply()?;
        Ok(())
    }

    fn send_to_root(&self, window: Window, message_type: u32, data: [u32; 5]) -> XResult<()> {
        let event = ClientMessageEvent::new(32, window, message_type, data);
        self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )?;
        Ok(())
    }

    fn set_frames(&self, frames: &[(WindowId, Rect)]) -> XResult<()> {
        let atoms = self.wm_atoms();
        let supported = self.root_cardinals(self.atoms._NET_SUPPORTED)?;
        let moveresize = supported.contains(&self.atoms._NET_MOVERESIZE_WINDOW);
        if moveresize {
            self.require_ewmh()?;
        }
        for (id, outer) in frames {
            let Ok(window) = Window::try_from(*id) else {
                continue;
            };
            let (state, extents) = match self.state_and_extents(window, &atoms) {
                Ok(v) => v,
                Err(e) if e.window_gone() => continue,
                Err(e) => return Err(e),
            };
            if state.maximized() {
                self.send_to_root(
                    window,
                    self.atoms._NET_WM_STATE,
                    ewmh::wm_state_data(
                        STATE_REMOVE,
                        self.atoms._NET_WM_STATE_MAXIMIZED_HORZ,
                        self.atoms._NET_WM_STATE_MAXIMIZED_VERT,
                    ),
                )?;
            }
            let client = ewmh::outer_to_client(*outer, extents);
            if moveresize {
                self.send_to_root(
                    window,
                    self.atoms._NET_MOVERESIZE_WINDOW,
                    ewmh::moveresize_data(*outer, client),
                )?;
            } else {
                // No EWMH move/resize: only correct without a reparenting window manager.
                self.conn.configure_window(
                    window,
                    &ConfigureWindowAux::new()
                        .x(client.x.round() as i32)
                        .y(client.y.round() as i32)
                        .width(client.width.round() as u32)
                        .height(client.height.round() as u32),
                )?;
            }
        }
        self.flush_and_wait()?;
        Ok(())
    }

    fn state_and_extents(
        &self,
        window: Window,
        atoms: &WmAtoms,
    ) -> XResult<(WmState, FrameExtents)> {
        let state = self.property(window, self.atoms._NET_WM_STATE)?;
        let extents = self.property(window, self.atoms._NET_FRAME_EXTENTS)?;
        Ok((
            WmState::decode(&state.map(|r| cardinals(&r)).unwrap_or_default(), atoms),
            extents
                .and_then(|r| FrameExtents::from_property(&cardinals(&r)))
                .unwrap_or_default(),
        ))
    }

    fn focus(&self, id: WindowId) -> XResult<()> {
        self.require_ewmh()?;
        let window = Window::try_from(id)
            .map_err(|_| X11Error::Other(format!("{id} is not an X11 window id")))?;
        self.send_to_root(
            window,
            self.atoms._NET_ACTIVE_WINDOW,
            ewmh::active_window_data(),
        )?;
        self.flush_and_wait()?;
        Ok(())
    }

    fn focused(&self) -> XResult<Option<WindowId>> {
        Ok(self
            .root_cardinals(self.atoms._NET_ACTIVE_WINDOW)?
            .first()
            .copied()
            .filter(|w| *w != 0)
            .map(u64::from))
    }

    /// Struts of every panel-like window: EWMH client list plus root's children, because docks
    /// are often not in the client list.
    fn struts(&self) -> XResult<Vec<Strut>> {
        let mut candidates = self.client_ids(self.atoms._NET_CLIENT_LIST)?;
        candidates.extend(self.conn.query_tree(self.root)?.reply()?.children);
        candidates.sort_unstable();
        candidates.dedup();
        let requests: Vec<_> = candidates
            .iter()
            .map(|w| {
                let get = |atom: u32| {
                    self.conn
                        .get_property(false, *w, atom, AtomEnum::CARDINAL, 0, 12)
                };
                Ok((
                    get(self.atoms._NET_WM_STRUT_PARTIAL)?,
                    get(self.atoms._NET_WM_STRUT)?,
                ))
            })
            .collect::<Result<_, ConnectionError>>()?;
        let mut struts = Vec::new();
        for (partial, plain) in requests {
            let (partial, plain) = (partial.reply(), plain.reply());
            for reply in [partial, plain] {
                match reply {
                    Ok(r) => {
                        if let Some(s) = Strut::from_property(&cardinals(&r)) {
                            struts.push(s);
                            break;
                        }
                    }
                    Err(ReplyError::X11Error(_)) => break, // window vanished
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(struts)
    }

    /// `(rect, randr primary)` per monitor; the whole root window without RandR.
    fn monitors(&self, screen: Rect) -> XResult<Vec<(Rect, bool)>> {
        let monitors = match self.conn.randr_get_monitors(self.root, true)?.reply() {
            Ok(reply) => reply
                .monitors
                .iter()
                .filter(|m| m.width > 0 && m.height > 0)
                .map(|m| {
                    (
                        Rect::new(
                            f64::from(m.x),
                            f64::from(m.y),
                            f64::from(m.width),
                            f64::from(m.height),
                        ),
                        m.primary,
                    )
                })
                .collect(),
            Err(ReplyError::X11Error(_)) => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(if monitors.is_empty() {
            vec![(screen, true)]
        } else {
            monitors
        })
    }

    fn displays(&self) -> XResult<Vec<DisplayInfo>> {
        let root = &self.conn.setup().roots[self.screen_num];
        let screen = Rect::new(
            0.0,
            0.0,
            f64::from(root.width_in_pixels),
            f64::from(root.height_in_pixels),
        );
        let monitors = self.monitors(screen)?;
        let struts = self.struts()?;
        let workarea = if struts.is_empty() && monitors.len() == 1 {
            let desktop = self
                .root_cardinals(self.atoms._NET_CURRENT_DESKTOP)?
                .first()
                .copied()
                .unwrap_or(0);
            ewmh::pick_workarea(&self.root_cardinals(self.atoms._NET_WORKAREA)?, desktop)
        } else {
            None
        };
        let mut displays: Vec<DisplayInfo> = monitors
            .iter()
            .enumerate()
            .map(|(index, (rect, primary))| {
                let mut area = ewmh::work_area(*rect, screen.width, screen.height, &struts);
                if let Some(workarea) = workarea {
                    let clipped = ewmh::intersect(area, workarea);
                    if clipped.width > 0.0 && clipped.height > 0.0 {
                        area = clipped;
                    }
                }
                DisplayInfo {
                    id: index as u64,
                    primary: *primary,
                    area,
                }
            })
            .collect();
        mark_primary(&mut displays);
        Ok(displays)
    }
}

pub struct X11Backend {
    session: Mutex<Option<Session>>,
}

impl X11Backend {
    pub(super) fn new() -> Self {
        Self {
            session: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Run `f` on the (lazily connected) session; a lost connection is dropped so the next call
    /// reconnects.
    fn with<T>(&self, f: impl FnOnce(&Session) -> XResult<T>) -> Result<T, PlatformError> {
        let mut guard = self.lock();
        if guard.is_none() {
            *guard = Some(Session::connect().map_err(into_platform)?);
        }
        let Some(session) = guard.as_ref() else {
            return Err(PlatformError::Backend("X11 session unavailable".into()));
        };
        match f(session) {
            Ok(value) => Ok(value),
            Err(e) => {
                if e.connection_lost() {
                    *guard = None;
                }
                Err(into_platform(e))
            }
        }
    }
}

fn into_platform(error: X11Error) -> PlatformError {
    PlatformError::Backend(format!("X11: {error}"))
}

impl WindowBackend for X11Backend {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        self.with(|s| Ok(s.windows()?.into_iter().map(|(w, _)| w).collect()))
    }

    fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        self.with(|s| {
            Ok(s.windows()?
                .into_iter()
                .filter(|(w, fullscreen)| w.on_screen && !fullscreen)
                .map(|(w, _)| w)
                .collect())
        })
    }

    fn set_frames(&self, frames: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
        if frames.is_empty() {
            return Ok(());
        }
        self.with(|s| s.set_frames(frames))
    }

    fn focus_window(&self, id: WindowId) -> Result<(), PlatformError> {
        self.with(|s| s.focus(id))
    }

    fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
        self.with(Session::focused)
    }

    fn display_area(&self) -> Result<Rect, PlatformError> {
        primary_area(&self.displays()?)
    }

    fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        self.with(Session::displays)
    }
}
