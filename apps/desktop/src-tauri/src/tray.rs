//! The tray icon: the worker's state, open, and quit.

use std::sync::Arc;

use gremlet_desktop_host::{DesktopHost, WorkerView};
use tauri::AppHandle;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;

const OPEN: &str = "open";
const QUIT: &str = "quit";

/// The tray's first line.
pub fn status_line(view: &WorkerView) -> String {
    format!("This computer: {}", view.phase.label())
}

pub fn build(app: &AppHandle, host: &Arc<DesktopHost>) -> tauri::Result<()> {
    let status = MenuItem::with_id(
        app,
        "status",
        status_line(&host.view()),
        false,
        None::<&str>,
    )?;
    let open = MenuItem::with_id(app, OPEN, "Open Gremlet", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, "Quit Gremlet", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&status, &PredefinedMenuItem::separator(app)?, &open, &quit],
    )?;
    let mut tray = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .tooltip(status_line(&host.view()))
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id.as_ref() {
            OPEN => {
                let _ = crate::show_window(app);
            }
            QUIT => crate::quit(app),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;

    let app = app.clone();
    let mut changes = host.subscribe();
    tauri::async_runtime::spawn(async move {
        while changes.changed().await.is_ok() {
            let line = status_line(&changes.borrow_and_update());
            let _ = status.set_text(&line);
            if let Some(tray) = app.tray_by_id("main") {
                let _ = tray.set_tooltip(Some(line));
            }
        }
    });
    Ok(())
}
