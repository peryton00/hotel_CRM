pub mod commands;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

struct AppShutdownState {
    bridge: Mutex<Option<std::process::Child>>,
    shutdown_tx: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    lock_file: Mutex<Option<std::fs::File>>,
    lock_path: PathBuf,
}

impl AppShutdownState {
    fn shutdown(&self) {
        if let Ok(mut bridge) = self.bridge.lock() {
            if let Some(mut child) = bridge.take() {
                log::info!(
                    "Stopping WhatsApp bridge child process (pid {})...",
                    child.id()
                );
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Ok(mut lock) = self.shutdown_tx.lock() {
            if let Some(tx) = lock.take() {
                log::info!("Triggering graceful shutdown for local API server...");
                let _ = tx.send(());
            }
        }
        if let Ok(mut file_guard) = self.lock_file.lock() {
            if file_guard.take().is_some() {
                let _ = std::fs::remove_file(&self.lock_path);
            }
        }
    }
}

fn acquire_single_instance_lock(data_dir: &Path) -> Result<(std::fs::File, PathBuf), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| {
        format!(
            "Failed to create app data directory {}: {e}",
            data_dir.display()
        )
    })?;
    let lock_path = data_dir.join("hotel_crm.lock");

    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // share_mode(0) holds an exclusive OS handle lock that is automatically released on crash/exit.
        opts.share_mode(0);
    }

    let mut file = opts.open(&lock_path).map_err(|e| {
        format!(
            "Lock file {} is held by another instance ({e})",
            lock_path.display()
        )
    })?;

    let _ = writeln!(file, "{}", std::process::id());
    let _ = file.flush();
    Ok((file, lock_path))
}

fn check_port_available(port: u16, service_name: &str) -> bool {
    match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            drop(listener);
            log::info!("Port {port} is available for {service_name}");
            true
        }
        Err(err) => {
            log::warn!(
                "Port {port} conflict detected before starting {service_name}: {err}. Another process may already be listening on 127.0.0.1:{port}."
            );
            false
        }
    }
}

fn start_bridge(
    data_dir: &std::path::Path,
    bridge_secret: &str,
) -> std::io::Result<std::process::Child> {
    let mut cmd = if cfg!(debug_assertions) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../whatsapp-bridge");
        let mut cmd = std::process::Command::new("node");
        cmd.arg(dir.join("index.js"))
            .current_dir(dir)
            .env("WHATSAPP_BRIDGE_SECRET", bridge_secret);
        cmd
    } else {
        let exe = std::env::current_exe()?;
        let dir = exe.with_file_name("whatsapp-bridge");
        let mut cmd = std::process::Command::new(dir.join("node.exe"));
        cmd.arg(dir.join("index.js"))
            .current_dir(dir)
            .env("HOTEL_CRM_WHATSAPP_DATA", data_dir.join("whatsapp"))
            .env("WHATSAPP_PORT", "3001")
            .env("WHATSAPP_BRIDGE_SECRET", bridge_secret);
        cmd
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.spawn()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            commands::check_system_status,
            commands::print_receipt,
            commands::print_escpos_raw,
            commands::open_external_url
        ])
        .setup(|app| {
            log::info!(
                "HOTEL CRM Tauri 2 desktop shell initializing with embedded backend engine..."
            );

            let data_directory = app.path().app_local_data_dir()?;
            let (lock_file, lock_path) = match acquire_single_instance_lock(&data_directory) {
                Ok(lock) => lock,
                Err(reason) => {
                    log::warn!(
                        "Duplicate HOTEL CRM instance prevented ({reason}). Exiting new instance."
                    );
                    std::process::exit(0);
                }
            };

            let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
            let config = hotel_crm_api::config::AppConfig::from_env();
            let bridge_secret = hotel_crm_api::services::whatsapp_service::bridge_secret();

            check_port_available(3000, "Local SQLite API");
            check_port_available(3001, "WhatsApp bridge");

            let bridge = start_bridge(&data_directory, bridge_secret)
                .map_err(|err| {
                    log::error!("WhatsApp bridge could not start: {err}");
                })
                .ok();
            app.manage(AppShutdownState {
                bridge: Mutex::new(bridge),
                shutdown_tx: Mutex::new(Some(shutdown_tx)),
                lock_file: Mutex::new(Some(lock_file)),
                lock_path,
            });
            tauri::async_runtime::spawn(async move {
                if config.is_offline_first {
                    if let Err(error) =
                        hotel_crm_api::server::start_server(config, Some(shutdown_rx)).await
                    {
                        log::error!("Local PostgreSQL API stopped: {error}");
                    }
                } else {
                    log::info!("Starting local SQLite API in {}", data_directory.display());
                    if let Err(error) =
                        hotel_crm_api::local_database::serve(&data_directory, shutdown_rx).await
                    {
                        log::error!("Local SQLite API stopped: {error}");
                    }
                }
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building HOTEL CRM tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app_handle.try_state::<AppShutdownState>() {
                    state.shutdown();
                }
            }
        });
}
