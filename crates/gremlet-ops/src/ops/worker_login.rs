//! Worker login operations (D67, AGT-4, AGT-17, GOV-11; architecture section 10.4): list a
//! worker's logins, read and acknowledge the provider notice of one, sign it in through the
//! sign-in terminal, sign it out, and choose which of a worker's oh-my-pi logins Gremlet uses. A
//! worker has one login per harness and provider: one for Claude Code and Codex, which sign in
//! to one provider each, and one per provider for oh-my-pi, of which Gremlet uses the chosen
//! one at a time (D28 with D67); nothing changes the choice but a person. A personal
//! worker's logins are managed by its owner, a shared worker's by an owner or admin of the
//! organization. Owners and admins list every login; any other member lists the logins of
//! their own workers and, without the notice, those of the shared workers. Nothing here reads,
//! returns, or logs a credential: a login stays where the harness keeps it for the worker's
//! operating-system user (D70).

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{AccountId, MemberId, TerminalId, WorkerId};
use gremlet_core::model::{Harness, PresenceState, Role, UnofficialClientLogins};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::worker::{parse_terminal_ticket, terminal_ticket};
use gremlet_core::{Error, Result};
use gremlet_db::{
    AccountLimitRow, LoginRow, LoginStateRow, NewAcknowledgement, NewLogin, NewSignInTerminal,
    SignInWorkerRow, Tenant,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::worker::MEMBERS_ONLY;
use crate::accounts::{self, Blocked, Notice};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;

/// How long a sign-in terminal's ticket can be used to open it.
const TICKET_TTL: Duration = Duration::seconds(60);
/// The path a client opens the sign-in terminal's WebSocket on, with the terminal id after it.
pub const SIGN_IN_TERMINAL_PATH: &str = "/terminal/v1/sign-in/";
/// What signing out leaves on the worker (D70): Gremlet never runs the harness's logout.
const LEFT_ON_WORKER: &str =
    "Gremlet stops using this login; it stays on the machine and usable outside Gremlet.";

/// The last observation of one limit window of a login (section 13.3).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AccountLimit {
    /// The window, such as five_hour or weekly; turn for a limit error that named none.
    pub window: String,
    /// How much of the window is used, from 0 to 1, when the harness reported it.
    pub used_fraction: Option<f32>,
    /// When the window resets, when the harness reported it.
    pub resets_at: Option<Timestamp>,
    /// Until when the login is known to be exhausted in this window.
    pub limited_until: Option<Timestamp>,
    /// When this was observed.
    pub observed_at: Timestamp,
    /// limit_error: a turn ended at the limit. account_status: the harness reported it.
    pub source: String,
}

/// A worker's login for one harness and provider: the login of the worker's operating-system
/// user, where the harness keeps it (D70). Listed once the worker reports it or someone
/// acknowledges its notice; Gremlet uses it for runs only once acknowledged, and of a worker's
/// oh-my-pi logins only the chosen one. Never a credential.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WorkerLogin {
    /// The login's identifier, the same before and after its notice is acknowledged.
    pub id: AccountId,
    /// The worker it lives on.
    pub worker_id: WorkerId,
    /// The harness it pays for.
    pub harness: Harness,
    /// The provider it signs in to, in the harness's own names: anthropic for claude_code,
    /// openai for codex, and for oh_my_pi the provider of its login there, such as anthropic,
    /// openai-codex, or xai-oauth.
    pub provider: String,
    /// Whether someone acknowledged its notice, so Gremlet uses it for runs while it is chosen
    /// and not blocked. False for a login present on the machine that Gremlet does not use
    /// yet: acknowledge its notice with worker_login.acknowledge to start using it.
    pub acknowledged: bool,
    /// Whether this is the worker's login Gremlet uses for the harness. An oh-my-pi worker
    /// holds a login per provider and Gremlet uses one of them at a time: the first one
    /// acknowledged, until worker_login.choose picks another. A run whose team names a model of
    /// another provider waits with login_provider_mismatch. A Claude Code or Codex login is
    /// chosen once acknowledged.
    pub chosen: bool,
    /// What the worker last reported: signed_in, signed_out, expired (it was signed in and
    /// no longer is: sign in again), or unknown (the worker could not read it).
    pub state: PresenceState,
    /// When the worker last checked.
    pub verified_at: Option<Timestamp>,
    /// Whether the harness is the provider's official client. False for every oh-my-pi
    /// login, whose notice is a risk warning.
    pub official_client: bool,
    /// Why the login cannot be used now; null when it can.
    pub blocked: Option<Blocked>,
    /// The current provider notice for this login on this worker. Null on a shared worker for
    /// a member who is not an owner or admin, who manages none of its logins.
    pub notice: Option<Notice>,
    /// The notice version last acknowledged for this login; null until someone does.
    pub acknowledged_version: Option<i32>,
    /// Who acknowledged it.
    pub acknowledged_by_member_id: Option<MemberId>,
    /// Until when the login is at its limit; null when it is not.
    pub limited_until: Option<Timestamp>,
    /// The limit windows observed on it.
    pub limits: Vec<AccountLimit>,
    /// Who first acknowledged its notice.
    pub created_by_member_id: Option<MemberId>,
    /// When its notice was first acknowledged; null until then.
    pub created_at: Option<Timestamp>,
}

impl WorkerLogin {
    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        cx.changed(self.change(kind)?);
        Ok(())
    }

    fn change(&self, kind: ChangeKind) -> Result<Change> {
        Change::new(
            "harness_account",
            self.id.uuid(),
            kind,
            format!(
                "{} {} login on worker {}",
                self.harness, self.provider, self.worker_id
            ),
            self,
            Audience::organization(),
        )
    }
}

/// A worker that is not revoked, or not found.
async fn live_worker(cx: &mut Cx, worker_id: WorkerId) -> Result<SignInWorkerRow> {
    cx.tenant()
        .sign_in_worker(worker_id.uuid())
        .await
        .map_err(internal)?
        .filter(|worker| worker.revoked_at.is_none())
        .ok_or_else(|| Error::not_found("there is no such worker"))
}

/// Who may change a worker's logins (D67): its owner on a personal worker, an owner or admin
/// of the organization on a shared one.
fn may_manage(cx: &Cx, worker: &SignInWorkerRow) -> Decision {
    match worker.owner_member_id {
        Some(owner) if owner == cx.principal().member_id().uuid() => Decision::Allow,
        Some(_) => Decision::Deny(
            "this is another member's personal worker: only its owner manages its logins"
                .to_owned(),
        ),
        None if matches!(cx.principal().role(), Role::Owner | Role::Admin) => Decision::Allow,
        None => Decision::Deny(
            "only owners and admins manage the logins of the organization's shared workers"
                .to_owned(),
        ),
    }
}

fn forbidden_reason(harness: Harness, provider: &str) -> String {
    format!(
        "this organization forbids subscription logins through clients that are not the \
         provider's official one, and {harness} is not {provider}'s"
    )
}

fn timestamp(at: Option<OffsetDateTime>) -> Option<Timestamp> {
    at.map(Into::into)
}

/// Logins as members see them, with notice, acknowledgement, and limits.
async fn views(tenant: &mut Tenant, rows: Vec<LoginRow>) -> Result<Vec<WorkerLogin>> {
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let setting = accounts::unofficial_client_logins(tenant).await?;
    let mut acknowledged: BTreeMap<Uuid, (i32, Uuid)> = BTreeMap::new();
    for ack in tenant
        .account_acknowledgements(&ids)
        .await
        .map_err(internal)?
    {
        acknowledged
            .entry(ack.account_id)
            .or_insert((ack.notice_version, ack.member_id));
    }
    let limit_rows = tenant.account_limits(&ids).await.map_err(internal)?;
    let limited = accounts::limited_until(&limit_rows);
    let mut limits: BTreeMap<Uuid, Vec<AccountLimit>> = BTreeMap::new();
    for row in limit_rows {
        let AccountLimitRow {
            account_id,
            window,
            used_fraction,
            resets_at,
            limited_until,
            observed_at,
            source,
        } = row;
        limits.entry(account_id).or_default().push(AccountLimit {
            window,
            used_fraction,
            resets_at: timestamp(resets_at),
            limited_until: timestamp(limited_until),
            observed_at: observed_at.into(),
            source,
        });
    }
    let shared = shared_workers(tenant, rows.iter().map(|row| row.worker_id).collect()).await?;
    let now = OffsetDateTime::now_utc();
    rows.into_iter()
        .map(|row| {
            let harness: Harness = row.harness.parse().map_err(internal)?;
            let ack = acknowledged.get(&row.id).copied();
            Ok(WorkerLogin {
                id: AccountId::from_uuid(row.id),
                worker_id: WorkerId::from_uuid(row.worker_id),
                harness,
                acknowledged: true,
                chosen: row.chosen,
                state: row.state.parse().map_err(internal)?,
                verified_at: timestamp(row.verified_at),
                official_client: accounts::official(harness, &row.provider),
                blocked: accounts::blocked(&row, ack.map(|(version, _)| version), setting)?,
                notice: Some(accounts::notice(
                    harness,
                    &row.provider,
                    shared.get(&row.worker_id).copied().unwrap_or(false),
                )),
                acknowledged_version: ack.map(|(version, _)| version),
                acknowledged_by_member_id: ack.map(|(_, member)| MemberId::from_uuid(member)),
                limited_until: timestamp(
                    limited.get(&row.id).copied().filter(|until| *until > now),
                ),
                limits: limits.remove(&row.id).unwrap_or_default(),
                provider: row.provider,
                created_by_member_id: row.created_by_member_id.map(MemberId::from_uuid),
                created_at: Some(row.created_at.into()),
            })
        })
        .collect()
}

/// Whether each of these workers is shared: owned by the organization, not by a member.
async fn shared_workers(
    tenant: &mut Tenant,
    worker_ids: Vec<Uuid>,
) -> Result<BTreeMap<Uuid, bool>> {
    let mut shared = BTreeMap::new();
    for worker_id in worker_ids {
        if let std::collections::btree_map::Entry::Vacant(entry) = shared.entry(worker_id) {
            let worker = tenant.sign_in_worker(worker_id).await.map_err(internal)?;
            entry.insert(worker.is_some_and(|w| w.owner_member_id.is_none()));
        }
    }
    Ok(shared)
}

/// Logins a worker reports that nobody has acknowledged, as members see them: present on the
/// machine, not used by Gremlet until someone acknowledges the notice (D70).
async fn unused_views(tenant: &mut Tenant, rows: Vec<LoginStateRow>) -> Result<Vec<WorkerLogin>> {
    let setting = accounts::unofficial_client_logins(tenant).await?;
    let shared = shared_workers(tenant, rows.iter().map(|row| row.worker_id).collect()).await?;
    rows.into_iter()
        .map(|row| {
            let harness: Harness = row.harness.parse().map_err(internal)?;
            let official = accounts::official(harness, &row.provider);
            let forbidden = setting == UnofficialClientLogins::Forbidden && !official;
            Ok(WorkerLogin {
                id: AccountId::from_uuid(row.id),
                worker_id: WorkerId::from_uuid(row.worker_id),
                harness,
                acknowledged: false,
                chosen: false,
                state: row.state.parse().map_err(internal)?,
                verified_at: Some(row.verified_at.into()),
                official_client: official,
                blocked: Some(if forbidden {
                    Blocked::UnofficialClientForbidden
                } else {
                    Blocked::NeedsAcknowledgement
                }),
                notice: Some(accounts::notice(
                    harness,
                    &row.provider,
                    shared.get(&row.worker_id).copied().unwrap_or(false),
                )),
                provider: row.provider,
                acknowledged_version: None,
                acknowledged_by_member_id: None,
                limited_until: None,
                limits: Vec::new(),
                created_by_member_id: None,
                created_at: None,
            })
        })
        .collect()
}

/// Every login of one worker, or of every worker, by worker, harness, and provider: those
/// Gremlet uses and those the workers report that nobody has acknowledged yet.
async fn listing(tenant: &mut Tenant, worker_id: Option<Uuid>) -> Result<Vec<WorkerLogin>> {
    let rows = tenant.worker_logins(worker_id).await.map_err(internal)?;
    let unused = tenant
        .unused_login_states(worker_id)
        .await
        .map_err(internal)?;
    let mut items = views(tenant, rows).await?;
    items.extend(unused_views(tenant, unused).await?);
    items.sort_by(|a, b| {
        (a.worker_id.uuid(), a.harness.as_str(), &a.provider).cmp(&(
            b.worker_id.uuid(),
            b.harness.as_str(),
            &b.provider,
        ))
    });
    Ok(items)
}

/// Whether the caller reads every credential of the organization: owners and admins do. No
/// team reaches this, because no credential or usage operation is a team tool.
pub(crate) fn sees_credentials(cx: &Cx) -> bool {
    matches!(cx.principal().role(), Role::Owner | Role::Admin)
}

/// The logins of one worker, or of every worker, that the caller may read: every login for an
/// owner or admin; for any other member, the logins of the workers they own, and those of the
/// organization's shared workers without the notice. Another member's personal worker lists
/// nothing.
pub(crate) async fn readable_logins(
    cx: &mut Cx,
    worker_id: Option<Uuid>,
) -> Result<Vec<WorkerLogin>> {
    let every = sees_credentials(cx);
    let me = cx.principal().member_id().uuid();
    let tenant = cx.tenant();
    let items = listing(tenant, worker_id).await?;
    if every {
        return Ok(items);
    }
    let mut owners: BTreeMap<Uuid, Option<Option<Uuid>>> = BTreeMap::new();
    let mut readable = Vec::with_capacity(items.len());
    for mut login in items {
        let worker = login.worker_id.uuid();
        let owner = match owners.get(&worker) {
            Some(owner) => *owner,
            None => {
                let owner = tenant
                    .sign_in_worker(worker)
                    .await
                    .map_err(internal)?
                    .map(|row| row.owner_member_id);
                owners.insert(worker, owner);
                owner
            }
        };
        match owner {
            Some(Some(owner)) if owner == me => readable.push(login),
            Some(None) => {
                login.notice = None;
                readable.push(login);
            }
            _ => {}
        }
    }
    Ok(readable)
}

/// A worker's logins as changes every member's feed shows: published when the worker reports
/// which harnesses it is signed in to.
pub(crate) async fn login_changes(tenant: &mut Tenant, worker_id: Uuid) -> Result<Vec<Change>> {
    listing(tenant, Some(worker_id))
        .await?
        .iter()
        .map(|login| login.change(ChangeKind::Updated))
        .collect()
}

async fn view(cx: &mut Cx, row: LoginRow) -> Result<WorkerLogin> {
    views(cx.tenant(), vec![row])
        .await?
        .pop()
        .ok_or_else(|| internal("a login view went missing"))
}

async fn find_login(
    cx: &mut Cx,
    worker_id: WorkerId,
    harness: Harness,
    provider: &str,
) -> Result<Option<LoginRow>> {
    Ok(cx
        .tenant()
        .worker_logins(Some(worker_id.uuid()))
        .await
        .map_err(internal)?
        .into_iter()
        .find(|row| row.harness == harness.as_str() && row.provider == provider))
}

/// The worker's login for a harness and provider, or not found.
async fn worker_login(
    cx: &mut Cx,
    worker_id: WorkerId,
    harness: Harness,
    provider: &str,
) -> Result<LoginRow> {
    find_login(cx, worker_id, harness, provider)
        .await?
        .ok_or_else(|| {
            Error::not_found(format!("this worker has no {harness} login for {provider}"))
        })
}

/// Which logins to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerLoginListInput {
    /// Only this worker's logins. Leave it out for every worker's.
    pub worker_id: Option<WorkerId>,
}

/// Workers' logins.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkerLoginListing {
    /// By worker, then harness, then provider.
    pub items: Vec<WorkerLogin>,
    /// For each harness, whether the organization has a key that a run on a worker without a
    /// usable login for it uses. Null when the list names no worker the caller may see.
    pub organization_keys: Option<OrganizationKeyCoverage>,
}

/// Whether the organization has a key for each harness: for oh_my_pi, a key for any provider.
#[derive(Debug, Serialize, JsonSchema)]
pub struct OrganizationKeyCoverage {
    /// Whether the organization has a key for claude_code.
    pub claude_code: bool,
    /// Whether the organization has a key for codex.
    pub codex: bool,
    /// Whether the organization has a key for oh_my_pi, for any provider.
    pub oh_my_pi: bool,
}

pub struct WorkerLoginList;

impl Operation for WorkerLoginList {
    type Input = WorkerLoginListInput;
    type Output = WorkerLoginListing;

    const DEF: OperationDef = OperationDef {
        name: "worker_login.list",
        summary: "List workers' harness logins",
        description: "Lists the harness logins of one worker, or of every worker: each one's \
            harness and provider, whether it is signed in as the worker last reported, whether \
            it is the one Gremlet uses, whether and why it is blocked, its current provider \
            notice and who acknowledged it, and until when it is at its limit. A worker has one \
            login per harness and provider; oh-my-pi lists one per provider it is signed in to, \
            of which Gremlet uses the chosen one. A run on a worker without a usable login uses \
            the organization's key for the harness. Owners and admins see every login; any \
            other member sees the logins of the workers they own and those of the \
            organization's shared workers, the latter without the notice, and nothing of \
            another member's personal worker. organization_keys says, for a worker the caller \
            may see, which harnesses the organization has a key for, without the keys \
            themselves. Never returns a credential.",
        http: HttpBinding::get("/v1/workers/logins"),
        capability: Capability::Accounts,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let worker_id = input.worker_id.map(|id| id.uuid());
        let items = readable_logins(cx, worker_id).await?;
        let sees_worker = match worker_id {
            _ if sees_credentials(cx) => true,
            Some(worker_id) => {
                let me = cx.principal().member_id().uuid();
                cx.tenant()
                    .sign_in_worker(worker_id)
                    .await
                    .map_err(internal)?
                    .is_some_and(|worker| worker.owner_member_id.is_none_or(|owner| owner == me))
            }
            None => !items.is_empty(),
        };
        let organization_keys = if sees_worker {
            let keys = cx.tenant().harness_keys().await.map_err(internal)?;
            let has = |harness: Harness| keys.iter().any(|key| key.harness == harness.as_str());
            Some(OrganizationKeyCoverage {
                claude_code: has(Harness::ClaudeCode),
                codex: has(Harness::Codex),
                oh_my_pi: has(Harness::OhMyPi),
            })
        } else {
            None
        };
        Ok(WorkerLoginListing {
            items,
            organization_keys,
        })
    }
}

/// The login whose notice to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerLoginNoticeInput {
    /// The worker.
    pub worker_id: WorkerId,
    /// The harness.
    pub harness: Harness,
    /// The provider, such as anthropic. Leave it out for claude_code (anthropic) and codex
    /// (openai); required for oh_my_pi.
    pub provider: Option<String>,
}

pub struct WorkerLoginNotice;

impl Operation for WorkerLoginNotice {
    type Input = WorkerLoginNoticeInput;
    type Output = Notice;

    const DEF: OperationDef = OperationDef {
        name: "worker_login.notice",
        summary: "Read the notice for a worker login",
        description: "Returns the provider notice to acknowledge before signing a worker in to \
            a harness with a subscription. For oh-my-pi it is a warning that it is not the \
            provider's official client and the provider may restrict or ban the account. On a \
            shared worker it also says that the teams of every member whose runs the worker \
            takes will use the login.",
        http: HttpBinding::get("/v1/workers/logins/notice"),
        capability: Capability::Accounts,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "harness": "claude_code"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let worker = live_worker(cx, input.worker_id).await?;
        Ok(accounts::notice(
            input.harness,
            &provider,
            worker.owner_member_id.is_none(),
        ))
    }
}

/// The notice to acknowledge, for a worker's login.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerLoginAcknowledgeInput {
    /// The worker.
    pub worker_id: WorkerId,
    /// The harness.
    pub harness: Harness,
    /// The provider, such as anthropic. Leave it out for claude_code (anthropic) and codex
    /// (openai); required for oh_my_pi.
    pub provider: Option<String>,
    /// The version of the notice you read, from worker_login.notice.
    pub notice_version: i32,
    /// For a risk notice, the provider's name, typed to confirm, as the notice's
    /// confirmation gives it. Leave it out for terms.
    pub confirmation: Option<String>,
}

pub struct WorkerLoginAcknowledge;

impl Operation for WorkerLoginAcknowledge {
    type Input = WorkerLoginAcknowledgeInput;
    type Output = WorkerLogin;

    const DEF: OperationDef = OperationDef {
        name: "worker_login.acknowledge",
        summary: "Acknowledge the notice for a worker login",
        description: "Records that you read and accept the current provider notice for a \
            worker's login to a harness and provider, with the version and a hash of the exact \
            text, and creates the login if the worker has none for that provider yet. The \
            worker's first acknowledged login for a harness is the one Gremlet uses; for \
            oh-my-pi, choose another with worker_login.choose. You can then sign it in with \
            worker_login.sign_in. A risk notice (every oh-my-pi login) also needs the \
            provider's name typed as confirmation. On a personal worker only its owner can do \
            this; on a shared worker, an owner or admin. Refused for oh-my-pi while the \
            organization forbids unofficial clients.",
        http: HttpBinding::post("/v1/workers/logins/acknowledge"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "harness": "claude_code", "notice_version": 1}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let worker = live_worker(cx, input.worker_id).await?;
        if let Decision::Deny(reason) = may_manage(cx, &worker) {
            return Ok(Decision::Deny(reason));
        }
        if !accounts::official(input.harness, &provider)
            && accounts::unofficial_client_logins(cx.tenant()).await?
                == UnofficialClientLogins::Forbidden
        {
            return Ok(Decision::Deny(forbidden_reason(input.harness, &provider)));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let worker = live_worker(cx, input.worker_id).await?;
        let notice = accounts::notice(input.harness, &provider, worker.owner_member_id.is_none());
        if input.notice_version != notice.version {
            return Err(Error::conflict(format!(
                "the current notice is version {}; read it and acknowledge that version",
                notice.version
            )));
        }
        if let Some(expected) = &notice.confirmation {
            let typed = input.confirmation.as_deref().map(str::trim);
            if !typed.is_some_and(|typed| typed.eq_ignore_ascii_case(expected)) {
                return Err(Error::invalid_input(format!(
                    "this is a risk warning: type {expected:?} as confirmation to accept it"
                )));
            }
        }
        let member = cx.principal().member_id();
        let (row, created) = match find_login(cx, input.worker_id, input.harness, &provider).await?
        {
            Some(row) => (row, false),
            None => {
                let row = cx
                    .tenant()
                    .insert_login(&NewLogin {
                        id: Uuid::now_v7(),
                        worker_id: input.worker_id.uuid(),
                        harness: input.harness.as_str(),
                        provider: &provider,
                        created_by_member_id: member.uuid(),
                    })
                    .await
                    .map_err(internal)?;
                (row, true)
            }
        };
        let ack = cx
            .tenant()
            .insert_acknowledgement(&NewAcknowledgement {
                account_id: row.id,
                member_id: member.uuid(),
                harness: &row.harness,
                provider: &row.provider,
                notice_kind: notice.kind.as_str(),
                notice_version: notice.version,
                text_hash: &notice.text_hash(),
            })
            .await
            .map_err(internal)?;
        let reported = row.verified_at.is_some();
        let provider = row.provider.clone();
        let login = view(cx, row).await?;
        if created {
            login.changed(
                cx,
                if reported {
                    ChangeKind::Updated
                } else {
                    ChangeKind::Created
                },
            )?;
        }
        let change = Change::new(
            "account_acknowledgement",
            login.id.uuid(),
            ChangeKind::Created,
            format!(
                "worker_login.notice_acknowledged {} {} on worker {} {} notice version {} sha256 {} at {}",
                login.harness,
                provider,
                login.worker_id,
                ack.notice_kind,
                ack.notice_version,
                hex(&ack.text_hash),
                ack.acknowledged_at
                    .format(&time::format_description::well_known::Rfc3339)
                    .map_err(internal)?,
            ),
            &login,
            Audience::organization(),
        )?;
        cx.changed(change);
        Ok(login)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The login to sign in.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerLoginSignInInput {
    /// The worker.
    pub worker_id: WorkerId,
    /// The harness.
    pub harness: Harness,
    /// The provider, such as openai-codex. Leave it out for claude_code (anthropic) and codex
    /// (openai); required for oh_my_pi.
    pub provider: Option<String>,
}

/// A terminal on the worker that runs only the harness's sign-in command in the login's
/// account home. Open it within a minute; it can be opened once.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SignInTerminal {
    /// The terminal's identifier.
    pub terminal_id: TerminalId,
    /// Where to open the terminal's WebSocket on this instance: binary messages carry the
    /// terminal's bytes both ways, and the stream ends when the sign-in command exits.
    pub stream_path: String,
    /// Offer it as a WebSocket subprotocol, next to gremlet-terminal.v1, to open the
    /// terminal. Single use and short-lived; it opens nothing else.
    pub ticket: String,
    /// When the ticket stops opening the terminal.
    pub expires_at: Timestamp,
}

pub struct WorkerLoginSignIn;

impl Operation for WorkerLoginSignIn {
    type Input = WorkerLoginSignInInput;
    type Output = SignInTerminal;

    const DEF: OperationDef = OperationDef {
        name: "worker_login.sign_in",
        summary: "Sign a worker in to a harness",
        description: "Opens a terminal on a worker that runs exactly one command, the \
            harness's own sign-in for the harness's standard location on that worker, and closes \
            when that command exits. You complete the provider's flow in it; the login stays \
            where the harness keeps it, usable outside Gremlet too, and Gremlet never displays, \
            stores, or logs it. You must have acknowledged the login's current notice with \
            worker_login.acknowledge. On a personal worker only its owner can do this; on a \
            shared worker, an owner or admin.",
        http: HttpBinding::post("/v1/workers/logins/sign-in").created(),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "harness": "claude_code"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let worker = live_worker(cx, input.worker_id).await?;
        if let Decision::Deny(reason) = may_manage(cx, &worker) {
            return Ok(Decision::Deny(reason));
        }
        let row = worker_login(cx, input.worker_id, input.harness, &provider).await?;
        let login = view(cx, row).await?;
        if login.blocked == Some(Blocked::UnofficialClientForbidden) {
            return Ok(Decision::Deny(forbidden_reason(login.harness, &provider)));
        }
        let version =
            accounts::notice(login.harness, &provider, worker.owner_member_id.is_none()).version;
        let member = cx.principal().member_id().uuid();
        let acknowledged = cx
            .tenant()
            .account_acknowledgements(&[login.id.uuid()])
            .await
            .map_err(internal)?
            .into_iter()
            .any(|ack| ack.member_id == member && ack.notice_version == version);
        if !acknowledged {
            return Ok(Decision::Deny(format!(
                "acknowledge the current {provider} notice (version {version}) with \
                 worker_login.acknowledge first",
            )));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let row = worker_login(cx, input.worker_id, input.harness, &provider).await?;
        let (org_id, member_id) = (cx.principal().org_id(), cx.principal().member_id());
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("the operating system provides randomness");
        let ticket = terminal_ticket(org_id, &URL_SAFE_NO_PAD.encode(secret));
        let (_, ticket_hash) = parse_terminal_ticket(&ticket)
            .ok_or_else(|| internal("a fresh ticket did not parse"))?;
        let terminal_id = TerminalId::new();
        let expires_at = OffsetDateTime::now_utc() + TICKET_TTL;
        cx.tenant()
            .insert_sign_in_terminal(&NewSignInTerminal {
                id: terminal_id.uuid(),
                account_id: row.id,
                worker_id: input.worker_id.uuid(),
                member_id: member_id.uuid(),
                ticket_hash: &ticket_hash,
                expires_at,
            })
            .await
            .map_err(internal)?;
        #[derive(Serialize)]
        struct Opened {
            id: TerminalId,
            account_id: AccountId,
            worker_id: WorkerId,
            member_id: MemberId,
            expires_at: Timestamp,
        }
        let account_id = AccountId::from_uuid(row.id);
        let change = Change::new(
            "sign_in_terminal",
            terminal_id.uuid(),
            ChangeKind::Created,
            format!(
                "for the {} {provider} login {account_id} on worker {}",
                input.harness, input.worker_id
            ),
            &Opened {
                id: terminal_id,
                account_id,
                worker_id: input.worker_id,
                member_id,
                expires_at: expires_at.into(),
            },
            Audience::member(member_id),
        )?;
        cx.changed(change);
        Ok(SignInTerminal {
            stream_path: format!("{SIGN_IN_TERMINAL_PATH}{terminal_id}"),
            terminal_id,
            ticket,
            expires_at: expires_at.into(),
        })
    }
}

/// The login to sign out.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerLoginSignOutInput {
    /// The worker.
    pub worker_id: WorkerId,
    /// The harness.
    pub harness: Harness,
    /// The provider, such as openai-codex. Leave it out for claude_code (anthropic) and codex
    /// (openai); required for oh_my_pi.
    pub provider: Option<String>,
}

/// A login removed from Gremlet.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SignedOutLogin {
    /// The login as it was.
    pub login: WorkerLogin,
    /// What stays on the worker: Gremlet stops using this login; it stays on the machine and
    /// usable outside Gremlet. Show it to the person who signed out.
    pub left_on_worker: String,
}

pub struct WorkerLoginSignOut;

impl Operation for WorkerLoginSignOut {
    type Input = WorkerLoginSignOutInput;
    type Output = SignedOutLogin;

    const DEF: OperationDef = OperationDef {
        name: "worker_login.sign_out",
        summary: "Sign a worker out of a harness",
        description: "Removes a worker's login for a harness and provider from Gremlet: no new \
            run uses it, and runs on that worker use the organization's key for the harness if \
            one is set. Signing out the oh-my-pi login Gremlet uses leaves the worker without \
            one until someone chooses another with worker_login.choose. \
            Gremlet never runs the harness's logout: the login stays on the machine and usable \
            outside Gremlet, and the result says so in left_on_worker. On a personal worker \
            only its owner can do this; on a shared worker, an owner or admin.",
        http: HttpBinding::post("/v1/workers/logins/sign-out"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "harness": "codex"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let worker = live_worker(cx, input.worker_id).await?;
        Ok(may_manage(cx, &worker))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let row = worker_login(cx, input.worker_id, input.harness, &provider).await?;
        let login = view(cx, row).await?;
        cx.tenant()
            .delete_login(login.id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| {
                Error::not_found(format!(
                    "this worker has no {} login for {provider}",
                    input.harness
                ))
            })?;
        let still_reported = cx
            .tenant()
            .unused_login_states(Some(input.worker_id.uuid()))
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|row| row.harness == input.harness.as_str() && row.provider == provider)
            .collect::<Vec<_>>();
        match unused_views(cx.tenant(), still_reported).await?.pop() {
            Some(present) => present.changed(cx, ChangeKind::Updated)?,
            None => login.changed(cx, ChangeKind::Deleted)?,
        }
        Ok(SignedOutLogin {
            login,
            left_on_worker: LEFT_ON_WORKER.to_owned(),
        })
    }
}

/// The login to use.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerLoginChooseInput {
    /// The worker.
    pub worker_id: WorkerId,
    /// The harness.
    pub harness: Harness,
    /// The provider of the login to use, such as xai-oauth.
    pub provider: String,
}

pub struct WorkerLoginChoose;

impl Operation for WorkerLoginChoose {
    type Input = WorkerLoginChooseInput;
    type Output = WorkerLogin;

    const DEF: OperationDef = OperationDef {
        name: "worker_login.choose",
        summary: "Choose which of a worker's logins Gremlet uses",
        description: "Makes one of a worker's acknowledged logins for a harness the one Gremlet \
            uses for runs. oh-my-pi holds a login per provider and Gremlet uses one of them at a \
            time: the first one acknowledged, until you choose another here. Nothing else \
            changes the choice: a run whose team names a model of another provider waits with \
            login_provider_mismatch until you choose that provider's login or change the team's \
            models. On a personal worker only its owner can do this; on a shared worker, an \
            owner or admin.",
        http: HttpBinding::post("/v1/workers/logins/choose"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "harness": "oh_my_pi", "provider": "openai-codex"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let provider = accounts::provider_for(input.harness, Some(&input.provider))?;
        let worker = live_worker(cx, input.worker_id).await?;
        if let Decision::Deny(reason) = may_manage(cx, &worker) {
            return Ok(Decision::Deny(reason));
        }
        if !accounts::official(input.harness, &provider)
            && accounts::unofficial_client_logins(cx.tenant()).await?
                == UnofficialClientLogins::Forbidden
        {
            return Ok(Decision::Deny(forbidden_reason(input.harness, &provider)));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, Some(&input.provider))?;
        let not_acknowledged = || {
            Error::not_found(format!(
                "this worker has no {} login for {provider} that Gremlet may use: read its \
                 notice and acknowledge it first (worker_login.notice, then \
                 worker_login.acknowledge); it can be chosen before the worker reports it",
                input.harness
            ))
        };
        let row = find_login(cx, input.worker_id, input.harness, &provider)
            .await?
            .ok_or_else(not_acknowledged)?;
        let changed = cx
            .tenant()
            .choose_login(row.id)
            .await
            .map_err(internal)?
            .ok_or_else(not_acknowledged)?;
        let logins: Vec<LoginRow> = cx
            .tenant()
            .worker_logins(Some(input.worker_id.uuid()))
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|login| login.harness == input.harness.as_str())
            .collect();
        let mut chosen = None;
        for login in views(cx.tenant(), logins).await? {
            if login.chosen {
                cx.changed(Change::new(
                    "harness_account",
                    login.id.uuid(),
                    ChangeKind::Updated,
                    format!(
                        "worker_login.chosen {} {} on worker {}{}",
                        login.harness,
                        login.provider,
                        login.worker_id,
                        if changed {
                            ""
                        } else {
                            " (already the chosen one)"
                        }
                    ),
                    &login,
                    Audience::organization(),
                )?);
                chosen = Some(login);
            } else if changed {
                login.changed(cx, ChangeKind::Updated)?;
            }
        }
        chosen.ok_or_else(|| {
            Error::conflict(
                "the worker's logins changed while this one was being chosen; list them and \
                 choose again",
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_names_its_organization_and_hashes_whole() {
        let org = gremlet_core::id::OrganizationId::new();
        let ticket = terminal_ticket(org, "c2VjcmV0");
        let (named, hash) = parse_terminal_ticket(&ticket).expect("parses");
        assert_eq!(named, org);
        let edited = ticket.replacen("gst_", "gst_0", 1);
        assert!(parse_terminal_ticket(&edited).is_none_or(|(_, other)| other != hash));
    }
}
