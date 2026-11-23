# Ports & Stats

> Crate reference for `openwindow-ports` and `openwindow-stats`. Daemon methods and behaviour: [system-monitor.md](system-monitor.md).

## Ports (`openwindow-ports`)

`list()` returns every listening socket as:

```json
{ "protocol": "TCP", "address": "127.0.0.1", "port": 8080, "pid": 4242,
  "process_name": "node", "process_path": "/usr/local/bin/node" }
```

Port 0 is excluded; sorted by port, pid, protocol. Visibility depends on OS permissions: without elevation some processes' sockets may be missing.

- `find(port)` – listeners on one port.
- `kill_port(port, force)` – signals every non-protected owner; `Vec<u32>` of signalled pids.
- `terminate(pid)` – legacy forced kill (`ports.kill`).
- `process::kill(pid, force)` / `process::set_priority(pid, Priority)` – unix `kill`/`setpriority`, Windows `TerminateProcess`/`SetPriorityClass`.
- `process::is_protected(pid)` – pid 0, 1, the daemon and its parent.

`PortsError`: `Enumerate`, `Refused`, `NoSuchProcess`, `PermissionDenied`, `Failed { pid, reason }`, `NothingListening`.

## Stats (`openwindow-stats`)

- `Collector::snapshot()` (`stats.snapshot`): hostname, os, uptime, `cpu_percent`, `cpu_per_core`, `memory {total, used, swap_total, swap_used}`, `disks`, `networks` (totals and deltas), `top_processes` (10 by CPU). Deltas are relative to the previous snapshot, so the first value after daemon start is unreliable.
- `Monitor` – 1 Hz sampler thread over a `DataSource` (`SysinfoSource`) with an injectable `Clock`; owns the 3600-sample `History` ring buffer and the `AlertEngine` (rules persisted as JSON).
- `ProcessLister` – sortable/filterable process list (`SortKey`: cpu, memory, pid, name); no command lines or environments.
- `sensors::read()` – temperatures, battery, GPUs; unavailable hardware is absent.

Not collected: per-process disk/network I/O.
