use interprocess::local_socket::{
    tokio::{prelude::*, Stream},
    GenericFilePath, GenericNamespaced, ListenerOptions,
};
use openwindow_core::{
    ipc::{endpoint, Endpoint},
    Request, Response, Service,
};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Service::tick runs this often; it throttles itself while window notifications are active.
const TICK: std::time::Duration = std::time::Duration::from_millis(500);

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let endpoint = endpoint();
    openwindow_core::ipc::prepare(&endpoint)?;
    let name = match endpoint.clone() {
        Endpoint::Path(path) => path.to_fs_name::<GenericFilePath>()?,
        Endpoint::Namespaced(name) => name.to_ns_name::<GenericNamespaced>()?,
    };
    let listener = ListenerOptions::new().name(name).create_tokio()?;
    let config_path = openwindow_config::config_file();
    let service = Arc::new(Service::with_config_file(
        openwindow_platform::default_backend(),
        Some(config_path.clone()),
    ));
    if let Some(error) = service.config_error() {
        eprintln!(
            "openwindowd: {} not applied, using defaults: {error}",
            config_path.display()
        );
    }
    // Missing permissions never stop the daemon: hotkeys report it and retry.
    service.start_hotkeys(openwindow_platform::default_hotkeys());
    eprintln!(
        "openwindowd {} listening on {:?}",
        env!("CARGO_PKG_VERSION"),
        endpoint
    );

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
                let service = Arc::clone(&service);
                tokio::task::spawn_blocking(move || service.tick());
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
