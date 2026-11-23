# System Monitor

> Daemon methods for processes, ports, performance history, sensors and alerts. Crates: `openwindow-stats` (sampling, history, sensors, alerts, process listing), `openwindow-ports` (listeners, kill, priority). Protocol glue: `crates/openwindow-core/src/modules/system.rs`. Crate-level detail: [ports-and-stats.md](ports-and-stats.md).

`stats.snapshot`, `ports.list` and `ports.kill` are unchanged and still live in `service.rs`.

## Methods

| Method | Params | Result |
|--------|--------|--------|
| `processes.list` | `sort?` (`cpu` default, `memory`, `pid`, `name`), `limit?` (200), `filter?` (case-insensitive name substring) | `[{pid, parent_pid, name, cpu_percent, memory, status, user}]` |
| `processes.kill` | `pid`, `force?` (false) | `null` |
| `processes.set_priority` | `pid`, `priority`: `low`\|`normal`\|`high` | `null` |
| `ports.find` | `port` | `[{protocol, address, port, pid, process_name, process_path}]` (empty list when nothing listens) |
| `ports.kill_port` | `port`, `force?` | `{killed: [pid]}`; error if nothing listens |
| `stats.history` | `seconds?` (300, buffer holds 3600) | `[{t, cpu, memory_used, memory_total, net_rx_per_sec, net_tx_per_sec, disk_read_per_sec?, disk_write_per_sec?}]` oldest first, `t` = unix seconds |
| `stats.sensors` | none | `{temperatures:[{label,celsius}], battery:{percent,charging,minutes_remaining}\|null, gpus:[{name,utilization,memory_used,memory_total,temperature}]}` |
| `alerts.set` | `rules:[{id, metric: cpu\|memory\|disk\|temperature, above, for_secs}]` | `{rules, active, history}` |
| `alerts.list` | none | `{rules:[...], active:[{rule_id,since,value}], history:[{rule_id,started,ended,peak}]}` |

Errors are strings (`PortsError` / `AlertError` messages, parameter validation). Never an empty success: killing a missing pid is `no process with pid N`, a port with no listener is `nothing listening on port N`.

## Behaviour

- **Sampler.** `System::new()` starts a 1 Hz background thread (`Monitor`) feeding a 3600-sample ring buffer (one hour). Network/disk values are per-second deltas; the first sample after start has no deltas. `disk_*_per_sec` are omitted from a sample when the source has no reading. `shutdown()` stops the thread.
- **Process list.** `cpu_percent` is share of one core (can exceed 100). Command lines and environments are never exposed. The first call after daemon start has CPU 0 (needs two refreshes); later calls reuse the lister's state.
- **Safety.** `processes.kill`, `processes.set_priority`, `ports.kill` and `ports.kill_port` refuse pids 0, 1, the daemon itself and its parent (launcher). `kill_port` skips protected owners; refuses if they are the only owners; returns the pids actually signalled, and errors only if every attempt failed. Unix: `force` selects SIGKILL, otherwise SIGTERM. Windows: always `TerminateProcess` (`force` has no effect). Priority: unix `setpriority` (low/normal/high -> nice 10/0/-5; raising needs privileges -> permission denied), Windows `SetPriorityClass` (below normal / normal / above normal).
- **Alerts.** Rules fire when the metric stays above `above` for `for_secs` consecutive seconds; they clear when it drops. `disk` = used % of the fullest disk, `temperature` = hottest sensor °C. Rules are validated (non-empty unique ids, finite thresholds) and persisted to `<data_dir>/alerts.json`, reloaded at daemon start. History is capped at 500 entries and is in-memory only.
- **Sensors.** Temperatures from sysinfo components (often empty on Apple Silicon and VMs). Battery: macOS `pmset -g batt`, Linux `/sys/class/power_supply`, Windows `GetSystemPowerStatus`; `null` on desktops. GPU: macOS `ioreg -c IOAccelerator` (name, utilization, memory when exposed), Linux `/sys/class/drm` and `nvidia-smi`, Windows `nvidia-smi` only (other vendors: absent list). Missing hardware is simply absent, not an error.

## Verification status

- Verified on macOS: unit tests in both crates (parsers for pmset/ioreg/sysfs fixtures, ring buffer, alert engine with a fake clock, sorting/filtering, protected pids), clippy clean, live daemon run (see the final report of the slice).
- Cross-compiled only (not run): Linux and Windows `cargo check --tests` of both crates. Windows battery, priority, termination and Linux sysfs/DRM readers are unverified at runtime.
