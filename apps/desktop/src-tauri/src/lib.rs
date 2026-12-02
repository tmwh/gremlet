//! The desktop app: a window around the bundled web build, a tray, and the
//! embedded worker (docs/architecture.md section 12.5, ADR-0032).

mod attention;
mod awake;
mod commands;
#[cfg(test)]
mod tests;
mod tray;

use std::sync::{Arc, Mutex, MutexGuard};

use gremlet_desktop_host::{DesktopHost, Paths};
use gremlet_worker::RunOptions;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{
    App, AppHandle, Emitter as _, Manager as _, RunEvent, Runtime, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::MacosLauncher;

use attention::{Ask, Attention, Report};
use awake::Awake;

pub use commands::{
    api_token, cancel_pairing, clear_api_token, get_instance_url, quit_app, report_attention,
    set_instance_url, start_pairing, store_api_token, worker_status,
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Create the main window, shown or hidden. Closing it only hides it, and its
/// page is not throttled while hidden: it is what reads the inbox for the
/// notifications and the tray.
fn create_window<R: Runtime>(app: &AppHandle<R>, visible: bool) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::App("index.html".into()))
        .title("Gremlet")
        .inner_size(1180.0, 780.0)
        .min_inner_size(720.0, 520.0)
        .visible(visible)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .on_navigation(is_bundled)
        .build()?;
    let hidden = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = hidden.hide();
        }
        WindowEvent::Focused(true) => open_announced(hidden.app_handle()),
        _ => {}
    });
    Ok(())
}

/// Show the main window, creating it when it does not exist.
pub fn show_window<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return create_window(app, true);
    };
    window.show()?;
    window.unminimize()?;
    window.set_focus()
}

/// Show the window and have the web app open an issue.
pub fn open_issue<R: Runtime>(app: &AppHandle<R>, key: &str) {
    let _ = show_window(app);
    let _ = app.emit_to(MAIN_WINDOW, "open-issue", key);
}

/// Coming forward just after a notification counts as clicking it.
fn open_announced<R: Runtime>(app: &AppHandle<R>) {
    let key = lock(&app.state::<Mutex<Attention>>()).take_announced();
    if let Some(key) = key {
        let _ = app.emit_to(MAIN_WINDOW, "open-issue", key);
    }
}

fn notify<R: Runtime>(app: &AppHandle<R>, asks: &[Ask]) {
    let Some(notification) = app.try_state::<tauri_plugin_notification::Notification<R>>() else {
        return;
    };
    let watching = app.get_webview_window(MAIN_WINDOW).is_some_and(|window| {
        window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
    });
    if watching {
        return;
    }
    for ask in asks {
        let shown = notification
            .builder()
            .title(format!("{} needs you", ask.key))
            .body(&ask.title)
            .show();
        match shown {
            Ok(()) => lock(&app.state::<Mutex<Attention>>()).announce(&ask.key),
            Err(error) => tracing::warn!(%error, "cannot show a notification"),
        }
    }
}

/// Hold or release the sleep assertion from the setting and the work now.
pub fn reconcile_awake<R: Runtime>(app: &AppHandle<R>) {
    let keep = app
        .state::<Arc<DesktopHost>>()
        .keep_awake()
        .unwrap_or(false);
    let working = lock(&app.state::<Mutex<Attention>>()).report().working;
    lock(&app.state::<Mutex<Awake>>()).set(awake::wanted(keep, working));
}

/// Take what the webview reported: notify, keep awake, redraw the tray.
pub fn attend<R: Runtime>(app: &AppHandle<R>, report: Report) {
    let fresh = lock(&app.state::<Mutex<Attention>>()).update(report);
    notify(app, &fresh);
    reconcile_awake(app);
    tray::refresh(app);
}

/// Quit now, or ask first when work is going on: the question is drawn by the
/// web app, which calls `quit_app` when the member confirms.
pub fn request_quit<R: Runtime>(app: &AppHandle<R>) {
    if lock(&app.state::<Mutex<Attention>>()).report().working == 0 {
        return quit(app);
    }
    let _ = show_window(app);
    let _ = app.emit_to(MAIN_WINDOW, "quit-requested", ());
}

/// Stop the worker through its cancellation token, then leave.
pub fn quit<R: Runtime>(app: &AppHandle<R>) {
    lock(&app.state::<Mutex<Awake>>()).set(false);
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
    create_window(app.handle(), !std::env::args().any(|arg| arg == "--hidden"))?;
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
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .manage(Arc::clone(&host))
        .manage(Mutex::new(Attention::default()))
        .manage(Mutex::new(Awake::new(awake::caffeinate)))
        .manage(tray::Shown::default())
        .invoke_handler(tauri::generate_handler![
            get_instance_url,
            set_instance_url,
            worker_status,
            start_pairing,
            cancel_pairing,
            api_token,
            store_api_token,
            clear_api_token,
            report_attention,
            quit_app,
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
            open_announced(app);
        }
        _ => {}
    });
}
