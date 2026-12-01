//! Harness account operations (AGT-4, AGT-10, AGT-17, GOV-11; architecture sections 10.4,
//! 13.3, and 13.4): add, list, acknowledge the provider notice of, sign in, order, and remove a
//! member's accounts, and set the member's routing between them. An
//! account belongs to its member: every operation on one is the owner's alone, and to anyone
//! else it does not exist. Nothing here reads, returns, or logs a credential: a subscription's
//! login stays in the harness's own store on the worker, and an API key is sealed as the
//! member's secret and never returned.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{AccountId, MemberId, TerminalId, WorkerId};
use gremlet_core::model::{AccountKind, Harness, PresenceState, UnofficialClientLogins};
use gremlet_core::principal::Principal;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::worker::{parse_sign_in_ticket, sign_in_ticket};
use gremlet_core::{Error, Result};
use gremlet_db::{
    AccountRow, NewAccount, NewAcknowledgement, NewSecret, NewSignInTerminal, RoutingRuleRow,
    SecretScope, unique_violation,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::secret::SecretValueInput;
use super::worker::MEMBERS_ONLY;
use crate::accounts::{self, Blocked, Notice};
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;
use crate::secrets;

const LABEL_MAX_CHARS: usize = 100;
/// How long a sign-in terminal's ticket can be used to open it.
const TICKET_TTL: Duration = Duration::seconds(60);
/// The path a client opens the sign-in terminal's WebSocket on, with the terminal id after it.
pub const SIGN_IN_TERMINAL_PATH: &str = "/terminal/v1/sign-in/";

/// What one worker last reported about an account's home there.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AccountPresence {
    /// The worker.
    pub worker_id: WorkerId,
    /// signed_in, signed_out, expired (it was signed in and no longer is: sign in again), or
    /// unknown (the worker could not read it).
    pub state: PresenceState,
    /// When the worker last checked.
    pub verified_at: Timestamp,
}

/// The last observation of one limit window of an account (section 13.3). An observation, not
/// a promise: use of the account outside Gremlet moves it unseen until the next report.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AccountLimit {
    /// The window, as the harness names it; turn for a limit error that ended a turn.
    pub window: String,
    /// The fraction of the window used, from 0 to 1, when known.
    pub used_fraction: Option<f32>,
    /// When the window resets, when the provider said.
    pub resets_at: Option<Timestamp>,
    /// Until when the account is known to be exhausted in this window. A run does not use the
    /// account before then.
    pub limited_until: Option<Timestamp>,
    /// When it was observed.
    pub observed_at: Timestamp,
    /// limit_error: a limit error ended a turn. account_status: the harness reported it.
    pub source: String,
}

/// A harness account: one way its member pays for one harness. Never a credential.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Account {
    /// The account's identifier.
    pub id: AccountId,
    /// The member it belongs to. No one else can use or see it.
    pub member_id: MemberId,
    /// The harness it pays for.
    pub harness: Harness,
    /// The provider it signs in to, such as anthropic.
    pub provider: String,
    /// subscription: a login the member creates with the harness's own sign-in on each
    /// worker. api_key: a provider key, usable on any worker.
    pub kind: AccountKind,
    /// The member's name for it, unique among their accounts.
    pub label: String,
    /// Whether the harness is the provider's official client. False for every oh-my-pi
    /// subscription, whose notice is a risk warning.
    pub official_client: bool,
    /// Why the account cannot be used now; null when it can.
    pub blocked: Option<Blocked>,
    /// The current provider notice of a subscription account; null for an API key.
    pub notice: Option<Notice>,
    /// The notice version the member last acknowledged; null until they do.
    pub acknowledged_version: Option<i32>,
    /// Where the account's home exists, as each worker last reported it. Empty for an API
    /// key, which needs no home.
    pub presence: Vec<AccountPresence>,
    /// Its place in your order for its harness: a run uses the first account in that order
    /// that is signed in on its worker and not limited. Null sorts after every ordered account,
    /// subscriptions before API keys, oldest first.
    pub routing_order: Option<i32>,
    /// For an API key: whether a run may move to it when a subscription account ranked before
    /// it is limited. Off until you turn it on, because it costs money.
    pub allow_as_fallback: bool,
    /// The limit windows observed on the account.
    pub limits: Vec<AccountLimit>,
    /// When the account was added.
    pub created_at: Timestamp,
}

impl Account {
    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        let change = Change::new(
            "harness_account",
            self.id.uuid(),
            kind,
            format!(
                "{} ({} {}, {})",
                self.label, self.harness, self.provider, self.kind
            ),
            self,
        )?
        .for_member(self.member_id);
        cx.changed(change);
        Ok(())
    }
}

fn caller(cx: &Cx) -> MemberId {
    let Principal::Member { member_id, .. } = *cx.principal();
    member_id
}

/// The caller's own account. Another member's, an admin's included, is not found.
async fn own_account(cx: &mut Cx, id: AccountId) -> Result<AccountRow> {
    let member = caller(cx);
    match cx.tenant().account(id.uuid()).await.map_err(internal)? {
        Some(row) if row.member_id == member.uuid() => Ok(row),
        _ => Err(Error::not_found("there is no such account")),
    }
}

/// Accounts as their owner sees them, with notice, acknowledgement, and presence.
async fn views(cx: &mut Cx, rows: Vec<AccountRow>) -> Result<Vec<Account>> {
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let setting = accounts::unofficial_client_logins(cx.tenant()).await?;
    let mut acknowledged = BTreeMap::new();
    for ack in cx
        .tenant()
        .account_acknowledgements(&ids)
        .await
        .map_err(internal)?
    {
        acknowledged
            .entry(ack.account_id)
            .or_insert(ack.notice_version);
    }
    let mut limits: BTreeMap<Uuid, Vec<AccountLimit>> = BTreeMap::new();
    for row in cx.tenant().account_limits(&ids).await.map_err(internal)? {
        limits
            .entry(row.account_id)
            .or_default()
            .push(AccountLimit {
                window: row.window,
                used_fraction: row.used_fraction,
                resets_at: row.resets_at.map(Into::into),
                limited_until: row.limited_until.map(Into::into),
                observed_at: row.observed_at.into(),
                source: row.source,
            });
    }
    let mut presence: BTreeMap<Uuid, Vec<AccountPresence>> = BTreeMap::new();
    for row in cx.tenant().account_presence(&ids).await.map_err(internal)? {
        presence
            .entry(row.account_id)
            .or_default()
            .push(AccountPresence {
                worker_id: WorkerId::from_uuid(row.worker_id),
                state: row.state.parse().map_err(internal)?,
                verified_at: row.verified_at.into(),
            });
    }
    rows.into_iter()
        .map(|row| {
            let harness: Harness = row.harness.parse().map_err(internal)?;
            let kind: AccountKind = row.kind.parse().map_err(internal)?;
            let acknowledged_version = acknowledged.get(&row.id).copied();
            Ok(Account {
                id: AccountId::from_uuid(row.id),
                member_id: MemberId::from_uuid(row.member_id),
                harness,
                official_client: accounts::official(harness, &row.provider),
                blocked: accounts::blocked(&row, acknowledged_version, setting)?,
                notice: (kind == AccountKind::Subscription)
                    .then(|| accounts::notice(harness, &row.provider)),
                acknowledged_version,
                presence: presence.remove(&row.id).unwrap_or_default(),
                routing_order: row.routing_order,
                allow_as_fallback: row.allow_as_fallback,
                limits: limits.remove(&row.id).unwrap_or_default(),
                provider: row.provider,
                kind,
                label: row.label,
                created_at: row.created_at.into(),
            })
        })
        .collect()
}

async fn view(cx: &mut Cx, row: AccountRow) -> Result<Account> {
    views(cx, vec![row])
        .await?
        .pop()
        .ok_or_else(|| internal("an account view went missing"))
}

fn forbidden_reason(harness: Harness, provider: &str) -> String {
    format!(
        "this organization forbids subscription logins through clients that are not the \
         provider's official one, and {harness} is not {provider}'s"
    )
}

/// An account to add.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountCreateInput {
    /// The harness it pays for.
    pub harness: Harness,
    /// subscription: sign in with the harness's own flow on each worker, after acknowledging
    /// the provider's notice. api_key: give the key in api_key.
    pub kind: AccountKind,
    /// The provider, such as anthropic. Leave it out for claude_code (anthropic) and codex
    /// (openai); required for oh_my_pi.
    pub provider: Option<String>,
    /// Your name for the account, 1 to 100 characters, unique among your accounts.
    pub label: String,
    /// The provider's API key, for kind api_key only. Stored encrypted; no operation ever
    /// returns it.
    pub api_key: Option<SecretValueInput>,
}

pub struct AccountCreate;

impl Operation for AccountCreate {
    type Input = AccountCreateInput;
    type Output = Account;

    const DEF: OperationDef = OperationDef {
        name: "account.create",
        summary: "Add a harness account",
        description: "Adds one of your own harness accounts. A subscription account is a login \
            you create with the harness's own sign-in, in a terminal on each worker you use \
            (account.sign_in); it is returned blocked as needs_acknowledgement with the \
            provider's notice, which you accept with account.acknowledge before it can be \
            signed in or used. For oh-my-pi the notice is a warning that it is not the \
            provider's official client and the provider may restrict or ban the account. An \
            api_key account stores the key encrypted and works on any worker; the key is never \
            returned. An organization that forbids unofficial clients refuses oh-my-pi \
            subscription accounts. Only you can use or see your accounts.",
        http: HttpBinding::post("/v1/accounts").created(),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"harness": "claude_code", "kind": "subscription", "label": "Work Claude"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        if input.kind == AccountKind::Subscription
            && !accounts::official(input.harness, &provider)
            && accounts::unofficial_client_logins(cx.tenant()).await?
                == UnofficialClientLogins::Forbidden
        {
            return Ok(Decision::Deny(forbidden_reason(input.harness, &provider)));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let label = input.label.trim();
        if label.is_empty() || label.chars().count() > LABEL_MAX_CHARS {
            return Err(Error::invalid_input("label must be 1 to 100 characters"));
        }
        let member = caller(cx);
        let id = Uuid::now_v7();
        let secret_id = match (input.kind, input.api_key) {
            (AccountKind::Subscription, None) => None,
            (AccountKind::Subscription, Some(_)) => {
                return Err(Error::invalid_input(
                    "a subscription account takes no api_key: you sign in on the worker",
                ));
            }
            (AccountKind::ApiKey, None) => {
                return Err(Error::invalid_input("an api_key account needs api_key"));
            }
            (AccountKind::ApiKey, Some(key)) => {
                let keyring = cx.keys.clone();
                let keys = keyring.keys(cx.tenant()).await.map_err(internal)?;
                let secret_id = Uuid::now_v7();
                let scope = SecretScope::Member(member.uuid());
                let name = format!("GREMLET_ACCOUNT_{}", id.simple());
                let sealed = secrets::seal(&keys, secret_id, scope, &name, &key.0)?;
                cx.tenant()
                    .insert_secret(&NewSecret {
                        id: secret_id,
                        scope,
                        name: &name,
                        ciphertext: &sealed.ciphertext,
                        nonce: &sealed.nonce,
                        key_version: sealed.key_version,
                        created_by_member_id: Some(member.uuid()),
                    })
                    .await
                    .map_err(internal)?;
                Some(secret_id)
            }
        };
        let row = cx
            .tenant()
            .insert_account(&NewAccount {
                id,
                member_id: member.uuid(),
                harness: input.harness.as_str(),
                provider: &provider,
                kind: input.kind.as_str(),
                label,
                secret_id,
            })
            .await
            .map_err(|error| {
                if unique_violation(&error).is_some() {
                    Error::conflict("you already have an account with this label")
                } else {
                    internal(error)
                }
            })?;
        let account = view(cx, row).await?;
        account.changed(cx, ChangeKind::Created)?;
        Ok(account)
    }
}

/// No input: the accounts listed are your own.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountListInput {}

/// Your harness accounts.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AccountListing {
    /// Your accounts in your order: by routing_order, then subscriptions before API keys,
    /// then oldest first.
    pub items: Vec<Account>,
    /// Your same-provider routing rules. A provider without one has it off.
    pub routing: Vec<ProviderRouting>,
}

pub struct AccountList;

impl Operation for AccountList {
    type Input = AccountListInput;
    type Output = AccountListing;

    const DEF: OperationDef = OperationDef {
        name: "account.list",
        summary: "List your harness accounts",
        description: "Lists your own harness accounts in your order: each one's harness, \
            provider, kind, whether and why it is blocked, the current provider notice of a \
            subscription, the version you acknowledged, on which workers its home is signed \
            in, its place in your order, whether an API key may take over from a limited \
            subscription, and the limits observed on it; and your same-provider routing rules. \
            Another member's accounts are never listed, not even to an admin.",
        http: HttpBinding::get("/v1/accounts"),
        capability: Capability::Accounts,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let member = caller(cx);
        let rows = cx
            .tenant()
            .member_accounts(member.uuid())
            .await
            .map_err(internal)?;
        let routing = cx
            .tenant()
            .routing_rules(member.uuid())
            .await
            .map_err(internal)?
            .into_iter()
            .map(|row| ProviderRouting::from_row(row, None))
            .collect::<Result<_>>()?;
        Ok(AccountListing {
            items: views(cx, rows).await?,
            routing,
        })
    }
}

/// The notice to acknowledge.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountAcknowledgeInput {
    /// One of your subscription accounts.
    pub account_id: AccountId,
    /// The version of the notice you read, from the account's notice.
    pub notice_version: i32,
    /// For a risk notice, the provider's name, typed to confirm, as the notice's
    /// confirmation gives it. Leave it out for terms.
    pub confirmation: Option<String>,
}

pub struct AccountAcknowledge;

impl Operation for AccountAcknowledge {
    type Input = AccountAcknowledgeInput;
    type Output = Account;

    const DEF: OperationDef = OperationDef {
        name: "account.acknowledge",
        summary: "Acknowledge a provider notice",
        description: "Records that you read and accept the current provider notice of one of \
            your subscription accounts, with the version and a hash of the exact text, so that \
            the account can be signed in and used. A risk notice (every oh-my-pi subscription) \
            also needs the provider's name typed as confirmation. Only the account's owner can \
            acknowledge, and only as a person: no admin, team, or agent can accept a notice on \
            a member's behalf. Acknowledging the same version again changes nothing.",
        http: HttpBinding::post("/v1/accounts/acknowledge"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"account_id": "acct_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "notice_version": 1}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = own_account(cx, input.account_id).await?;
        if row.kind != AccountKind::Subscription.as_str() {
            return Err(Error::invalid_input(
                "an API key account has no provider notice to acknowledge",
            ));
        }
        let harness: Harness = row.harness.parse().map_err(internal)?;
        let notice = accounts::notice(harness, &row.provider);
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
        let member = caller(cx);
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
        let account = view(cx, row).await?;
        let change = Change::new(
            "account_acknowledgement",
            account.id.uuid(),
            ChangeKind::Created,
            format!(
                "account.notice_acknowledged {} {} {} notice version {} sha256 {} at {}",
                account.harness,
                account.provider,
                ack.notice_kind,
                ack.notice_version,
                hex(&ack.text_hash),
                ack.acknowledged_at
                    .format(&time::format_description::well_known::Rfc3339)
                    .map_err(internal)?,
            ),
            &account,
        )?
        .for_member(member);
        cx.changed(change);
        Ok(account)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The account to sign in, and where.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountSignInInput {
    /// One of your subscription accounts, with its current notice acknowledged.
    pub account_id: AccountId,
    /// The worker to sign in on: the organization's or your own.
    pub worker_id: WorkerId,
}

/// A terminal on the worker that runs only the harness's sign-in command in the account's
/// home. Open it within a minute; it can be opened once.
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

pub struct AccountSignIn;

impl Operation for AccountSignIn {
    type Input = AccountSignInInput;
    type Output = SignInTerminal;

    const DEF: OperationDef = OperationDef {
        name: "account.sign_in",
        summary: "Sign an account in on a worker",
        description: "Opens a terminal on a worker that runs exactly one command, the \
            harness's own sign-in, in the account's home there, and closes when that command \
            exits. You complete the provider's flow in it; the login stays in the harness's own \
            store on that worker, and Gremlet never displays, stores, or logs it. Only for your \
            own subscription accounts whose current notice you acknowledged, on a worker of the \
            organization or your own. Refused for oh-my-pi subscriptions while the organization \
            forbids unofficial clients.",
        http: HttpBinding::post("/v1/accounts/sign-in").created(),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"account_id": "acct_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let row = own_account(cx, input.account_id).await?;
        if row.kind != AccountKind::Subscription.as_str() {
            return Err(Error::invalid_input(
                "an API key account needs no sign-in: it works on any worker",
            ));
        }
        let account = view(cx, row).await?;
        match account.blocked {
            Some(Blocked::UnofficialClientForbidden) => {
                return Ok(Decision::Deny(forbidden_reason(
                    account.harness,
                    &account.provider,
                )));
            }
            Some(Blocked::NeedsAcknowledgement) => {
                return Ok(Decision::Deny(format!(
                    "acknowledge the current {} notice (version {}) with account.acknowledge first",
                    account.provider,
                    account.notice.as_ref().map_or(1, |notice| notice.version),
                )));
            }
            None => {}
        }
        let member = caller(cx);
        let worker = cx
            .tenant()
            .sign_in_worker(input.worker_id.uuid())
            .await
            .map_err(internal)?
            .filter(|worker| worker.revoked_at.is_none())
            .ok_or_else(|| Error::not_found("there is no such worker"))?;
        if worker
            .owner_member_id
            .is_some_and(|owner| owner != member.uuid())
        {
            return Ok(Decision::Deny(
                "this worker is another member's own: sign in on the organization's workers or yours"
                    .to_owned(),
            ));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let Principal::Member {
            org_id, member_id, ..
        } = *cx.principal();
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("the operating system provides randomness");
        let ticket = sign_in_ticket(org_id, &URL_SAFE_NO_PAD.encode(secret));
        let (_, ticket_hash) = parse_sign_in_ticket(&ticket)
            .ok_or_else(|| internal("a fresh ticket did not parse"))?;
        let terminal_id = TerminalId::new();
        let expires_at = OffsetDateTime::now_utc() + TICKET_TTL;
        cx.tenant()
            .insert_sign_in_terminal(&NewSignInTerminal {
                id: terminal_id.uuid(),
                account_id: input.account_id.uuid(),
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
            expires_at: Timestamp,
        }
        let change = Change::new(
            "sign_in_terminal",
            terminal_id.uuid(),
            ChangeKind::Created,
            format!(
                "for account {} on worker {}",
                input.account_id, input.worker_id
            ),
            &Opened {
                id: terminal_id,
                account_id: input.account_id,
                worker_id: input.worker_id,
                expires_at: expires_at.into(),
            },
        )?
        .for_member(member_id);
        cx.changed(change);
        Ok(SignInTerminal {
            stream_path: format!("{SIGN_IN_TERMINAL_PATH}{terminal_id}"),
            terminal_id,
            ticket,
            expires_at: expires_at.into(),
        })
    }
}

/// How one of your accounts takes part in routing (section 13.4). A field left out stays as
/// it is.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountRoutingUpdateInput {
    /// One of your accounts.
    pub account_id: AccountId,
    /// Its place in your order for its harness, 0 to 1000, lowest first.
    pub routing_order: Option<i32>,
    /// For an API key only: whether a run may move to it when a subscription account ranked
    /// before it is limited. It costs money, so it is off until you turn it on.
    pub allow_as_fallback: Option<bool>,
}

pub struct AccountRoutingUpdate;

impl Operation for AccountRoutingUpdate {
    type Input = AccountRoutingUpdateInput;
    type Output = Account;

    const DEF: OperationDef = OperationDef {
        name: "account.update_routing",
        summary: "Order an account and allow an API key fallback",
        description: "Sets one of your accounts' place in your order for its harness, and for \
            an API key whether a run may move to it when a subscription account ranked before it \
            reaches its limit. A run uses the first account in your order that is signed in on \
            its worker and not limited; when a limit ends an attempt, the run continues on the \
            next one, or waits for the reset when there is none. Only the account's owner can \
            change it.",
        http: HttpBinding::post("/v1/accounts/routing"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"account_id": "acct_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "routing_order": 1}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = own_account(cx, input.account_id).await?;
        if input
            .routing_order
            .is_some_and(|order| !(0..=1000).contains(&order))
        {
            return Err(Error::invalid_input("routing_order must be 0 to 1000"));
        }
        if input.allow_as_fallback.is_some() && row.kind != AccountKind::ApiKey.as_str() {
            return Err(Error::invalid_input(
                "allow_as_fallback is for API key accounts: a subscription is never a fallback",
            ));
        }
        let row = cx
            .tenant()
            .set_account_routing(row.id, input.routing_order, input.allow_as_fallback)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("there is no such account"))?;
        let account = view(cx, row).await?;
        account.changed(cx, ChangeKind::Updated)?;
        Ok(account)
    }
}

/// Whether you route runs between the subscription accounts of one provider (D31).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ProviderRouting {
    /// The harness.
    pub harness: Harness,
    /// The provider.
    pub provider: String,
    /// On: when one of the provider's subscription accounts reaches its limit, a run may move
    /// to your next subscription account of the same provider. Off (the default): it moves
    /// only to an API key you allow as a fallback, or waits for the reset.
    pub same_provider_routing: bool,
    /// When you last changed it.
    pub changed_at: Timestamp,
    /// When you turn it on: the provider's notice again, since routing work across one
    /// provider's subscription accounts is behaviour its terms may prohibit. Null otherwise.
    pub notice: Option<Notice>,
}

impl ProviderRouting {
    fn from_row(row: RoutingRuleRow, notice: Option<Notice>) -> Result<Self> {
        Ok(Self {
            harness: row.harness.parse().map_err(internal)?,
            provider: row.provider,
            same_provider_routing: row.same_provider_routing,
            changed_at: row.changed_at.into(),
            notice,
        })
    }
}

/// The provider whose same-provider routing to set.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountProviderRoutingInput {
    /// The harness.
    pub harness: Harness,
    /// The provider. Leave it out for claude_code (anthropic) and codex (openai); required for
    /// oh_my_pi.
    pub provider: Option<String>,
    /// Whether runs may move between your subscription accounts of this provider.
    pub same_provider_routing: bool,
}

pub struct AccountProviderRouting;

impl Operation for AccountProviderRouting {
    type Input = AccountProviderRoutingInput;
    type Output = ProviderRouting;

    const DEF: OperationDef = OperationDef {
        name: "account.set_provider_routing",
        summary: "Route between one provider's subscription accounts",
        description: "Turns on or off, for one harness and provider, whether a run whose \
            subscription account reaches its limit may move to your next subscription account \
            of the same provider. It is off until you turn it on: routing work across several \
            subscription accounts of one provider to get past one account's limits is behaviour \
            providers' terms may prohibit. Turning it on returns the provider's notice again and \
            is recorded in the audit log. Moving to an API key is never restricted by it. Only \
            for your own accounts.",
        http: HttpBinding::post("/v1/accounts/provider-routing"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"harness": "claude_code", "same_provider_routing": false}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let member = caller(cx);
        let row = cx
            .tenant()
            .set_routing_rule(
                member.uuid(),
                input.harness.as_str(),
                &provider,
                input.same_provider_routing,
            )
            .await
            .map_err(internal)?;
        let notice = input
            .same_provider_routing
            .then(|| accounts::notice(input.harness, &provider));
        let routing = ProviderRouting::from_row(row, notice)?;
        let change = Change::new(
            "account_routing_rule",
            member.uuid(),
            ChangeKind::Updated,
            format!(
                "account.same_provider_routing {} for {} {}",
                if routing.same_provider_routing {
                    "on"
                } else {
                    "off"
                },
                routing.harness,
                routing.provider,
            ),
            &routing,
        )?
        .for_member(member);
        cx.changed(change);
        Ok(routing)
    }
}

/// The account to remove.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountDeleteInput {
    /// One of your accounts.
    pub account_id: AccountId,
}

pub struct AccountDelete;

impl Operation for AccountDelete {
    type Input = AccountDeleteInput;
    type Output = Account;

    const DEF: OperationDef = OperationDef {
        name: "account.delete",
        summary: "Remove a harness account",
        description: "Removes one of your accounts: no new run uses it, and an API key \
            account's key is deleted with it. Returns what was removed, without any credential. \
            Only the account's owner can remove it.",
        http: HttpBinding::post("/v1/accounts/delete"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"account_id": "acct_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = own_account(cx, input.account_id).await?;
        let account = view(cx, row).await?;
        cx.tenant()
            .delete_account(account.id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("there is no such account"))?;
        account.changed(cx, ChangeKind::Deleted)?;
        Ok(account)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_names_its_organization_and_hashes_whole() {
        let org = gremlet_core::id::OrganizationId::new();
        let ticket = sign_in_ticket(org, "c2VjcmV0");
        let (named, hash) = parse_sign_in_ticket(&ticket).expect("parses");
        assert_eq!(named, org);
        let edited = ticket.replacen("gst_", "gst_0", 1);
        assert!(parse_sign_in_ticket(&edited).is_none_or(|(_, other)| other != hash));
    }
}
