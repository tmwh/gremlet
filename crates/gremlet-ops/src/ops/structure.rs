//! What the project, team, and agent operations share: who may manage the company
//! structure, the vocabulary of names, and keyset cursors.

use std::fmt::Display;
use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::model::Role;
use gremlet_core::principal::Principal;
use gremlet_core::{Error, Result};
use serde::{Deserialize, Deserializer};

use crate::operation::{Cx, Decision};

pub(super) const SETTINGS_MAX_BYTES: usize = 16 * 1024;

/// Owners and admins manage projects, teams, and agents; every member reads what they can see.
pub(super) fn managers_only(cx: &Cx, what: &str) -> Decision {
    let Principal::Member { role, .. } = cx.principal();
    if matches!(role, Role::Owner | Role::Admin) {
        Decision::Allow
    } else {
        Decision::Deny(format!("only owners and admins {what}"))
    }
}

/// Private projects and teams are hidden from members until access grants arrive.
pub(super) fn sees_private(cx: &Cx) -> bool {
    let Principal::Member { role, .. } = cx.principal();
    matches!(role, Role::Owner | Role::Admin)
}

/// Distinguishes a field that is absent (leave it) from one that is null (clear it).
pub(super) fn patch<'de, D, T>(deserializer: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Text from input: trimmed, 1 to `max` characters.
pub(super) fn required<'a>(field: &str, value: &'a str, max: usize) -> Result<&'a str> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > max {
        return Err(Error::invalid_input(format!(
            "{field} must be 1 to {max} characters"
        )));
    }
    Ok(value)
}

/// Optional text from input: at most `max` characters.
pub(super) fn optional<'a>(field: &str, value: Option<&'a str>, max: usize) -> Result<&'a str> {
    let value = value.unwrap_or_default().trim();
    if value.chars().count() > max {
        return Err(Error::invalid_input(format!(
            "{field} must be at most {max} characters"
        )));
    }
    Ok(value)
}

/// A lowercase handle such as `dev-team` from input, 1 to 60 characters.
pub(super) fn check_slug<'a>(field: &str, value: &'a str) -> Result<&'a str> {
    let value = value.trim();
    let valid = !value.is_empty()
        && value.len() <= 60
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        });
    if !valid {
        return Err(Error::invalid_input(format!(
            "{field} must be 1 to 60 lowercase letters, digits, and single hyphens, such as dev-team"
        )));
    }
    Ok(value)
}

/// A handle made from a name: lowercase letters and digits, one hyphen between words.
pub(super) fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(60);
    slug.trim_end_matches('-').to_owned()
}

/// Settings from input: a JSON object of at most 16 KiB.
pub(super) fn settings(value: Option<serde_json::Value>) -> Result<Option<serde_json::Value>> {
    let Some(value) = value else {
        return Ok(None);
    };
    if !value.is_object() || value.to_string().len() > SETTINGS_MAX_BYTES {
        return Err(Error::invalid_input(
            "settings must be a JSON object of at most 16 KiB",
        ));
    }
    Ok(Some(value))
}

pub(super) fn encode_cursor(id: impl Display) -> String {
    URL_SAFE_NO_PAD.encode(id.to_string())
}

pub(super) fn decode_cursor<T: FromStr>(cursor: &str) -> Result<T> {
    URL_SAFE_NO_PAD
        .decode(cursor)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| Error::invalid_input("cursor is not one this API returned"))
}
