// Windows: attach to the WorkerW window behind the desktop icons (Progman 0x052C trick).
#include "Placement.h"

#include <QGuiApplication>
#include <QQuickView>
#include <QScreen>

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

namespace placement {

namespace {

BOOL CALLBACK findWorkerW(HWND top, LPARAM out) {
    if (FindWindowExW(top, nullptr, L"SHELLDLL_DefView", nullptr)) {
        // The WorkerW sibling after the one hosting the icons is our parent.
        HWND worker = FindWindowExW(nullptr, top, L"WorkerW", nullptr);
        if (worker) *reinterpret_cast<HWND *>(out) = worker;
    }
    return TRUE;
}

HWND desktopHost() {
    HWND progman = FindWindowW(L"Progman", nullptr);
    if (!progman) return nullptr;
    DWORD_PTR result = 0;
    SendMessageTimeoutW(progman, 0x052C, 0xD, 0x1, SMTO_NORMAL, 1000, &result);
    SendMessageTimeoutW(progman, 0x052C, 0, 0, SMTO_NORMAL, 1000, &result);
    HWND worker = nullptr;
    EnumWindows(findWorkerW, reinterpret_cast<LPARAM>(&worker));
    // Windows 11 24H2 keeps the wallpaper layer as a child of Progman itself.
    if (!worker) {
        HWND child = FindWindowExW(progman, nullptr, L"WorkerW", nullptr);
        worker = child ? child : progman;
    }
    return worker;
}

}  // namespace

bool prepareSession(QString *) { return true; }

void prepareWindow(QQuickView *view, QScreen *screen) {
    view->setScreen(screen);
    view->setFlags(Qt::FramelessWindowHint | Qt::Tool | Qt::WindowDoesNotAcceptFocus
                   | Qt::WindowTransparentForInput);
}

bool attach(QQuickView *view, QScreen *screen, QString *error) {
    HWND host = desktopHost();
    if (!host) {
        if (error) *error = QStringLiteral("could not find the Progman/WorkerW desktop window");
        return false;
    }
    HWND self = reinterpret_cast<HWND>(view->winId());
    LONG_PTR style = GetWindowLongPtrW(self, GWL_STYLE);
    style &= ~(WS_POPUP | WS_CAPTION | WS_THICKFRAME);
    style |= WS_CHILD | WS_VISIBLE;
    SetWindowLongPtrW(self, GWL_STYLE, style);
    LONG_PTR ex = GetWindowLongPtrW(self, GWL_EXSTYLE);
    ex |= WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
    SetWindowLongPtrW(self, GWL_EXSTYLE, ex);
    if (!SetParent(self, host)) {
        if (error) *error = QStringLiteral("SetParent onto the desktop window failed");
        return false;
    }
    // Child coordinates are relative to the host; convert from virtual-desktop pixels.
    const qreal dpr = screen->devicePixelRatio();
    const QRect g = screen->geometry();
    POINT origin{static_cast<LONG>(g.x() * dpr), static_cast<LONG>(g.y() * dpr)};
    ScreenToClient(host, &origin);
    SetWindowPos(self, HWND_BOTTOM, origin.x, origin.y, static_cast<int>(g.width() * dpr),
                 static_cast<int>(g.height() * dpr), SWP_NOACTIVATE | SWP_SHOWWINDOW);
    return true;
}

void settle(QQuickView *, QScreen *) {}

}  // namespace placement
