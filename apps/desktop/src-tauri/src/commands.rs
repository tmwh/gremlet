//! The IPC surface: the only native code the webview can call. Each command
//! is also listed in `build.rs` and in `capabilities/main.json`, which scopes
//! them to the main window.

use std::sync::Arc;

use gremlet_desktop_host::{DesktopHost, PairingInfo, WorkerView};
use tauri::{AppHandle, Runtime, State};

use crate::attention::Report;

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

/// The bearer token of the saved instance, or none when signed out. The web
/// app keeps it in memory only; it is never written to the webview's storage.
#[tauri::command]
pub fn api_token(host: Host<'_>) -> Result<Option<String>, String> {
    host.api_token().map_err(|error| error.to_string())
}

/// Keep the token that signing in as a `native` client returned.
#[tauri::command]
pub fn store_api_token(host: Host<'_>, token: String) -> Result<(), String> {
    host.store_api_token(&token)
        .map_err(|error| error.to_string())
}

/// Forget the token (signing out).
#[tauri::command]
pub fn clear_api_token(host: Host<'_>) -> Result<(), String> {
    host.clear_api_token().map_err(|error| error.to_string())
}

/// Give up on a pairing that is waiting for confirmation.
#[tauri::command]
pub fn cancel_pairing(host: Host<'_>) {
    host.cancel_pairing();
}

/// What the webview read of the member's inbox: the newest open asks, how many
/// need them, and how many issues are being worked on. Notifications, the tray
/// and keeping the computer awake follow from it.
#[tauri::command]
pub fn report_attention<R: Runtime>(app: AppHandle<R>, report: Report) -> Result<(), String> {
    crate::attend(&app, report.checked()?);
    Ok(())
}

/// Quit after the member answered the question the web app drew.
#[tauri::command]
pub fn quit_app<R: Runtime>(app: AppHandle<R>) {
    crate::quit(&app);
}
