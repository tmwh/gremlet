//! Integrations with outside services: GitHub, web push, and OAuth clients' metadata documents.

pub mod client_metadata;
pub mod contents;
#[cfg(feature = "testing")]
pub mod fake_push;
pub mod github;
pub mod pulls;
#[cfg(feature = "testing")]
pub mod testing;
pub mod webpush;

use gremlet_core as _;
