//! Secret operations (SEC-1, architecture section 10.5): set, list, and delete. None of
//! them returns a value, and neither does any error, audit row, or change-feed row.

use gremlet_core::id::{IssueId, MemberId, ProjectId, SecretId};
use gremlet_core::model::{Role, SecretScopeKind};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{NewSecret, SecretRow, SecretScope, unique_violation};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

use super::structure::sight;
use super::worker::MEMBERS_ONLY;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;
use crate::secrets::{self, SecretValue, VALUE_MAX_BYTES};

const NAME_MAX_CHARS: usize = 128;

/// A secret's name and metadata. Its value is never returned.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Secret {
    /// The secret's identifier.
    pub id: SecretId,
    /// The environment variable runs receive it as.
    pub name: String,
    /// Where it applies.
    pub scope: SecretScopeKind,
    /// The project, for a project secret.
    pub project_id: Option<ProjectId>,
    /// The member, for a member's own secret.
    pub member_id: Option<MemberId>,
    /// The issue, for an issue secret.
    pub issue_id: Option<IssueId>,
    /// Who set it first. Null when the platform did.
    pub created_by_member_id: Option<MemberId>,
    /// When it was created.
    pub created_at: Timestamp,
    /// When its value was last replaced.
    pub updated_at: Timestamp,
    /// When a run last received it. Null until one does.
    pub last_used_at: Option<Timestamp>,
}

impl Secret {
    fn from_row(row: SecretRow) -> Result<Self> {
        Ok(Self {
            id: SecretId::from_uuid(row.id),
            name: row.name,
            scope: row.scope.parse().map_err(internal)?,
            project_id: row.project_id.map(ProjectId::from_uuid),
            member_id: row.member_id.map(MemberId::from_uuid),
            issue_id: row.issue_id.map(IssueId::from_uuid),
            created_by_member_id: row.created_by_member_id.map(MemberId::from_uuid),
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
            last_used_at: row.last_used_at.map(Into::into),
        })
    }

    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        let audience = match (self.member_id, self.issue_id, self.project_id) {
            (Some(member), _, _) => Audience::member(member),
            (None, Some(issue), _) => Audience::issue(issue),
            (None, None, Some(project)) => Audience::project(project),
            (None, None, None) => Audience::organization(),
        };
        cx.changed(Change::new(
            "secret",
            self.id.uuid(),
            kind,
            format!("{} ({})", self.name, self.scope),
            self,
            audience,
        )?);
        Ok(())
    }
}

/// A secret value in input. It deserializes only from a JSON string, and a value of
/// another type is refused without being repeated in the error.
pub struct SecretValueInput(pub(super) SecretValue);

impl std::fmt::Debug for SecretValueInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<'de> Deserialize<'de> for SecretValueInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer) {
            Ok(serde_json::Value::String(text)) => SecretValue::new(text)
                .map(Self)
                .map_err(|error| serde::de::Error::custom(error.message)),
            _ => Err(serde::de::Error::custom("value must be a string")),
        }
    }
}

impl Serialize for SecretValueInput {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.expose())
    }
}

impl JsonSchema for SecretValueInput {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "SecretValue".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "The value, 1 to 65536 bytes of text without NUL characters. Write-only: no operation returns it.",
            "type": "string",
            "minLength": 1,
            "maxLength": VALUE_MAX_BYTES,
            "writeOnly": true,
        })
    }
}

/// The scope fields every secret operation takes: none for the organization, or
/// exactly one of the others.
fn scope(
    project_id: Option<ProjectId>,
    member_id: Option<MemberId>,
    issue_id: Option<IssueId>,
) -> Result<SecretScope> {
    match (project_id, member_id, issue_id) {
        (None, None, None) => Ok(SecretScope::Organization),
        (Some(project), None, None) => Ok(SecretScope::Project(project.uuid())),
        (None, Some(member), None) => Ok(SecretScope::Member(member.uuid())),
        (None, None, Some(issue)) => Ok(SecretScope::Issue(issue.uuid())),
        _ => Err(Error::invalid_input(
            "give at most one of project_id, member_id, and issue_id",
        )),
    }
}

/// Who may change a scope's secrets: owners and admins for the organization's and a
/// project's; a member alone for their own; anyone who can see an issue for its own.
/// Anyone may list names in a scope they can see; a member's secrets only they.
fn may(cx: &Cx, scope: SecretScope, write: bool) -> Decision {
    let (member_id, role) = (cx.principal().member_id(), cx.principal().role());
    match scope {
        SecretScope::Organization | SecretScope::Project(_)
            if write && !matches!(role, Role::Owner | Role::Admin) =>
        {
            Decision::Deny(format!(
                "only owners and admins change {} secrets",
                scope.as_str()
            ))
        }
        SecretScope::Member(owner) if owner != member_id.uuid() => {
            Decision::Deny("a member's secrets are managed only by that member".to_owned())
        }
        _ => Decision::Allow,
    }
}

/// Fails as not found when the scope's project or issue is not one the caller can see.
async fn check_visible(cx: &mut Cx, scope: SecretScope) -> Result<()> {
    let member_id = cx.principal().member_id();
    let sight = &sight(cx);
    let visible = match scope {
        SecretScope::Organization | SecretScope::Member(_) => true,
        SecretScope::Project(id) => cx
            .tenant()
            .get_project(id, sight)
            .await
            .map_err(internal)?
            .is_some(),
        SecretScope::Issue(id) => cx
            .tenant()
            .get_issue(id, member_id.uuid(), sight)
            .await
            .map_err(internal)?
            .is_some(),
    };
    if visible {
        Ok(())
    } else {
        Err(Error::not_found(format!(
            "there is no such {}",
            scope.as_str()
        )))
    }
}

/// An environment variable name: a letter or underscore, then letters, digits, and
/// underscores, up to 128 characters, and none the worker or a harness relies on
/// ([`gremlet_core::secret_name::reserved`]).
pub(super) fn check_name(name: &str) -> Result<&str> {
    let valid = name.len() <= NAME_MAX_CHARS
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !valid {
        return Err(Error::invalid_input(
            "name must be an environment variable name: a letter or underscore, then letters, \
             digits, and underscores, up to 128 characters",
        ));
    }
    if let Some(reason) = gremlet_core::secret_name::reserved(name) {
        return Err(Error::invalid_input(format!(
            "a secret cannot be named {name}: {reason}"
        )));
    }
    Ok(name)
}

/// A secret to create or replace.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretSetInput {
    /// The environment variable name runs receive it as, such as DEPLOY_TOKEN.
    pub name: String,
    /// The value, 1 byte to 64 KiB of text. No operation ever returns it.
    pub value: SecretValueInput,
    /// Set it on this project. Leave out project_id, member_id, and issue_id for the
    /// organization.
    pub project_id: Option<ProjectId>,
    /// Set it for your own runs only: your member id.
    pub member_id: Option<MemberId>,
    /// Set it on this issue.
    pub issue_id: Option<IssueId>,
}

pub struct SecretSet;

impl Operation for SecretSet {
    type Input = SecretSetInput;
    type Output = Secret;

    const DEF: OperationDef = OperationDef {
        name: "secret.set",
        summary: "Set a secret",
        description: "Stores a named value, encrypted, for runs to receive as an environment \
            variable, or replaces the value of the secret with that name in the same scope. The \
            scope is the organization, a project, a member (only their own), or an issue; a run \
            receives the organization's, its project's, its responsible member's, and its issue's \
            secrets, and on a name clash the issue's wins over the member's, the member's over \
            the project's, and the project's over the organization's. No operation ever returns \
            the value. Owners and admins set organization and project secrets; any member who \
            can see an issue sets its secrets. A value a program in the run prints enters the \
            transcript, so prefer scoped, revocable credentials.",
        http: HttpBinding::post("/v1/secrets"),
        capability: Capability::Secrets,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"name": "DEPLOY_TOKEN", "value": "example-value", "project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        Ok(may(
            cx,
            scope(input.project_id, input.member_id, input.issue_id)?,
            true,
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let scope = scope(input.project_id, input.member_id, input.issue_id)?;
        store(cx, scope, &input.name, &input.value.0).await
    }
}

/// Creates or replaces a secret in a scope the caller can see. Callers authorize first.
pub(super) async fn store(
    cx: &mut Cx,
    scope: SecretScope,
    name: &str,
    value: &SecretValue,
) -> Result<Secret> {
    let name = check_name(name)?;
    check_visible(cx, scope).await?;
    let member_id = cx.principal().member_id();
    let keyring = cx.keys.clone();
    let keys = keyring.keys(cx.tenant()).await.map_err(internal)?;
    let existing = cx
        .tenant()
        .lock_secret(scope, name)
        .await
        .map_err(internal)?;
    let (id, kind) = match &existing {
        Some(row) => (row.id, ChangeKind::Updated),
        None => (Uuid::now_v7(), ChangeKind::Created),
    };
    let sealed = secrets::seal(&keys, id, scope, name, value)?;
    let row = match existing {
        Some(_) => cx
            .tenant()
            .update_secret_value(
                id,
                &sealed.ciphertext,
                &sealed.nonce,
                sealed.key_version,
                true,
            )
            .await
            .map_err(internal)?
            .ok_or_else(|| internal("a locked secret disappeared"))?,
        None => cx
            .tenant()
            .insert_secret(&NewSecret {
                id,
                scope,
                name,
                ciphertext: &sealed.ciphertext,
                nonce: &sealed.nonce,
                key_version: sealed.key_version,
                created_by_member_id: Some(member_id.uuid()),
            })
            .await
            .map_err(|error| {
                if unique_violation(&error).is_some() {
                    Error::conflict("another request set this secret at the same time; try again")
                } else {
                    internal(error)
                }
            })?,
    };
    let secret = Secret::from_row(row)?;
    secret.changed(cx, kind)?;
    Ok(secret)
}

/// The scope to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretListInput {
    /// List this project's secrets. Leave out project_id, member_id, and issue_id for the
    /// organization's.
    pub project_id: Option<ProjectId>,
    /// List your own secrets: your member id.
    pub member_id: Option<MemberId>,
    /// List this issue's secrets.
    pub issue_id: Option<IssueId>,
}

/// The secrets of one scope, by name, without their values.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SecretListing {
    /// The scope's secrets, by name.
    pub items: Vec<Secret>,
}

pub struct SecretList;

impl Operation for SecretList {
    type Input = SecretListInput;
    type Output = SecretListing;

    const DEF: OperationDef = OperationDef {
        name: "secret.list",
        summary: "List secrets",
        description: "Lists the names and metadata of the secrets in one scope, by name: the \
            organization's, a project's, your own (member_id), or an issue's. Values are never \
            returned. A member's secrets are listed only to that member.",
        http: HttpBinding::get("/v1/secrets"),
        capability: Capability::Secrets,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        Ok(may(
            cx,
            scope(input.project_id, input.member_id, input.issue_id)?,
            false,
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let scope = scope(input.project_id, input.member_id, input.issue_id)?;
        check_visible(cx, scope).await?;
        let rows = cx.tenant().list_secrets(scope).await.map_err(internal)?;
        Ok(SecretListing {
            items: rows
                .into_iter()
                .map(Secret::from_row)
                .collect::<Result<_>>()?,
        })
    }
}

/// The secret to delete, by its scope and name.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretDeleteInput {
    /// The secret's name.
    pub name: String,
    /// The project it is set on. Leave out project_id, member_id, and issue_id for the
    /// organization.
    pub project_id: Option<ProjectId>,
    /// Your member id, for one of your own secrets.
    pub member_id: Option<MemberId>,
    /// The issue it is set on.
    pub issue_id: Option<IssueId>,
}

pub struct SecretDelete;

impl Operation for SecretDelete {
    type Input = SecretDeleteInput;
    type Output = Secret;

    const DEF: OperationDef = OperationDef {
        name: "secret.delete",
        summary: "Delete a secret",
        description: "Deletes the secret with this name in this scope. Runs that start afterwards \
            no longer receive it; a broader secret of the same name, if any, applies again. \
            Returns what was deleted, without the value. Owners and admins delete organization \
            and project secrets; a member deletes their own.",
        http: HttpBinding::post("/v1/secrets/delete"),
        capability: Capability::Secrets,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"name": "DEPLOY_TOKEN", "project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        Ok(may(
            cx,
            scope(input.project_id, input.member_id, input.issue_id)?,
            true,
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let scope = scope(input.project_id, input.member_id, input.issue_id)?;
        check_visible(cx, scope).await?;
        let row = cx
            .tenant()
            .delete_secret(scope, input.name.trim())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no secret has this name in this scope"))?;
        let secret = Secret::from_row(row)?;
        secret.changed(cx, ChangeKind::Deleted)?;
        Ok(secret)
    }
}
