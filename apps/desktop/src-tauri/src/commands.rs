//! The IPC surface: the only native code the webview can call. Each command
//! is also listed in `build.rs` and in `capabilities/main.json`, which scopes
//! them to the main window.

use std::sync::Arc;

use gremlet_desktop_host::{DesktopHost, PairingInfo, WorkerView};
use tauri::State;

type Host<'a> = State<'a, Arc<DesktopHost>>;

/// The instance origin the member chose, or none at first start.
#[tauri::command]
pub fn get_instance_url(host: Host<'_>) -> Result<Option<String>, String> {
    host.instance_url().map_err(|error| error.to_string())
}

/// Validate and save the instance origin; returns it normalised.
#[tauri::command]
pub fn set_instance_url(host: Host<'_>, url: String) -> Result<String, String> {
    host.set_instance_url(&url)
        .map_err(|error| error.to_string())
}

/// The embedded worker's state.
#[tauri::command]
pub fn worker_status(host: Host<'_>) -> WorkerView {
    host.view()
}

/// Start pairing this computer with the saved instance.
#[tauri::command]
pub async fn start_pairing(host: Host<'_>) -> Result<PairingInfo, String> {
    host.inner()
        .start_pairing()
        .await
        .map_err(|error| error.to_string())
}

/// Give up on a pairing that is waiting for confirmation.
#[tauri::command]
pub fn cancel_pairing(host: Host<'_>) {
    host.cancel_pairing();
}
