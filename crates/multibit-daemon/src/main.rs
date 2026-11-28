use interprocess::local_socket::{
    tokio::{prelude::*, Stream},
    GenericFilePath, GenericNamespaced, ListenerOptions,
};
use multibit_core::{
    ipc::{endpoint, Endpoint},
    Request, Response, Service,
};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Service::tick runs this often; it throttles itself while window notifications are active.
const TICK: std::time::Duration = std::time::Duration::from_millis(500);

/// Automatic restarts allowed per start of the daemon, so a grant this process can never see
/// (for example one given to a different program) cannot restart it forever.
const MAX_AUTO_RESTARTS: u32 = 2;
const RESTARTS_ENV: &str = "MULTIBIT_AUTO_RESTARTS";
/// How often to look for a permission granted since the daemon started.
const PERMISSION_CHECK_EVERY: u32 = 20;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    // `multibitd --permission-probe` prints this process's permission states and exits. A fresh
    // process sees what the OS says now; the running daemon can keep an old answer.
    if std::env::args().nth(1).as_deref() == Some("--permission-probe") {
        println!("{}", multibit_platform::permissions::probe_json());
        return Ok(());
    }
    let endpoint = endpoint();
    multibit_core::ipc::prepare(&endpoint)?;
    let name = match endpoint.clone() {
        Endpoint::Path(path) => path.to_fs_name::<GenericFilePath>()?,
        Endpoint::Namespaced(name) => name.to_ns_name::<GenericNamespaced>()?,
    };
    let listener = ListenerOptions::new().name(name).create_tokio()?;
    let config_path = multibit_config::config_file();
    let service = Arc::new(Service::with_config_file(
        multibit_platform::default_backend(),
        Some(config_path.clone()),
    ));
    if let Some(error) = service.config_error() {
        eprintln!(
            "multibitd: {} not applied, using defaults: {error}",
            config_path.display()
        );
    }
    // Missing permissions never stop the daemon: hotkeys report it and retry.
    service.start_hotkeys(multibit_platform::default_hotkeys());
    eprintln!(
        "multibitd {} listening on {:?}",
        env!("CARGO_PKG_VERSION"),
        endpoint
    );

    let restart = Arc::new(tokio::sync::Notify::new());
    let auto_restarts: u32 = std::env::var(RESTARTS_ENV)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut ticks: u32 = 0;
    let mut restart_requested = false;
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    loop {
        #[cfg(unix)]
        let terminated = terminate.recv();
        #[cfg(not(unix))]
        let terminated = std::future::pending::<Option<()>>();
        tokio::select! {
            accepted = listener.accept() => {
                let stream = accepted?;
                let service = Arc::clone(&service);
                tokio::spawn(async move {
                    if let Err(error) = serve(stream, service).await {
                        eprintln!("connection closed: {error}");
                    }
                });
            }
            _ = ticker.tick() => {
                ticks = ticks.wrapping_add(1);
                let check_permissions = auto_restarts < MAX_AUTO_RESTARTS
                    && ticks % PERMISSION_CHECK_EVERY == 0;
                let service = Arc::clone(&service);
                let restart = Arc::clone(&restart);
                tokio::task::spawn_blocking(move || {
                    service.tick();
                    // Only while something required is still missing here: a grant made
                    // since start is invisible to this process until it restarts.
                    if check_permissions && !multibit_platform::permissions::required_granted_here() {
                        multibit_platform::permissions::statuses();
                    }
                    if multibit_platform::permissions::restart_wanted() {
                        restart.notify_one();
                    }
                });
            }
            _ = restart.notified(), if auto_restarts < MAX_AUTO_RESTARTS => {
                restart_requested = true;
                break;
            }
            _ = tokio::signal::ctrl_c() => break,
            _ = terminated => break,
        }
    }
    // Windows parked by a workspace switch must not be left off-screen.
    // On a blocking thread: modules may own runtimes that must not be dropped from async code.
    let _ = tokio::task::spawn_blocking(move || {
        service.shutdown();
        drop(service);
    })
    .await;
    if restart_requested {
        return reexec(auto_restarts + 1);
    }
    Ok(())
}

/// Replace this process with a fresh copy of itself (same pid, same arguments) so permissions
/// the user granted meanwhile apply. Only reached after the service shut down cleanly.
#[cfg(unix)]
fn reexec(count: u32) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    eprintln!("multibitd: a permission was granted; restarting to apply it");
    let error = std::process::Command::new(std::env::current_exe()?)
        .args(std::env::args_os().skip(1))
        .env(RESTARTS_ENV, count.to_string())
        .exec();
    Err(error)
}

#[cfg(not(unix))]
fn reexec(_count: u32) -> std::io::Result<()> {
    Ok(())
}

async fn serve(stream: Stream, service: Arc<Service>) -> std::io::Result<()> {
    let mut lines = BufReader::new(&stream).lines();
    while let Some(line) = lines.next_line().await? {
        let service = Arc::clone(&service);
        let response = match serde_json::from_str::<Request>(&line) {
            Ok(request) => tokio::task::spawn_blocking(move || service.handle(request))
                .await
                .unwrap_or_else(|e| Response::err(0, e.to_string())),
            Err(error) => Response::err(0, format!("invalid request: {error}")),
        };
        let mut out = serde_json::to_vec(&response).map_err(std::io::Error::other)?;
        out.push(b'\n');
        (&stream).write_all(&out).await?;
    }
    Ok(())
}
