//! What the project, team, and agent operations share: who may manage the company
//! structure, the vocabulary of names, and keyset cursors.

use std::fmt::Display;
use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{MemberId, TeamId};
use gremlet_core::model::{RepoAccess, Role, Visibility};
use gremlet_core::principal::Principal;
use gremlet_core::{Error, Result};
use gremlet_db::Sight;
use serde::{Deserialize, Deserializer};

use crate::operation::{Capability, Cx, Decision};
use crate::platform::internal;

pub(super) const SETTINGS_MAX_BYTES: usize = 16 * 1024;

/// Owners and admins manage projects, teams, and agents; every member reads what they can see.
/// A team manages only with its own grant of `capability`, `projects.manage` or `teams.manage`,
/// whoever it acts for, and only what it sees; nothing else that owners and admins do.
pub(super) fn managers_only(cx: &Cx, capability: Capability, what: &str) -> Decision {
    match cx.principal() {
        Principal::Team(caller) => {
            let grant = capability.as_str();
            if !matches!(capability, Capability::Projects | Capability::Teams) {
                Decision::Deny(format!("only owners and admins {what}"))
            } else if caller.groups.iter().any(|group| group == grant) {
                Decision::Allow
            } else {
                Decision::Deny(format!("a team needs the {grant} grant to {what}"))
            }
        }
        Principal::Member { role, .. } => {
            if matches!(role, Role::Owner | Role::Admin) {
                Decision::Allow
            } else {
                Decision::Deny(format!("only owners and admins {what}"))
            }
        }
    }
}

/// The private projects and teams the caller sees: owners and admins every one, a member none
/// until access grants arrive, and a team its own team and project and the teams above it with
/// theirs, never the private reach of the member it acts for.
pub(super) fn sight(cx: &Cx) -> Sight {
    sight_of(cx.principal())
}

/// What `principal` sees, as [sight] says.
pub(crate) fn sight_of(principal: &Principal) -> Sight {
    match principal {
        Principal::Member { role, .. } => Sight::private(matches!(role, Role::Owner | Role::Admin)),
        Principal::Team(caller) => Sight {
            all: false,
            projects: caller.projects.iter().map(|id| id.uuid()).collect(),
            teams: caller.teams.iter().map(|id| id.uuid()).collect(),
        },
    }
}

/// What a team managing the company asks to give; people are not bound by it.
#[derive(Default)]
pub(super) struct Gives<'a> {
    pub(super) grants: &'a [(String, String)],
    pub(super) repo_access: Option<RepoAccess>,
    pub(super) responsible: Option<MemberId>,
    pub(super) visibility: Option<Visibility>,
    pub(super) creating: bool,
}

/// Refuses what a team managing the company may not give: a grant it does not hold itself,
/// repository access above its own, a responsible member other than the one it acts for, or a
/// change of who can see a project or team. What it creates stays visible to it.
pub(super) async fn team_gives(cx: &mut Cx, gives: Gives<'_>) -> Result<()> {
    let Some(caller) = cx.principal().team() else {
        return Ok(());
    };
    if let Some((grant, _)) = gives
        .grants
        .iter()
        .find(|(grant, _)| !caller.groups.contains(grant))
    {
        return Err(Error::forbidden(format!(
            "a team gives only grants it holds itself, and this one does not hold {grant}"
        )));
    }
    if gives
        .responsible
        .is_some_and(|member| member != caller.member_id)
    {
        return Err(Error::forbidden(
            "a team makes no one but the member it acts for responsible for a team",
        ));
    }
    match gives.visibility {
        Some(Visibility::Private) if gives.creating => {
            return Err(Error::forbidden(
                "a team creates only what it can see itself; leave visibility as organization",
            ));
        }
        Some(_) if !gives.creating => {
            return Err(Error::forbidden(
                "a team does not change who can see a project or team",
            ));
        }
        _ => {}
    }
    let Some(access) = gives.repo_access else {
        return Ok(());
    };
    let team = caller.team_id.uuid();
    let own: RepoAccess = cx
        .tenant()
        .get_team(team, &Sight::all())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::forbidden("this team does not exist"))?
        .repo_access
        .parse()
        .map_err(internal)?;
    let rank = |access: RepoAccess| match access {
        RepoAccess::None => 0,
        RepoAccess::Read => 1,
        RepoAccess::Write => 2,
    };
    if rank(access) > rank(own) {
        return Err(Error::forbidden(format!(
            "a team gives repository access only up to its own, {}",
            own.as_str()
        )));
    }
    Ok(())
}

/// Refuses, for a team, a place below `parent` when a project or team above it is one the
/// calling team cannot see: the team placed there would see it.
pub(super) async fn team_places(cx: &mut Cx, parent: TeamId) -> Result<()> {
    if cx.principal().team().is_none() {
        return Ok(());
    }
    let sight = sight(cx);
    let above = cx
        .tenant()
        .team_sight(parent.uuid())
        .await
        .map_err(internal)?;
    for project in above.projects {
        if cx
            .tenant()
            .get_project(project, &sight)
            .await
            .map_err(internal)?
            .is_none()
        {
            return Err(Error::forbidden(
                "a team places teams only where every project above them is one it can see",
            ));
        }
    }
    for team in above.teams {
        if cx
            .tenant()
            .get_team(team, &sight)
            .await
            .map_err(internal)?
            .is_none()
        {
            return Err(Error::forbidden(
                "a team places teams only where every team above them is one it can see",
            ));
        }
    }
    Ok(())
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
