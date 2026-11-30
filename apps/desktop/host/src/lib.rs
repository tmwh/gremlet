//! The desktop app's native logic, kept free of the window system so that it
//! builds and is tested on every platform (docs/architecture.md section 12.5).
//!
//! [`DesktopHost`] owns the instance URL setting and the embedded worker. The
//! worker runs on a Tokio runtime of its own, so it does not depend on the
//! window, on the webview, or on Tauri's runtime; the Tauri crate is a thin
//! layer of commands, a tray, and a window around this one.

mod host;
mod paths;
mod tokens;
mod view;

pub use host::{DesktopHost, HostError};
pub use paths::{HOME_ENV, Paths, normalize_instance_url};
pub use tokens::TokenStore;
pub use view::{PairingInfo, WorkerPhase, WorkerView};
