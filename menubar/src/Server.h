#pragma once
// Owner: NativeCore. JSON-lines server on <runtime dir>/openwindow/menubar.sock (mode 0700 dir,
// stale-socket cleanup, refuses a second instance). Requests are parsed off the main thread and
// handlers run on the main thread. Also registers menubar.status.
void OWServerStart(void);
