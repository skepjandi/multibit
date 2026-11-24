#!/usr/bin/env python3
"""Send one request to the menu bar helper and print the reply line.

usage: ow-menubar-call.py [--socket PATH] METHOD [JSON_PARAMS]
Socket default: $OPENWINDOW_MENUBAR_SOCKET, else <XDG_RUNTIME_DIR|TMPDIR|/tmp>/openwindow/menubar.sock
"""
import json, os, socket, sys


def default_socket():
    env = os.environ.get("OPENWINDOW_MENUBAR_SOCKET")
    if env:
        return env
    base = os.environ.get("XDG_RUNTIME_DIR") or os.environ.get("TMPDIR") or "/tmp"
    return base.rstrip("/") + "/openwindow/menubar.sock"


def main(argv):
    path = default_socket()
    if len(argv) >= 2 and argv[0] == "--socket":
        path, argv = argv[1], argv[2:]
    if not argv:
        sys.exit(__doc__)
    params = json.loads(argv[1]) if len(argv) > 1 else {}
    request = {"id": 1, "method": argv[0], "params": params}
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(30)
        s.connect(path)
        s.sendall((json.dumps(request) + "\n").encode())
        buf = b""
        while not buf.endswith(b"\n"):
            chunk = s.recv(65536)
            if not chunk:
                break
            buf += chunk
    print(buf.decode().strip())
    return 1 if "error" in json.loads(buf) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
