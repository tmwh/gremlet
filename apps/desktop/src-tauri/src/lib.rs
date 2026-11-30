//! The desktop app: a window around the bundled web build, a tray, and the
//! embedded worker (docs/architecture.md section 12.5, ADR-0032).

mod commands;
#[cfg(test)]
mod tests;
mod tray;

use std::sync::Arc;

use gremlet_desktop_host::{DesktopHost, Paths};
use gremlet_worker::RunOptions;
use tauri::{
    App, AppHandle, Manager as _, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};

pub use commands::{
    api_token, cancel_pairing, clear_api_token, get_instance_url, set_instance_url, start_pairing,
    store_api_token, worker_status,
};

fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// The label of the only window.
pub const MAIN_WINDOW: &str = "main";

/// Only the bundled app may ever be in the webview.
fn is_bundled(url: &tauri::Url) -> bool {
    matches!(url.scheme(), "tauri" | "about") || url.host_str() == Some("tauri.localhost")
}

/// Show the main window, creating it when it does not exist.
pub fn show_window(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        window.show()?;
        window.unminimize()?;
        return window.set_focus();
    }
    let window = WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::App("index.html".into()))
        .title("Gremlet")
        .inner_size(1180.0, 780.0)
        .min_inner_size(720.0, 520.0)
        .on_navigation(is_bundled)
        .build()?;
    let hidden = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = hidden.hide();
        }
    });
    Ok(())
}

/// Stop the worker through its cancellation token, then leave.
fn quit(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(host) = app.try_state::<Arc<DesktopHost>>() {
            host.shutdown().await;
        }
        app.exit(0);
    });
}

/// Leave the same way Quit does when the process is asked to stop.
#[cfg(unix)]
fn quit_on_signals(app: &AppHandle) {
    use tokio::signal::unix::{SignalKind, signal};
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (Ok(mut term), Ok(mut int)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
        ) else {
            return;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
        quit(&app);
    });
}

fn setup(app: &mut App, host: &Arc<DesktopHost>) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(unix)]
    quit_on_signals(app.handle());
    host.start_worker();
    tray::build(app.handle(), host)?;
    show_window(app.handle())?;
    Ok(())
}

/// Run the app until the member quits it.
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let host = Paths::from_env()
        .and_then(|paths| DesktopHost::new(paths, RunOptions::default()))
        .expect("the desktop host could not start");
    let app = tauri::Builder::default()
        .manage(Arc::clone(&host))
        .invoke_handler(tauri::generate_handler![
            get_instance_url,
            set_instance_url,
            worker_status,
            start_pairing,
            cancel_pairing,
            api_token,
            store_api_token,
            clear_api_token,
        ])
        .setup({
            let host = Arc::clone(&host);
            move |app| setup(app, &host)
        })
        .build(context())
        .expect("the desktop app could not be built");
    app.run(|app, event| match event {
        RunEvent::ExitRequested {
            api, code: None, ..
        } => {
            api.prevent_exit();
            quit(app);
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = show_window(app);
        }
        _ => {}
    });
}
