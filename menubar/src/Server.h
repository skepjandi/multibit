#pragma once
// Owner: NativeCore. JSON-lines server on <runtime dir>/openwindow/menubar.sock (mode 0700 dir,
// stale-socket cleanup, refuses a second instance). Requests are parsed off the main thread and
// handlers run on the main thread (dispatch_sync, so a handler may spin the main run loop).
// Also registers menubar.status and installs SIGTERM/SIGINT handling.
#define OW_MENUBAR_VERSION "0.0.1"

// Socket path: $OPENWINDOW_MENUBAR_SOCKET, else <XDG_RUNTIME_DIR|TMPDIR|/tmp>/openwindow/menubar.sock.
const char *OWServerSocketPath(void);
// Binds and listens (does not accept yet). Exits the process with status 1 and a message when
// another helper already answers on the socket. Call first thing in main, before any UI.
void OWServerPrepare(void);
// Registers menubar.status and starts accepting connections. Call last.
void OWServerStart(void);
