// Linux: X11 desktop-type window (EWMH) or Wayland wlr-layer-shell via LayerShellQt.
#include "Placement.h"

#include <QGuiApplication>
#include <QQuickView>
#include <QScreen>

#include <QtGui/qguiapplication_platform.h>

#include <cstdlib>
#include <cstring>
#include <xcb/xcb.h>

#ifdef OPENWINDOW_LIVE_LAYER_SHELL
#include <LayerShellQt/Window>
#endif

namespace placement {

namespace {

bool isWayland() { return QGuiApplication::platformName().startsWith(QLatin1String("wayland")); }
bool isX11() { return QGuiApplication::platformName() == QLatin1String("xcb"); }

xcb_atom_t intern(xcb_connection_t *c, const char *name) {
    xcb_intern_atom_cookie_t ck = xcb_intern_atom(c, 0, static_cast<uint16_t>(std::strlen(name)), name);
    xcb_intern_atom_reply_t *r = xcb_intern_atom_reply(c, ck, nullptr);
    if (!r) return XCB_ATOM_NONE;
    const xcb_atom_t a = r->atom;
    free(r);
    return a;
}

void setAtomList(xcb_connection_t *c, xcb_window_t w, const char *prop,
                 std::initializer_list<const char *> values) {
    xcb_atom_t list[8];
    uint32_t n = 0;
    for (const char *v : values) {
        const xcb_atom_t a = intern(c, v);
        if (a != XCB_ATOM_NONE && n < 8) list[n++] = a;
    }
    xcb_change_property(c, XCB_PROP_MODE_REPLACE, w, intern(c, prop), XCB_ATOM_ATOM, 32, n, list);
}

}  // namespace

bool prepareSession(QString *error) {
    if (isX11()) return true;
    if (isWayland()) {
#ifdef OPENWINDOW_LIVE_LAYER_SHELL
        return true;
#else
        if (error)
            *error = QStringLiteral(
                "Wayland session without wlr-layer-shell support: openwindow-live was built "
                "without LayerShellQt. Rebuild with LayerShellQt installed or run under X11/XWayland "
                "(QT_QPA_PLATFORM=xcb).");
        return false;
#endif
    }
    if (error)
        *error = QStringLiteral("unsupported Qt platform plugin '%1'")
                     .arg(QGuiApplication::platformName());
    return false;
}

void prepareWindow(QQuickView *view, QScreen *screen) {
    view->setScreen(screen);
    if (isX11()) {
        view->setFlags(Qt::FramelessWindowHint | Qt::WindowDoesNotAcceptFocus
                       | Qt::WindowTransparentForInput | Qt::WindowStaysOnBottomHint);
    } else {
        view->setFlags(Qt::FramelessWindowHint | Qt::WindowDoesNotAcceptFocus
                       | Qt::WindowTransparentForInput);
    }
}

bool attach(QQuickView *view, QScreen *screen, QString *error) {
    if (isX11()) {
        auto *x11 = qGuiApp->nativeInterface<QNativeInterface::QX11Application>();
        xcb_connection_t *c = x11 ? x11->connection() : nullptr;
        if (!c) {
            if (error) *error = QStringLiteral("no X11 connection");
            return false;
        }
        const xcb_window_t w = static_cast<xcb_window_t>(view->winId());
        setAtomList(c, w, "_NET_WM_WINDOW_TYPE", {"_NET_WM_WINDOW_TYPE_DESKTOP"});
        setAtomList(c, w, "_NET_WM_STATE",
                    {"_NET_WM_STATE_BELOW", "_NET_WM_STATE_STICKY", "_NET_WM_STATE_SKIP_TASKBAR",
                     "_NET_WM_STATE_SKIP_PAGER"});
        const uint32_t all = 0xFFFFFFFFu;  // _NET_WM_DESKTOP: all desktops
        xcb_change_property(c, XCB_PROP_MODE_REPLACE, w, intern(c, "_NET_WM_DESKTOP"),
                            XCB_ATOM_CARDINAL, 32, 1, &all);
        xcb_flush(c);
        return true;
    }
#ifdef OPENWINDOW_LIVE_LAYER_SHELL
    if (isWayland()) {
        if (auto *ls = LayerShellQt::Window::get(view)) {
            ls->setLayer(LayerShellQt::Window::LayerBackground);
            ls->setAnchors(LayerShellQt::Window::Anchors(
                LayerShellQt::Window::AnchorTop | LayerShellQt::Window::AnchorBottom
                | LayerShellQt::Window::AnchorLeft | LayerShellQt::Window::AnchorRight));
            ls->setExclusiveZone(-1);
            ls->setKeyboardInteractivity(LayerShellQt::Window::KeyboardInteractivityNone);
            ls->setScope(QStringLiteral("openwindow-live"));
            ls->setScreenConfiguration(LayerShellQt::Window::ScreenFromQWindow);
            return true;
        }
        if (error) *error = QStringLiteral("compositor does not support wlr-layer-shell");
        return false;
    }
#endif
    (void)screen;
    if (error) *error = QStringLiteral("unsupported session");
    return false;
}

void settle(QQuickView *view, QScreen *screen) {
    if (isX11()) view->setGeometry(screen->geometry());
}

}  // namespace placement
