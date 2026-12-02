//! Credentials beyond the session (architecture section 10.1, ADR-0041): personal access tokens,
//! the audiences and scopes that bound what a token may call, and what only a session may do.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{ApiTokenId, OrganizationId};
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

/// The prefixes of every token the platform issues: personal access tokens, and the OAuth access,
/// refresh, authorization-code, and device-code tokens. A secret holds none of them, so a
/// member's token never reaches a run.
pub const TOKEN_PREFIXES: [&str; 5] = [
    PERSONAL_TOKEN_PREFIX,
    "gremlet_oat_",
    "gremlet_ort_",
    "gremlet_oac_",
    "gremlet_odc_",
];

/// Whether a value holds a token the platform issued.
pub fn holds_token(value: &str) -> bool {
    TOKEN_PREFIXES.iter().any(|prefix| value.contains(prefix))
}

/// Whether a bearer credential is a token rather than a session: a token names its own
/// organization.
pub fn is_token(credential: &str) -> bool {
    credential.starts_with(PERSONAL_TOKEN_PREFIX)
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
            stopping runs, notifications, and your own tokens.",
        admins_only: false,
        elevated: false,
    },
    Scope {
        name: "workers",
        description: "Changes where teams run: end a run without its worker, start and cancel a \
            move of a team's or an issue's work to another worker (any team's as an owner or \
            admin, otherwise a team you are responsible for), remove your own workers, and as \
            an owner or admin set pools and fetch a project's repositories onto a worker.",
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
    ("run.force_end", "workers"),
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
    "agent.get",
    "agent.list",
    "api_token.list",
    "api_token.revoke",
    "api_token.scopes",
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
    "issue.assign",
    "issue.assignments",
    "issue.change_diff",
    "issue.change_document",
    "issue.changes",
    "issue.create",
    "issue.get",
    "issue.list",
    "issue.mark_read",
    "issue.move",
    "issue.send_back",
    "issue.session",
    "issue.transcript",
    "issue.update",
    "issue_relation.add",
    "issue_relation.remove",
    "label.list",
    "member.list",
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
    "run.stop",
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
    "api_token.create",
    "approval.decide",
    "ask.answer",
    "ask.approval",
    "ask.manual_step",
    "ask.question",
    "ask.secret",
    "ask.withdraw",
    "member.revoke_credentials",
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
}

impl Grant {
    /// Refuses an operation the credential may not call, whatever the member's role.
    pub fn allows(&self, def: &OperationDef) -> Result<()> {
        let Self::Token { scopes, .. } = self else {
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
        match self {
            Self::Session => true,
            Self::Token { scopes, .. } => scopes
                .iter()
                .any(|scope| scope == READ_SCOPE || scope == Capability::Issues.as_str()),
        }
    }
}

/// An authenticated request: the member, and what their credential lets them call.
#[derive(Clone, Debug)]
pub struct Caller {
    pub principal: Principal,
    pub grant: Grant,
}

/// The token behind `GET /v1/session` when a request is not signed in with a session.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TokenView {
    /// The token's identifier. Not the token.
    pub id: ApiTokenId,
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
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    let token = format!(
        "{PERSONAL_TOKEN_PREFIX}{}_{}",
        org.uuid().simple(),
        URL_SAFE_NO_PAD.encode(bytes)
    );
    NewToken {
        hash: token_hash(&token),
        last4: token[token.len() - 4..].to_owned(),
        token,
    }
}

/// The organization a personal access token names, or None when it is not shaped like one.
pub(crate) fn personal_token_organization(token: &str) -> Option<OrganizationId> {
    let (organization, secret) = token.strip_prefix(PERSONAL_TOKEN_PREFIX)?.split_once('_')?;
    if organization.len() != 32 || secret.is_empty() {
        return None;
    }
    Uuid::try_parse(organization)
        .ok()
        .map(OrganizationId::from_uuid)
}

/// Requests with a bearer credential that was unknown, expired, or revoked, per address: past
/// the limit an address is refused for the rest of the window. In memory, like the sign-in
/// limit: each replica counts its own.
#[derive(Default)]
pub(crate) struct BearerFailures {
    failures: Mutex<HashMap<String, Vec<Instant>>>,
}

const BEARER_FAILURES_PER_ADDRESS: usize = 60;
const BEARER_FAILURE_WINDOW: Duration = Duration::from_secs(60);

impl BearerFailures {
    pub(crate) fn check(&self, address: &str) -> Result<()> {
        let now = Instant::now();
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        failures.retain(|_, times| {
            times.retain(|time| now.duration_since(*time) < BEARER_FAILURE_WINDOW);
            !times.is_empty()
        });
        let Some(times) = failures
            .get(address)
            .filter(|times| times.len() >= BEARER_FAILURES_PER_ADDRESS)
        else {
            return Ok(());
        };
        let oldest = times.iter().min().copied().unwrap_or(now);
        let wait = BEARER_FAILURE_WINDOW
            .saturating_sub(now.duration_since(oldest))
            .as_secs()
            .max(1);
        Err(Error::rate_limited(
            "too many requests with a credential that is not valid; try again later",
            wait,
        ))
    }

    pub(crate) fn failed(&self, address: &str) {
        self.failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(address.to_owned())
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
        assert_eq!(personal_token_organization(&new.token), Some(org));
        assert!(is_token(&new.token));
        assert!(holds_token(&format!("export TOKEN={}", new.token)));
        assert_eq!(new.token.len(), PERSONAL_TOKEN_PREFIX.len() + 32 + 1 + 43);
        assert_eq!(new.hash, token_hash(&new.token));
        assert!(new.token.ends_with(&new.last4));
        assert_eq!(personal_token_organization("gremlet_pat_nothex_x"), None);
        assert_eq!(personal_token_organization("a-session-token"), None);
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
        let failures = BearerFailures::default();
        for _ in 0..BEARER_FAILURES_PER_ADDRESS {
            failures.check("198.51.100.1").unwrap();
            failures.failed("198.51.100.1");
        }
        assert!(failures.check("198.51.100.1").is_err());
        failures.check("198.51.100.2").unwrap();
    }
}
