# Downloads

`multibit-downloads` is the download manager behind the `downloads.*` protocol methods. It runs
segmented, resumable HTTP(S) downloads and BitTorrent (magnet links, `.torrent` files and URLs)
behind one queue. The glue is `crates/multibit-core/src/modules/downloads.rs` (a `Module`); the
JSON dispatch lives in the crate itself (`DownloadsService`), which owns a private two-thread tokio
runtime so the daemon's synchronous request handler needs no async plumbing. `Module::shutdown`
stops every transfer, saves resume state and stops the runtime.

## Protocol

`Download` = `{id, kind: "http"|"torrent", url, filename, path, state, total, downloaded, speed,
connections, error, created_at, files}`. `state` is `queued | downloading | paused | completed |
failed | seeding`. `total` is `null` while unknown, `files` is `null` for HTTP downloads,
`speed` is bytes/s (smoothed), `connections` counts open HTTP connections or connected peers.

| Method | Params | Result |
| --- | --- | --- |
| `downloads.add` | `{url, dir?, filename?, connections?=8, headers?, peers?}` | `Download` |
| `downloads.list` | none | `[Download]` |
| `downloads.get` / `pause` / `resume` / `cancel` | `{id}` | `Download` |
| `downloads.remove` | `{id, delete_file?=false}` | `{id, removed, deleted_file}` |
| `downloads.set_limit` | `{bytes_per_sec: u64 \| null}` (required; `null`/`0` = unlimited) | `settings` |
| `downloads.set_max_active` | `{count}` (1..64) | `settings` |
| `downloads.settings` | none | `{limit, max_active, default_dir}` |

`url` is `http(s)://`, `magnet:?xt=urn:btih:…`, an `http(s)` URL ending in `.torrent`, or an
absolute path to a `.torrent` file. Every other scheme (`file:`, `ftp:`, `data:` …) is refused with
`unsupported URL scheme`. `dir` must be absolute and contain no `..` (default: `~/Downloads`).
`filename` (HTTP only) must be a plain name; separators and `..` are rejected, reserved/illegal
characters are replaced. `peers` (torrents) is a list of `ip:port` strings to try first. Errors are
plain strings from the typed `Error` enum; there are no empty successes.

Semantics:

- `pause`: stops the transfer, keeps data. Pausing a seeding torrent just stops seeding (state
  `completed`). `resume` works on `paused`, `failed` and `completed` torrents (seeds again).
- `cancel`: stops, deletes partial data (HTTP `.part` file; torrent files), state `failed`, error
  `"cancelled"`. `resume` starts it from scratch. Refused for completed/seeding downloads.
- `remove`: forgets the download. Unfinished data is always deleted; a finished file only with
  `delete_file`. A running download is stopped first and disappears from `list` immediately.
- `max_active` limits concurrently *downloading* items; extras stay `queued` (FIFO by id).
  Seeding torrents do not take a slot. Default 3.
- The limit applies to HTTP (shared token bucket across all connections) and torrent download rate.

## HTTP engine (`http.rs`)

- A one-byte ranged GET (`Range: bytes=0-0`) probes size, range support, validators and filename.
  `206` → ranged; plain `200` → single stream fallback (the probe response is reused, no extra
  request); `416` → empty file.
- Ranged files are split into up to `connections` segments over a pre-sized `<name>.part` file,
  written with positional writes (no seeking, no shared cursor). When a worker runs out of
  segments it splits the largest running one (work stealing), so connections stay busy to the end.
- Resume safety: each segment tracks `committed` (bytes handed to the OS). Every 2 s and on stop,
  the segment map plus ETag/Last-Modified and total are persisted. On resume the map is trusted only
  if it tiles `[0,total)` exactly, the `.part` file has the right length and the validators match;
  otherwise the download restarts in place. `If-Range` guards every range request; a `200` where a
  `206` was expected, or a changed total, fails with "the remote file changed" (resume restarts).
- Transient errors (timeouts, 5xx, 429, resets) retry with exponential backoff (6 tries, reset by
  progress); 4xx and redirect-policy failures are fatal. The file is `fsync`ed, then renamed to a
  collision-free final name (`name (1).ext`).
- Redirects: at most 10, only to `http`/`https`, never `https` → `http`.
- Filenames come from `Content-Disposition` (RFC 6266 incl. `filename*`), else the final URL, and
  always pass `sanitize_filename`: one path component, no control/illegal characters, no leading
  dots, Windows reserved names prefixed, length bounded. Name collisions with other downloads and
  existing files get ` (n)` suffixes.
- Custom `headers` are sent on every request; `Range`, `If-Range`, `Host`, `Content-Length`,
  `Transfer-Encoding`, `Connection`, `Accept-Encoding` are engine-owned and rejected.

## Torrent engine (`torrent.rs`)

Uses `librqbit` 9 (pure Rust, rustls, builds on stable; 8.1.1 dropped every connection to aria2 and
Transmission on an extended message it could not parse). One lazily created session per daemon
(first free listen port in 42000–42099, DHT table persisted to `dht.json`, UPnP off). Magnets are resolved via
DHT/trackers/`peers`; with none of these the download fails with "no known way to resolve peers".
With DHT off and no tracker in the link, `peers` must answer within 10 s or the download fails.
Metadata is cached as `<state>/torrents/<id>.torrent`. Multi-file torrents go into
`<dir>/<torrent name>/…`; `files` lists `{path,size}`. Existing data is verified, not re-downloaded,
so an interrupted torrent resumes after restart and an already-complete one goes straight to
`seeding`. Seeding does not survive a daemon restart (it becomes `completed`; `resume` seeds again).

## Persistence

`<data_dir>/downloads/records/<id>.json` (atomic write + fsync + rename; the directory is `0700`
on Unix because records may contain request headers), `settings.json` (limit, max_active),
`torrents/`, `dht.json`. On start, `downloading` records are queued again, unreadable records are
skipped with a log line. Command lines and header values are never logged.

## Verification status

Verified on macOS (`cargo test -p multibit-downloads`, `cargo test -p multibit-core`, clippy
`-D warnings`): byte-identical multi-connection download against a local Range server; no-Range
fallback; pause/resume transfers only in-flight bytes twice; queue / `max_active`; speed limit
(loose bounds); restart persistence (paused and mid-transfer); cancel/remove (running, finished,
`delete_file`); filename sanitisation and `Content-Disposition` traversal; `dir`/`filename`
traversal rejection; redirects, redirect loops, redirects to `file:`; scheme refusal; header
handling; `.torrent` parse + local verify + seeding, pause/resume of a seed, invalid torrent input,
unresolvable magnets.

Not verified on this machine:

- **Linux and Windows builds.** Cross `cargo check` cannot run here: `ring` and `aws-lc-sys`
  (via rustls and librqbit) compile C and need a target C toolchain/headers that this Mac lacks.
  The crate has no OS-specific code except `write_at` (`FileExt::write_all_at` on Unix,
  `seek_write` loop on Windows).
- The `https → http` downgrade refusal is covered by a unit test of the decision function
  (`redirect_verdict`), not by a live TLS server.
- Public-swarm DHT discovery. Torrent transfers were run against aria2 as seeder and as leecher over
  loopback with a local tracker and `peers` (single-file, multi-file, magnet metadata fetch, pause,
  resume, rate limit, checksums matched).
