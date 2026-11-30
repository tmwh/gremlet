//! Domain types, identifiers, errors, and the permission model. No I/O.

pub mod error;
pub mod id;
pub mod model;
pub mod principal;
pub mod timestamp;

pub use error::{Error, ErrorCode, Result};
