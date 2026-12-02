//! The tray icon: the worker's state, what needs the member, and the
//! switches that belong to this computer.

use std::sync::{Arc, Mutex};

use gremlet_desktop_host::{DesktopHost, WorkerPhase, WorkerView};
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager as _, Runtime};

use crate::attention::{Ask, Attention};

const OPEN: &str = "open";
const QUIT: &str = "quit";
const PAUSE: &str = "pause";
const KEEP_AWAKE: &str = "keep_awake";
const AUTOSTART: &str = "autostart";
const ASK_PREFIX: &str = "ask:";
const TRAY: &str = "main";

/// The tray's first line.
pub fn status_line(view: &WorkerView) -> String {
    format!("This computer: {}", view.phase.label())
}

/// One row of the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Label(String),
    Separator,
    Item {
        id: String,
        text: String,
    },
    Check {
        id: &'static str,
        text: &'static str,
        checked: bool,
        enabled: bool,
    },
}

/// Everything the menu depends on.
pub struct Inputs<'a> {
    pub view: &'a WorkerView,
    pub asks: &'a [Ask],
    pub count: u32,
    pub paused: bool,
    pub keep_awake: bool,
    pub autostart: bool,
}

/// The menu, as data.
pub fn model(inputs: &Inputs<'_>) -> Vec<Entry> {
    let mut entries = vec![Entry::Label(status_line(inputs.view))];
    if inputs.count > 0 {
        entries.push(Entry::Separator);
        entries.push(Entry::Label(format!("Needs you ({})", inputs.count)));
        for ask in inputs.asks {
            entries.push(Entry::Item {
                id: format!("{ASK_PREFIX}{}", ask.key),
                text: format!("{}  {}", ask.key, ask.title),
            });
        }
    }
    let has_worker = matches!(
        inputs.view.phase,
        WorkerPhase::Connecting | WorkerPhase::Online | WorkerPhase::Offline
    );
    entries.extend([
        Entry::Separator,
        Entry::Check {
            id: PAUSE,
            text: "Pause this worker",
            checked: inputs.paused,
            enabled: has_worker,
        },
        Entry::Check {
            id: KEEP_AWAKE,
            text: "Keep awake while teams work",
            checked: inputs.keep_awake,
            enabled: true,
        },
        Entry::Check {
            id: AUTOSTART,
            text: "Start at login",
            checked: inputs.autostart,
            enabled: true,
        },
        Entry::Separator,
        Entry::Item {
            id: OPEN.to_owned(),
            text: "Open Gremlet".to_owned(),
        },
        Entry::Item {
            id: QUIT.to_owned(),
            text: "Quit Gremlet".to_owned(),
        },
    ]);
    entries
}

/// The last menu set, so an unchanged one is not set again while it may be open.
#[derive(Default)]
pub struct Shown(Mutex<Vec<Entry>>);

fn menu<R: Runtime>(app: &AppHandle<R>, entries: &[Entry]) -> tauri::Result<Menu<R>> {
    let mut items: Vec<Box<dyn IsMenuItem<R>>> = Vec::new();
    for entry in entries {
        match entry {
            Entry::Label(text) => {
                items.push(Box::new(MenuItem::new(app, text, false, None::<&str>)?))
            }
            Entry::Separator => items.push(Box::new(PredefinedMenuItem::separator(app)?)),
            Entry::Item { id, text } => {
                items.push(Box::new(MenuItem::with_id(
                    app,
                    id,
                    text,
                    true,
                    None::<&str>,
                )?));
            }
            Entry::Check {
                id,
                text,
                checked,
                enabled,
            } => {
                items.push(Box::new(CheckMenuItem::with_id(
                    app,
                    *id,
                    text,
                    *enabled,
                    *checked,
                    None::<&str>,
                )?));
            }
        }
    }
    let refs: Vec<&dyn IsMenuItem<R>> = items.iter().map(|item| item.as_ref()).collect();
    Menu::with_items(app, &refs)
}

/// Whether the system starts the app at login; false when it cannot tell.
fn autostart<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<tauri_plugin_autostart::AutoLaunchManager>()
        .is_some_and(|manager| manager.is_enabled().unwrap_or(false))
}

/// Rebuild the menu and the count beside the icon from the current state.
pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
    let Some(tray) = app.tray_by_id(TRAY) else {
        return;
    };
    let host = app.state::<Arc<DesktopHost>>();
    let report = app
        .state::<Mutex<Attention>>()
        .lock()
        .map(|a| a.report().clone())
        .unwrap_or_default();
    let view = host.view();
    let entries = model(&Inputs {
        view: &view,
        asks: &report.asks,
        count: report.count,
        paused: host.paused(),
        keep_awake: host.keep_awake().unwrap_or(false),
        autostart: autostart(app),
    });
    let _ = tray.set_tooltip(Some(status_line(&view)));
    let _ = tray.set_title((report.count > 0).then(|| report.count.to_string()));
    let shown = app.state::<Shown>();
    let Ok(mut shown) = shown.0.lock() else {
        return;
    };
    if *shown == entries {
        return;
    }
    if let Ok(menu) = menu(app, &entries) {
        let _ = tray.set_menu(Some(menu));
        *shown = entries;
    }
}

fn on_menu<R: Runtime>(app: &AppHandle<R>, id: &str) {
    match id {
        OPEN => {
            let _ = crate::show_window(app);
        }
        QUIT => crate::request_quit(app),
        PAUSE => {
            let host = app.state::<Arc<DesktopHost>>();
            host.set_paused(!host.paused());
        }
        KEEP_AWAKE => {
            let host = app.state::<Arc<DesktopHost>>();
            let keep = !host.keep_awake().unwrap_or(false);
            if host.set_keep_awake(keep).is_ok() {
                crate::reconcile_awake(app);
            }
        }
        AUTOSTART => {
            if let Some(manager) = app.try_state::<tauri_plugin_autostart::AutoLaunchManager>() {
                let _ = if manager.is_enabled().unwrap_or(false) {
                    manager.disable()
                } else {
                    manager.enable()
                };
            }
        }
        other => {
            if let Some(key) = other.strip_prefix(ASK_PREFIX) {
                crate::open_issue(app, key);
            }
        }
    }
    refresh(app);
}

pub fn build(app: &AppHandle, host: &Arc<DesktopHost>) -> tauri::Result<()> {
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip(status_line(&host.view()))
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| on_menu(app, event.id.as_ref()));
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    refresh(app);

    let app = app.clone();
    let mut changes = host.subscribe();
    tauri::async_runtime::spawn(async move {
        while changes.changed().await.is_ok() {
            changes.borrow_and_update();
            refresh(&app);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(key: &str) -> Ask {
        Ask {
            id: key.to_owned(),
            key: key.to_owned(),
            title: format!("{key} asks"),
        }
    }

    fn texts(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Label(text) | Entry::Item { text, .. } => Some(text.clone()),
                Entry::Check { text, .. } => Some((*text).to_owned()),
                Entry::Separator => None,
            })
            .collect()
    }

    fn view(phase: WorkerPhase) -> WorkerView {
        WorkerView {
            phase,
            detail: None,
            server_url: None,
            worker_id: None,
            key_fingerprint: None,
            pairing: None,
        }
    }

    #[test]
    fn nothing_open_shows_the_switches_only() {
        let view = view(WorkerPhase::Online);
        let entries = model(&Inputs {
            view: &view,
            asks: &[],
            count: 0,
            paused: false,
            keep_awake: false,
            autostart: false,
        });
        assert_eq!(
            texts(&entries),
            [
                "This computer: Online",
                "Pause this worker",
                "Keep awake while teams work",
                "Start at login",
                "Open Gremlet",
                "Quit Gremlet"
            ]
        );
    }

    #[test]
    fn open_asks_open_their_issues() {
        let view = view(WorkerPhase::Online);
        let asks = [ask("WEB-1"), ask("WEB-2")];
        let entries = model(&Inputs {
            view: &view,
            asks: &asks,
            count: 7,
            paused: true,
            keep_awake: true,
            autostart: true,
        });
        assert!(texts(&entries).contains(&"Needs you (7)".to_owned()));
        assert!(entries.contains(&Entry::Item {
            id: "ask:WEB-2".to_owned(),
            text: "WEB-2  WEB-2 asks".to_owned()
        }));
        assert!(entries.contains(&Entry::Check {
            id: PAUSE,
            text: "Pause this worker",
            checked: true,
            enabled: true
        }));
        assert!(entries.contains(&Entry::Check {
            id: KEEP_AWAKE,
            text: "Keep awake while teams work",
            checked: true,
            enabled: true
        }));
    }

    #[test]
    fn pausing_needs_a_worker() {
        for phase in [
            WorkerPhase::NotPaired,
            WorkerPhase::Pairing,
            WorkerPhase::RunningElsewhere,
        ] {
            let view = view(phase);
            let entries = model(&Inputs {
                view: &view,
                asks: &[],
                count: 0,
                paused: false,
                keep_awake: false,
                autostart: false,
            });
            assert!(
                entries.contains(&Entry::Check {
                    id: PAUSE,
                    text: "Pause this worker",
                    checked: false,
                    enabled: false
                }),
                "{phase:?}"
            );
        }
    }
}
