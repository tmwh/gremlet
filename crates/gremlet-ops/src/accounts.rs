//! Harness accounts (AGT-4, AGT-17, D28, D30, D33, D42; architecture section 10.4): which
//! provider each harness signs in to and is the official client of, the provider notices a
//! member acknowledges before a subscription account is used, and the accounts a run of a
//! member may use, by worker, for placement.

use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

use gremlet_core::id::{AccountId, MemberId, WorkerId};
use gremlet_core::model::{
    AccountKind, Harness, NoticeKind, PresenceState, UnofficialClientLogins,
};
use gremlet_core::worker::{AccountReport, Presence, StoreError, WorkerCredential};
use gremlet_core::{Error, Result};
use gremlet_db::{AccountRow, Tenant};
use schemars::JsonSchema;
use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::ops::presence_changes;
use crate::platform::{Platform, internal};

/// The provider a harness signs in to when the member does not name one, and whether it
/// is the harness's only one. oh-my-pi signs in to many and has no default.
fn home_provider(harness: Harness) -> Option<&'static str> {
    match harness {
        Harness::ClaudeCode => Some("anthropic"),
        Harness::Codex => Some("openai"),
        Harness::OhMyPi => None,
    }
}

/// The provider an account of this harness uses: the one named, or the harness's own.
/// Claude Code works only with Anthropic and Codex CLI only with OpenAI.
pub(crate) fn provider_for(harness: Harness, provider: Option<&str>) -> Result<String> {
    let provider = match (home_provider(harness), provider) {
        (Some(own), None) => own,
        (Some(own), Some(named)) if named == own => own,
        (Some(own), Some(_)) => {
            return Err(Error::invalid_input(format!(
                "{harness} signs in only to {own}"
            )));
        }
        (None, Some(named)) => named,
        (None, None) => {
            return Err(Error::invalid_input(format!(
                "name the provider this {harness} account signs in to, such as anthropic"
            )));
        }
    };
    let valid = (1..=40).contains(&provider.len())
        && provider
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase())
        && provider
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !valid {
        return Err(Error::invalid_input(
            "provider must be 1 to 40 lowercase letters, digits, and hyphens, starting with a letter",
        ));
    }
    Ok(provider.to_owned())
}

/// Whether the harness is the provider's official client. Claude Code is Anthropic's and
/// Codex CLI is OpenAI's; oh-my-pi is no provider's (section 3.11).
pub(crate) fn official(harness: Harness, provider: &str) -> bool {
    home_provider(harness) == Some(provider)
}

/// A notice a member reads and acknowledges before a subscription account is signed in or
/// used (D28, D33). Notices ship with Gremlet, one per harness and provider; a material
/// change raises the version and asks the member again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Notice {
    /// terms: the provider's terms for its own client. risk: the harness is not the
    /// provider's official client and the provider may restrict or ban the account.
    pub kind: NoticeKind,
    /// The notice's version, which account.acknowledge names.
    pub version: i32,
    /// The text to show, in full.
    pub text: String,
    /// For a risk notice, what the member types to confirm: the provider's name. Null for
    /// terms, which a plain acknowledgement accepts.
    pub confirmation: Option<String>,
}

impl Notice {
    /// The SHA-256 of the exact text, recorded with the acknowledgement.
    pub(crate) fn text_hash(&self) -> [u8; 32] {
        Sha256::digest(self.text.as_bytes()).into()
    }
}

const API_KEY_ALTERNATIVE: &str =
    "An API key for the same provider works on the same team and carries none of this risk.";

/// The current notice for a subscription account of this harness and provider.
pub(crate) fn notice(harness: Harness, provider: &str) -> Notice {
    let terms = |text: &str| Notice {
        kind: NoticeKind::Terms,
        version: 1,
        text: text.to_owned(),
        confirmation: None,
    };
    let risk = |text: String| Notice {
        kind: NoticeKind::Risk,
        version: 1,
        text: format!("{text} {API_KEY_ALTERNATIVE}"),
        confirmation: Some(provider.to_owned()),
    };
    match (harness, provider) {
        (Harness::ClaudeCode, _) => terms(
            "You sign in yourself, with your own Claude subscription, into the unmodified Claude \
             Code program on this worker. Gremlet never sees, stores, or relays your login. \
             Anthropic's terms permit this (https://code.claude.com/docs/en/legal-and-compliance) \
             and state that plan limits assume ordinary, individual usage \
             (https://www.anthropic.com/legal/consumer-terms). Whether a team of agents running \
             unattended is ordinary, individual usage is your judgement. For heavy unattended \
             use, an Anthropic API key is recommended.",
        ),
        (Harness::Codex, _) => terms(
            "You sign in yourself, with your own ChatGPT plan, into Codex CLI on this worker. \
             Gremlet never sees, stores, or relays your login. OpenAI describes running Codex as \
             your own account as an advanced workflow for trusted private automation \
             (https://developers.openai.com/codex/auth) and points automation to API keys. For \
             heavy unattended use, an OpenAI API key is recommended.",
        ),
        (Harness::OhMyPi, "anthropic") => risk(
            "oh-my-pi is not Anthropic's official client. With a Claude subscription it \
             identifies itself to Anthropic as Claude Code, which Anthropic prohibits and has \
             enforced against. Anthropic may restrict or ban the account, and that affects \
             every use of it, not only Gremlet."
                .to_owned(),
        ),
        (Harness::OhMyPi, "google") => risk(
            "oh-my-pi is not Google's official client. Google's terms for Gemini CLI and \
             Antigravity logins prohibit access through third-party software. Google may \
             restrict or ban the account, and that affects every use of it, not only Gremlet."
                .to_owned(),
        ),
        (Harness::OhMyPi, "openai") => risk(
            "oh-my-pi is not OpenAI's official client. It signs in with Codex CLI's client \
             identifier, not through OpenAI's program for open-source tools. OpenAI may \
             restrict or ban the account, and that affects every use of it, not only Gremlet."
                .to_owned(),
        ),
        (Harness::OhMyPi, other) => risk(format!(
            "oh-my-pi is not {other}'s official client, and {other} may restrict or ban the \
             account, which affects every use of it, not only Gremlet. Gremlet has not reviewed \
             {other}'s terms."
        )),
    }
}

/// The organization's setting for subscription logins through unofficial clients.
pub(crate) async fn unofficial_client_logins(
    tenant: &mut Tenant,
) -> Result<UnofficialClientLogins> {
    match tenant.unofficial_client_logins().await.map_err(internal)? {
        None => Ok(UnofficialClientLogins::Allowed),
        Some(value) => value.parse().map_err(internal),
    }
}

/// Why an account cannot be used now, or None when it can (section 10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    /// A subscription account whose owner has not acknowledged the current notice.
    NeedsAcknowledgement,
    /// A subscription through an unofficial client, in an organization that forbids those.
    UnofficialClientForbidden,
}

/// Whether an account is blocked, given its latest acknowledged notice version and the
/// organization's setting.
pub(crate) fn blocked(
    account: &AccountRow,
    acknowledged: Option<i32>,
    setting: UnofficialClientLogins,
) -> Result<Option<Blocked>> {
    if account.kind != AccountKind::Subscription.as_str() {
        return Ok(None);
    }
    let harness: Harness = account.harness.parse().map_err(internal)?;
    if setting == UnofficialClientLogins::Forbidden && !official(harness, &account.provider) {
        return Ok(Some(Blocked::UnofficialClientForbidden));
    }
    if acknowledged != Some(notice(harness, &account.provider).version) {
        return Ok(Some(Blocked::NeedsAcknowledgement));
    }
    Ok(None)
}

/// An account a run of its owner may use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountCandidate {
    pub account_id: AccountId,
    pub kind: AccountKind,
    pub provider: String,
    /// The workers where a subscription account is signed in. Empty for an API key, which
    /// works on any worker.
    pub signed_in_on: BTreeSet<WorkerId>,
}

impl AccountCandidate {
    /// Whether a run may use this account on the worker.
    pub fn usable_on(&self, worker: WorkerId) -> bool {
        self.kind == AccountKind::ApiKey || self.signed_in_on.contains(&worker)
    }
}

/// The accounts a run whose responsible member is `member` may use on a team of
/// `harness` (AGT-17, D30): only that member's own, never another member's; subscription
/// accounts only where they are signed in, with the current notice acknowledged, and not
/// through an unofficial client the organization forbids. Placement (WP-06) puts the run on
/// a worker where one of them is usable, or keeps it queued with the reason.
pub async fn candidates(
    tenant: &mut Tenant,
    member: MemberId,
    harness: Harness,
) -> Result<Vec<AccountCandidate>> {
    let accounts: Vec<AccountRow> = tenant
        .member_accounts(member.uuid())
        .await
        .map_err(internal)?
        .into_iter()
        .filter(|account| account.harness == harness.as_str())
        .collect();
    let ids: Vec<_> = accounts.iter().map(|a| a.id).collect();
    let setting = unofficial_client_logins(tenant).await?;
    let mut acknowledged = BTreeMap::new();
    for ack in tenant
        .account_acknowledgements(&ids)
        .await
        .map_err(internal)?
    {
        acknowledged
            .entry(ack.account_id)
            .or_insert(ack.notice_version);
    }
    let mut signed_in: BTreeMap<_, BTreeSet<WorkerId>> = BTreeMap::new();
    for row in tenant.account_presence(&ids).await.map_err(internal)? {
        if row.state == PresenceState::SignedIn.as_str() {
            signed_in
                .entry(row.account_id)
                .or_default()
                .insert(WorkerId::from_uuid(row.worker_id));
        }
    }
    let mut out = Vec::new();
    for account in accounts {
        if blocked(&account, acknowledged.get(&account.id).copied(), setting)?.is_some() {
            continue;
        }
        let kind: AccountKind = account.kind.parse().map_err(internal)?;
        let signed_in_on = match kind {
            AccountKind::ApiKey => BTreeSet::new(),
            AccountKind::Subscription => match signed_in.remove(&account.id) {
                Some(workers) => workers,
                None => continue,
            },
        };
        out.push(AccountCandidate {
            account_id: AccountId::from_uuid(account.id),
            kind,
            provider: account.provider,
            signed_in_on,
        });
    }
    Ok(out)
}

impl Platform {
    /// Records the account homes a worker reports on a connection, as the worker store does,
    /// and shows each account whose presence on the worker may have changed in its owner's
    /// change feed: those the worker reported before and those it reports now.
    pub async fn report_accounts(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        accounts: Vec<AccountReport>,
        now: SystemTime,
    ) -> std::result::Result<Presence, StoreError> {
        let backend = |error: Error| StoreError::Backend(error.to_string());
        let org = worker.organization_id.uuid();
        let mut tenant = self.tenant(org).await.map_err(backend)?;
        let mut ids: BTreeSet<Uuid> = tenant
            .accounts_present_on_worker(worker.worker_id.uuid())
            .await
            .map_err(|error| StoreError::Backend(error.to_string()))?
            .into_iter()
            .collect();
        tenant
            .commit()
            .await
            .map_err(|error| StoreError::Backend(error.to_string()))?;
        ids.extend(accounts.iter().map(|account| account.account_id.uuid()));
        let presence = self
            .worker_store()
            .set_accounts(worker, connection_id, accounts, now)
            .await?;
        if presence == Presence::Current {
            let mut work = self.work(org).await.map_err(backend)?;
            work.changes = presence_changes(&mut work.tenant, ids)
                .await
                .map_err(backend)?;
            self.commit(work).await.map_err(backend)?;
        }
        Ok(presence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_harness_signs_in_to_its_own_provider_or_to_a_named_one() {
        assert_eq!(
            provider_for(Harness::ClaudeCode, None).unwrap(),
            "anthropic"
        );
        assert_eq!(
            provider_for(Harness::Codex, Some("openai")).unwrap(),
            "openai"
        );
        assert!(provider_for(Harness::ClaudeCode, Some("openai")).is_err());
        assert!(provider_for(Harness::OhMyPi, None).is_err());
        assert_eq!(
            provider_for(Harness::OhMyPi, Some("google")).unwrap(),
            "google"
        );
        assert!(provider_for(Harness::OhMyPi, Some("Google")).is_err());
    }

    #[test]
    fn only_oh_my_pi_logins_carry_a_risk_notice_naming_the_provider() {
        assert!(official(Harness::ClaudeCode, "anthropic"));
        assert!(official(Harness::Codex, "openai"));
        assert!(!official(Harness::OhMyPi, "anthropic"));
        assert_eq!(
            notice(Harness::ClaudeCode, "anthropic").kind,
            NoticeKind::Terms
        );
        for provider in ["anthropic", "google", "openai", "example"] {
            let notice = notice(Harness::OhMyPi, provider);
            assert_eq!(notice.kind, NoticeKind::Risk);
            assert_eq!(notice.confirmation.as_deref(), Some(provider));
            assert!(notice.text.contains("may restrict or ban the account"));
            assert!(notice.text.ends_with(API_KEY_ALTERNATIVE));
        }
    }
}
