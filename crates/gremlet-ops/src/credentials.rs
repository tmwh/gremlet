//! Credentials beyond the session (architecture section 10.1, ADR-0041): personal access tokens,
//! the audiences and scopes that bound what a token may call, and what only a session may do.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{ApiTokenId, OAuthAuthorizationId, OrganizationId};
use gremlet_core::model::Role;
use gremlet_core::principal::Principal;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::token_hash;
use crate::operation::{Capability, Effect, OperationDef};

/// The prefix of a personal access token, followed by the organization's id as 32 hex digits, an
/// underscore, and 256 random bits in URL-safe base64.
pub const PERSONAL_TOKEN_PREFIX: &str = "gremlet_pat_";

/// The prefix of an OAuth access token, shaped like a personal access token after it.
pub const ACCESS_TOKEN_PREFIX: &str = "gremlet_oat_";

/// The prefix of an OAuth refresh token, shaped like a personal access token after it.
pub const REFRESH_TOKEN_PREFIX: &str = "gremlet_ort_";

/// The prefix of an authorization code, followed by 256 random bits in URL-safe base64: it is
/// exchanged once, within a minute, for the tokens of the sign-in a person approved.
pub const AUTHORIZATION_CODE_PREFIX: &str = "gremlet_oac_";

/// The prefix of a device code, followed by 256 random bits in URL-safe base64: it is polled
/// before any organization is chosen, so it names none.
pub const DEVICE_CODE_PREFIX: &str = "gremlet_odc_";

/// The prefix of a password reset token, followed by 256 random bits in URL-safe base64: it sets
/// a person's password once, within an hour.
pub const PASSWORD_RESET_PREFIX: &str = "gremlet_reset_";

/// The prefixes of every token the platform issues: personal access tokens, the OAuth access,
/// refresh, authorization-code, and device-code tokens, and password reset tokens. A secret
/// holds none of them, so a member's token never reaches a run.
pub const TOKEN_PREFIXES: [&str; 6] = [
    PERSONAL_TOKEN_PREFIX,
    ACCESS_TOKEN_PREFIX,
    REFRESH_TOKEN_PREFIX,
    AUTHORIZATION_CODE_PREFIX,
    DEVICE_CODE_PREFIX,
    PASSWORD_RESET_PREFIX,
];

/// Whether a value holds a token the platform issued.
pub fn holds_token(value: &str) -> bool {
    TOKEN_PREFIXES.iter().any(|prefix| value.contains(prefix))
}

/// What a redacted token reads as after its prefix.
pub const REDACTED: &str = "[redacted]";

/// The fewest characters after a prefix that make a token: shorter runs are left alone, so a
/// sentence that names a prefix, as this one does, reads as written.
const REDACT_MIN_SECRET: usize = 20;

/// Replaces every token the platform issues in a text with its prefix and `[redacted]`: a
/// prefix followed by at least twenty URL-safe base64 characters and underscores. A token
/// pasted into a comment or printed in a run's transcript is not stored. Encoded forms, such as
/// a token in base64 or percent-encoded, are not found.
pub fn redact_tokens(text: &str) -> Cow<'_, str> {
    if !holds_token(text) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((at, prefix)) = TOKEN_PREFIXES
        .iter()
        .filter_map(|prefix| rest.find(prefix).map(|at| (at, *prefix)))
        .min()
    {
        let secret_at = at + prefix.len();
        let secret = rest[secret_at..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(rest.len() - secret_at);
        out.push_str(&rest[..secret_at]);
        if secret >= REDACT_MIN_SECRET {
            out.push_str(REDACTED);
        } else {
            out.push_str(&rest[secret_at..secret_at + secret]);
        }
        rest = &rest[secret_at + secret..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Redacts tokens in every string of a JSON value, keys included.
pub fn redact_tokens_in(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => {
            if let Cow::Owned(redacted) = redact_tokens(text) {
                *text = redacted;
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(redact_tokens_in),
        serde_json::Value::Object(fields) => {
            if fields.keys().any(|key| holds_token(key)) {
                *fields = std::mem::take(fields)
                    .into_iter()
                    .map(|(key, value)| (redact_tokens(&key).into_owned(), value))
                    .collect();
            }
            fields.values_mut().for_each(redact_tokens_in);
        }
        _ => {}
    }
}

/// Redacts tokens in a text that arrives in pieces, such as a message streamed delta by delta.
/// The end of a piece that may still become a token is held back until the next piece settles
/// it, so a token split across pieces is redacted as if it had arrived whole.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StreamRedaction {
    held: String,
    in_token: bool,
}

impl StreamRedaction {
    /// The part of the text so far that can be shown now, tokens redacted.
    pub fn push(&mut self, piece: &str) -> String {
        let mut text = std::mem::take(&mut self.held);
        text.push_str(piece);
        if self.in_token {
            let end = text.find(|c: char| !is_token_char(c)).unwrap_or(text.len());
            text.drain(..end);
            if text.is_empty() {
                return text;
            }
            self.in_token = false;
        }
        let tail = text.split_off(held_from(&text));
        let mut shown = redact_tokens(&text).into_owned();
        match TOKEN_PREFIXES
            .iter()
            .find(|prefix| tail.starts_with(**prefix))
        {
            Some(prefix) if tail.len() - prefix.len() >= REDACT_MIN_SECRET => {
                shown.push_str(prefix);
                shown.push_str(REDACTED);
                self.in_token = true;
            }
            _ => self.held = tail,
        }
        shown
    }
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// Where the end of a text that may still become a token starts: a prefix followed by nothing
/// but token characters, or the beginning of a prefix, at the very end.
fn held_from(text: &str) -> usize {
    let mut from = text.len();
    for prefix in TOKEN_PREFIXES {
        if let Some((at, _)) = text
            .match_indices(prefix)
            .find(|(at, _)| text[at + prefix.len()..].chars().all(is_token_char))
        {
            from = from.min(at);
        }
        for len in 1..prefix.len() {
            if text.ends_with(&prefix[..len]) {
                from = from.min(text.len() - len);
            }
        }
    }
    from
}

/// Whether a bearer credential is a token rather than a session: a token names its own
/// organization.
pub fn is_token(credential: &str) -> bool {
    credential.starts_with(PERSONAL_TOKEN_PREFIX) || credential.starts_with(ACCESS_TOKEN_PREFIX)
}

/// Where a token may be used.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// The REST API, the change stream, and `GET /v1/session`: the CLI and scripts.
    Api,
    /// The remote MCP server at `/mcp`.
    Mcp,
}

impl Audience {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Mcp => "mcp",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Api, Self::Mcp]
            .into_iter()
            .find(|audience| audience.as_str() == text)
    }
}

/// The scope that allows every read within what the member may see.
pub const READ_SCOPE: &str = "read";

/// A scope a token may hold: `read`, or a capability group with operations a token may call.
#[derive(Clone, Copy, Debug)]
pub struct Scope {
    pub name: &'static str,
    /// One line on what the scope lets a token call.
    pub description: &'static str,
    /// Whether only owners and admins hold it. A member's token is refused it at creation.
    pub admins_only: bool,
    /// Whether it changes what teams may do or where they run. The operations in
    /// [`ELEVATED_OPERATIONS`] need one of these scopes, never `read` or `issues`.
    pub elevated: bool,
}

impl Scope {
    /// Whether a member with `role` may give a token this scope. Every call is still checked
    /// against the role the member has then.
    pub fn allowed_by_role(&self, role: Role) -> bool {
        !self.admins_only || matches!(role, Role::Owner | Role::Admin)
    }
}

/// Every scope a token may hold. Creating a token, listing the scopes, and the check of every
/// call read this one table. `secrets.manage` and `pull_requests` are not scopes: a token
/// writes no secret, and only a team's run calls the pull request operations. Listing secrets
/// without their values is a read, under `read`.
pub const SCOPES: &[Scope] = &[
    Scope {
        name: READ_SCOPE,
        description: "Every read, within what you may see.",
        admins_only: false,
        elevated: false,
    },
    Scope {
        name: "issues",
        description: "Issues, comments, attachments, deliverables, rules, memory, Drives, holds, \
            stopping runs and ending a run without its worker, notifications, and your own \
            tokens.",
        admins_only: false,
        elevated: false,
    },
    Scope {
        name: "workers",
        description: "Changes where teams run: start and cancel a move of a team's or an \
            issue's work to another worker (any team's as an owner or admin, otherwise a team \
            you are responsible for), remove your own workers, and as an owner or admin set \
            pools and fetch a project's repositories onto a worker.",
        admins_only: false,
        elevated: true,
    },
    Scope {
        name: "projects.manage",
        description: "Create, change, and archive projects, their repositories, and their \
            intake.",
        admins_only: true,
        elevated: false,
    },
    Scope {
        name: "teams.manage",
        description: "Changes what teams may do: create, move, and change teams and agents, \
            their grants, tools, repository access, and responsible member, and make teams from \
            templates.",
        admins_only: false,
        elevated: true,
    },
    Scope {
        name: "accounts.manage",
        description: "Read workers' harness logins and the organization's harness keys, never \
            their values.",
        admins_only: false,
        elevated: false,
    },
    Scope {
        name: "budgets.manage",
        description: "Set budgets and model prices.",
        admins_only: true,
        elevated: false,
    },
    Scope {
        name: "usage.read",
        description: "Read budgets, model prices, and what runs used.",
        admins_only: false,
        elevated: false,
    },
    Scope {
        name: "staffing",
        description: "Changes what teams may do: draft and submit hires, which make teams, and \
            dismiss hired teams.",
        admins_only: false,
        elevated: true,
    },
];

/// The operations that change what teams may do or where they run, and the elevated scope each
/// needs, whatever its capability group: a token calls them only with that scope ticked.
/// `run.force_end` is not one of them: whoever may stop a run may end it without its worker
/// (RUN-17), so it needs the scope `run.stop` needs.
pub const ELEVATED_OPERATIONS: &[(&str, &str)] = &[
    ("agent.add", "teams.manage"),
    ("agent.update", "teams.manage"),
    ("team.create", "teams.manage"),
    ("team.move", "teams.manage"),
    ("team.update", "teams.manage"),
    ("template.import_apply", "teams.manage"),
    ("template.instantiate", "teams.manage"),
    ("template.save_team", "teams.manage"),
    ("hire.submit", "staffing"),
    ("relocation.cancel", "workers"),
    ("relocation.start", "workers"),
    ("worker_repository.prefetch", "workers"),
];

/// The scope a token needs for an operation: the elevated one for the operations that change
/// what teams may do or where they run, else the operation's capability group.
pub fn required_scope(def: &OperationDef) -> &'static str {
    ELEVATED_OPERATIONS
        .iter()
        .find(|(name, _)| *name == def.name)
        .map_or(def.capability.as_str(), |(_, scope)| scope)
}

/// The scope with this name.
pub fn scope(name: &str) -> Option<&'static Scope> {
    SCOPES.iter().find(|scope| scope.name == name)
}

/// The operations a token may call, within its scopes and its member's role. Every other
/// operation refuses a token with `session_required`, so an operation added to the registry
/// is not a token's until it is named here.
pub const TOKENS_MAY_CALL: &[&str] = &[
    "access_grant.list",
    "agent.get",
    "agent.list",
    "api_token.list",
    "api_token.revoke",
    "api_token.scopes",
    "oauth_authorization.list",
    "oauth_authorization.revoke",
    "approval.get",
    "approval.list",
    "ask.get",
    "ask.list",
    "attachment.add",
    "attachment.list",
    "attachment.read",
    "comment.add",
    "comment.cancel",
    "comment.list",
    "comment.update",
    "context.effective",
    "deliverable.get",
    "deliverable.list",
    "deliverable.review",
    "deliverable.submit",
    "deliverable.withdraw",
    "drive.delete",
    "drive.history",
    "drive.list",
    "drive.read",
    "drive.restore",
    "drive.usage",
    "drive.write",
    "hold.list",
    "hold.place",
    "hold.release",
    "invitation.list",
    "issue.assign",
    "issue.assignments",
    "issue.change_diff",
    "issue.change_document",
    "issue.changes",
    "issue.create",
    "issue.discard_leftover",
    "issue.get",
    "issue.list",
    "issue.mark_read",
    "issue.move",
    "issue.send_back",
    "issue.session",
    "leftover.list",
    "issue.take_leftover",
    "issue.transcript",
    "issue.update",
    "issue_relation.add",
    "issue_relation.remove",
    "label.list",
    "member.list",
    "member.responsibilities",
    "memory.delete",
    "memory.get",
    "memory.list",
    "memory.write",
    "notification.count",
    "notification.list",
    "notification.mark_all_read",
    "notification.mark_read",
    "notification_rules.get",
    "notification_rules.update",
    "organization.get",
    "project.get",
    "project.list",
    "project_intake.get",
    "project_repository.list",
    "push.public_key",
    "push_subscription.delete",
    "push_subscription.list",
    "rule.archive",
    "rule.get",
    "rule.list",
    "rule.rollback",
    "rule.upsert",
    "run.force_end",
    "run.get",
    "run.list",
    "recovery.list",
    "run.stop",
    "team.credential",
    "team.get",
    "team.list",
    "team.queue",
    "team.waits",
    "template.export",
    "template.get",
    "template.import_preview",
    "template.instantiate_preview",
    "template.list",
    "wait.list",
    "worker_repository.list",
    "workspace_policy.get",
    "workspace_policy.resolve",
    "relocation.cancel",
    "relocation.get",
    "relocation.list",
    "relocation.preflight",
    "relocation.start",
    "worker.list",
    "worker.remove",
    "worker_pool.list",
    "worker_pool.set",
    "worker_repository.prefetch",
    "github_app.get",
    "github_installation.list",
    "github_installation.repositories",
    "native_instructions.set",
    "project.archive",
    "project.create",
    "project.update",
    "project_intake.set",
    "project_repository.add",
    "project_repository.remove",
    "agent.add",
    "agent.archive",
    "agent.update",
    "gate_policy.list",
    "hiring_policy.list",
    "memory.restore",
    "team.archive",
    "team.create",
    "team.keep",
    "team.move",
    "team.update",
    "template.archive",
    "template.create",
    "template.import_apply",
    "template.instantiate",
    "template.publish",
    "template.restore",
    "template.save_team",
    "secret.list",
    "organization_key.list",
    "worker_login.list",
    "worker_login.notice",
    "budget.archive",
    "budget.set",
    "model_price.set",
    "budget.list",
    "harness.list",
    "model.catalogue",
    "model_price.list",
    "usage.summary",
    "hire.draft",
    "hire.get",
    "hire.list",
    "hire.submit",
    "hire.update",
    "hire.withdraw",
    "hiring_policy.effective",
    "team.dismiss",
];

/// The operations a token never calls: those that mint, approve, or end a credential, open a
/// terminal or a sign-in, write a secret, decide what a person must approve, or change who may
/// do what, and those only a team's run calls. With [`TOKENS_MAY_CALL`] it names every
/// operation in the registry once, which the registry's tests hold.
pub const TOKENS_NEVER_CALL: &[&str] = &[
    "access_grant.add",
    "access_grant.remove",
    "api_token.create",
    "device_request.approve",
    "device_request.deny",
    "device_request.lookup",
    "oauth_request.approve",
    "oauth_request.deny",
    "oauth_request.get",
    "approval.decide",
    "ask.answer",
    "ask.approval",
    "ask.manual_step",
    "ask.question",
    "ask.secret",
    "ask.withdraw",
    "invitation.create",
    "invitation.revoke",
    "member.revoke_credentials",
    "member.update",
    "member.deactivate",
    "member.reactivate",
    "member.password_reset",
    "pull_request.create",
    "pull_request.get",
    "push_subscription.create",
    "run.report",
    "wait.cancel",
    "wait.command",
    "wait.timer",
    "workspace_terminal.attach",
    "workspace_terminal.close",
    "workspace_terminal.list",
    "workspace_terminal.open",
    "enrollment_token.create",
    "enrollment_token.list",
    "enrollment_token.revoke",
    "worker_pairing.confirm",
    "worker_pairing.lookup",
    "github_app.create",
    "github_installation.connect",
    "workspace_policy.clear",
    "workspace_policy.set",
    "gate_policy.set",
    "hiring_policy.set",
    "secret.delete",
    "secret.set",
    "organization_key.delete",
    "organization_key.set",
    "organization_settings.update",
    "worker_login.acknowledge",
    "worker_login.choose",
    "worker_login.sign_in",
    "worker_login.sign_out",
    "pull_request.check_log",
    "pull_request.checks",
    "pull_request.comment_create",
    "pull_request.comment_list",
    "pull_request.merge",
    "pull_request.thread_resolve",
    "pull_request.update",
    "hire.execute",
];

/// What a member's credential lets them call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Grant {
    /// A signed-in session: everything the member's role allows.
    Session,
    /// A personal access token: what the member's role allows, within its scopes.
    Token {
        id: ApiTokenId,
        audiences: Vec<Audience>,
        scopes: Vec<String>,
        expires_at: Timestamp,
    },
    /// An OAuth access token given to a client the member signed in to: like a personal access
    /// token, what the member's role allows within its scopes.
    OAuth {
        authorization: OAuthAuthorizationId,
        client_id: String,
        audiences: Vec<Audience>,
        scopes: Vec<String>,
        expires_at: Timestamp,
    },
}

impl Grant {
    /// Whether this is a signed-in session rather than a token.
    pub fn is_session(&self) -> bool {
        matches!(self, Self::Session)
    }

    /// The scopes that bound the credential; None for a session, which has none.
    pub fn scopes(&self) -> Option<&[String]> {
        match self {
            Self::Session => None,
            Self::Token { scopes, .. } | Self::OAuth { scopes, .. } => Some(scopes),
        }
    }

    /// Refuses an operation the credential may not call, whatever the member's role.
    pub fn allows(&self, def: &OperationDef) -> Result<()> {
        let Some(scopes) = self.scopes() else {
            return Ok(());
        };
        if !TOKENS_MAY_CALL.contains(&def.name) {
            return Err(Error::session_required(if def.name == "api_token.create" {
                "a token cannot create a token: sign in to the web app or the CLI and create it \
                 there"
                    .to_owned()
            } else {
                format!(
                    "only a signed-in session can call {}, never a token",
                    def.name
                )
            }));
        }
        let needed = required_scope(def);
        let read = def.effect == Effect::Read;
        if scopes
            .iter()
            .any(|scope| scope == needed || (read && scope == READ_SCOPE))
        {
            return Ok(());
        }
        Err(Error::forbidden(format!(
            "this token's scopes do not include {needed}{}, which {} needs",
            if read { " or read" } else { "" },
            def.name
        )))
    }

    /// Whether the credential may open the change stream, which carries what the member reads.
    pub fn reads(&self) -> bool {
        self.scopes().is_none_or(|scopes| {
            scopes
                .iter()
                .any(|scope| scope == READ_SCOPE || scope == Capability::Issues.as_str())
        })
    }
}

/// An authenticated request: the member, and what their credential lets them call.
#[derive(Clone, Debug)]
pub struct Caller {
    pub principal: Principal,
    pub grant: Grant,
}

/// What kind of token signed a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    /// A personal access token the member created.
    PersonalAccessToken,
    /// An OAuth access token given to a client the member signed in to, such as the CLI.
    Oauth,
}

/// The token behind `GET /v1/session` when a request is not signed in with a session.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TokenView {
    /// personal_access_token or oauth.
    pub kind: TokenKind,
    /// The personal access token's identifier. Not the token. Absent for an OAuth token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<ApiTokenId>,
    /// The sign-in an OAuth token belongs to, as oauth_authorization.list names it. Absent for
    /// a personal access token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization: Option<OAuthAuthorizationId>,
    /// The client an OAuth token was given to, such as gremlet-cli. Absent for a personal
    /// access token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// Where the token may be used.
    pub audiences: Vec<Audience>,
    /// What the token may call, within what the member's role allows.
    pub scopes: Vec<String>,
    /// When the token stops being accepted unless it is revoked first.
    pub expires_at: Timestamp,
}

pub(crate) fn audiences(stored: &[String]) -> Result<Vec<Audience>> {
    stored
        .iter()
        .map(|text| {
            Audience::parse(text)
                .ok_or_else(|| Error::internal(format!("a token has the audience {text:?}")))
        })
        .collect()
}

/// A new personal access token: the value given to the member once, its hash, and the last
/// four characters the list shows.
pub(crate) struct NewToken {
    pub token: String,
    pub hash: Vec<u8>,
    pub last4: String,
}

pub(crate) fn new_personal_token(org: OrganizationId) -> NewToken {
    new_bound_token(PERSONAL_TOKEN_PREFIX, org)
}

/// A new token with this prefix that names its organization in clear.
pub(crate) fn new_bound_token(prefix: &str, org: OrganizationId) -> NewToken {
    let token = format!("{prefix}{}_{}", org.uuid().simple(), random_secret());
    NewToken {
        hash: token_hash(&token),
        last4: token[token.len() - 4..].to_owned(),
        token,
    }
}

/// 256 random bits in URL-safe base64, 43 characters.
pub(crate) fn random_secret() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The organization a personal access token, an OAuth access token, or an OAuth refresh token
/// names, or None when it is not shaped like one.
pub(crate) fn token_organization(token: &str) -> Option<OrganizationId> {
    let rest = [
        PERSONAL_TOKEN_PREFIX,
        ACCESS_TOKEN_PREFIX,
        REFRESH_TOKEN_PREFIX,
    ]
    .iter()
    .find_map(|prefix| token.strip_prefix(prefix))?;
    let (organization, secret) = rest.split_once('_')?;
    if organization.len() != 32 || secret.is_empty() {
        return None;
    }
    Uuid::try_parse(organization)
        .ok()
        .map(OrganizationId::from_uuid)
}

/// Events counted per key, such as an address: past the limit a key is refused for the rest of
/// the window. In memory, like the sign-in limit: each replica counts its own.
pub(crate) struct Throttle {
    limit: usize,
    window: Duration,
    refusal: &'static str,
    events: Mutex<HashMap<String, Vec<Instant>>>,
}

impl Throttle {
    pub(crate) fn new(limit: usize, window: Duration, refusal: &'static str) -> Self {
        Self {
            limit,
            window,
            refusal,
            events: Mutex::default(),
        }
    }

    /// Requests with a bearer credential that was unknown, expired, or revoked, per address.
    pub(crate) fn bearer_failures() -> Self {
        Self::new(
            60,
            Duration::from_secs(60),
            "too many requests with a credential that is not valid; try again later",
        )
    }

    pub(crate) fn check(&self, key: &str) -> Result<()> {
        let now = Instant::now();
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        events.retain(|_, times| {
            times.retain(|time| now.duration_since(*time) < self.window);
            !times.is_empty()
        });
        let Some(times) = events.get(key).filter(|times| times.len() >= self.limit) else {
            return Ok(());
        };
        let oldest = times.iter().min().copied().unwrap_or(now);
        let wait = self
            .window
            .saturating_sub(now.duration_since(oldest))
            .as_secs()
            .max(1);
        Err(Error::rate_limited(self.refusal, wait))
    }

    pub(crate) fn failed(&self, key: &str) {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(key.to_owned())
            .or_default()
            .push(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_personal_token_names_its_organization_and_holds_256_bits() {
        let org = OrganizationId::new();
        let new = new_personal_token(org);
        assert_eq!(token_organization(&new.token), Some(org));
        assert!(is_token(&new.token));
        assert!(holds_token(&format!("export TOKEN={}", new.token)));
        assert_eq!(new.token.len(), PERSONAL_TOKEN_PREFIX.len() + 32 + 1 + 43);
        assert_eq!(new.hash, token_hash(&new.token));
        assert!(new.token.ends_with(&new.last4));
        assert_eq!(token_organization("gremlet_pat_nothex_x"), None);
        assert_eq!(token_organization("a-session-token"), None);
    }

    #[test]
    fn a_token_in_a_text_is_redacted_and_a_mention_of_a_prefix_is_not() {
        let org = OrganizationId::new();
        let token = new_personal_token(org).token;
        let device = format!("{DEVICE_CODE_PREFIX}{}", random_secret());
        let text = format!("export A={token}; B='{device}' and gremlet_pat_ names a prefix");
        assert_eq!(
            redact_tokens(&text),
            "export A=gremlet_pat_[redacted]; B='gremlet_odc_[redacted]' and gremlet_pat_ names a \
             prefix"
        );
        assert!(matches!(redact_tokens("nothing here"), Cow::Borrowed(_)));
        let mut fields = serde_json::Map::new();
        fields.insert("output".to_owned(), serde_json::json!([token.clone()]));
        fields.insert(token, serde_json::json!(1));
        let mut value = serde_json::Value::Object(fields);
        redact_tokens_in(&mut value);
        assert_eq!(
            value,
            serde_json::json!({ "output": ["gremlet_pat_[redacted]"], "gremlet_pat_[redacted]": 1 })
        );
    }

    #[test]
    fn a_token_split_across_streamed_pieces_is_redacted_and_no_piece_shows_its_secret() {
        let token = new_personal_token(OrganizationId::new()).token;
        let secret = &token[PERSONAL_TOKEN_PREFIX.len() + 33..];
        let text = format!("run with {token} and go");
        for split in 1..text.len() {
            let mut stream = StreamRedaction::default();
            let pieces = [stream.push(&text[..split]), stream.push(&text[split..])];
            assert_eq!(
                pieces.concat(),
                "run with gremlet_pat_[redacted] and go",
                "split at {split}"
            );
            for piece in &pieces {
                assert!(!piece.contains(&secret[..8]), "split at {split}: {piece}");
            }
        }
        let mut stream = StreamRedaction::default();
        let shown: String = ["the prefix gremlet_p", "at_ names ", "a thing"]
            .iter()
            .map(|piece| stream.push(piece))
            .collect();
        assert_eq!(shown, "the prefix gremlet_pat_ names a thin");
        assert_eq!(
            stream.push("."),
            "g.",
            "a held end shows once the next piece settles it"
        );
    }

    #[test]
    fn every_scope_but_read_is_a_capability_group() {
        for scope in SCOPES {
            assert!(
                scope.name == READ_SCOPE
                    || Capability::ALL
                        .iter()
                        .any(|capability| capability.as_str() == scope.name),
                "{}",
                scope.name
            );
        }
        assert!(scope("admin").is_none());
        assert!(
            scope("budgets.manage")
                .unwrap()
                .allowed_by_role(Role::Admin)
        );
        assert!(
            !scope("budgets.manage")
                .unwrap()
                .allowed_by_role(Role::Member)
        );
        assert!(scope("issues").unwrap().allowed_by_role(Role::Member));
    }

    #[test]
    fn bearer_failures_are_limited_per_address() {
        let failures = Throttle::bearer_failures();
        for _ in 0..60 {
            failures.check("198.51.100.1").unwrap();
            failures.failed("198.51.100.1");
        }
        assert!(failures.check("198.51.100.1").is_err());
        failures.check("198.51.100.2").unwrap();
    }
}
