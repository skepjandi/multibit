// Per-OS placement of the wallpaper window behind every other window.
#pragma once

#include <QString>

class QQuickView;
class QScreen;

namespace placement {

// Called once after QGuiApplication exists and before any window is created.
// Returns false and fills `error` when this session cannot host a wallpaper window
// (the caller exits with code 3).
bool prepareSession(QString *error);

// Configure window flags / attributes that must be set before create().
void prepareWindow(QQuickView *view, QScreen *screen);

// Called after view->create() (native handle exists), before/after show().
// Returns false and fills `error` on failure.
bool attach(QQuickView *view, QScreen *screen, QString *error);

// Called after show(): final geometry / ordering fix-ups.
void settle(QQuickView *view, QScreen *screen);

}  // namespace placement
