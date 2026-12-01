//! Harness accounts (AGT-4, AGT-17, D28, D30, D33, D42; architecture section 10.4): which
//! provider each harness signs in to and is the official client of, the provider notices a
//! member acknowledges before a subscription account is used, the accounts a run of a
//! member may use, by worker, for placement, and the limits observed on them and the routing
//! between them (sections 13.3 and 13.4, AGT-10, D31).

use std::collections::{BTreeMap, BTreeSet};

use gremlet_core::id::{AccountId, MemberId, WorkerId};
use gremlet_core::model::{
    AccountKind, Harness, NoticeKind, PresenceState, RunBlockedReason, UnofficialClientLogins,
};
use gremlet_core::{Error, Result};
use gremlet_db::{AccountLimitRow, AccountRow, NewAccountLimit, Tenant};
use schemars::JsonSchema;
use serde::Serialize;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

use crate::platform::internal;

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
    /// Until when the account is known to be exhausted: the latest `limited_until` of its
    /// limit windows.
    pub limited_until: Option<OffsetDateTime>,
    /// For an API key: whether it may take over from a limited subscription.
    pub allow_as_fallback: bool,
    /// Whether the member routes runs between this provider's subscription accounts (D31).
    pub same_provider_routing: bool,
}

impl AccountCandidate {
    /// Whether a run may use this account on the worker.
    pub fn usable_on(&self, worker: WorkerId) -> bool {
        self.kind == AccountKind::ApiKey || self.signed_in_on.contains(&worker)
    }

    /// Whether the account is inside a limit window at `now`.
    pub fn limited_at(&self, now: OffsetDateTime) -> bool {
        self.limited_until.is_some_and(|until| until > now)
    }
}

/// The account a run uses on a worker (section 13.4): the first of `candidates`, which are in
/// the member's order, that is signed in there and not limited. A limited subscription holds
/// back the provider's other subscription accounts, on every worker, unless the member turned
/// same-provider routing on for that provider (D31); and an API key ranked after a limited
/// subscription takes over only when the member allows it as a fallback. When none can be used,
/// the cause is `account_limited` if a limit is what stands in the way, else `account_missing`.
pub fn route(
    candidates: &[AccountCandidate],
    worker: WorkerId,
    now: OffsetDateTime,
) -> std::result::Result<&AccountCandidate, RunBlockedReason> {
    let subscription = |account: &AccountCandidate| account.kind == AccountKind::Subscription;
    let exhausted: BTreeSet<&str> = candidates
        .iter()
        .filter(|a| subscription(a) && !a.same_provider_routing && a.limited_at(now))
        .map(|a| a.provider.as_str())
        .collect();
    let mut held_by_limit = false;
    for (rank, account) in candidates.iter().enumerate() {
        if !account.usable_on(worker) {
            continue;
        }
        let held = account.limited_at(now)
            || if subscription(account) {
                !account.same_provider_routing && exhausted.contains(account.provider.as_str())
            } else {
                !account.allow_as_fallback
                    && candidates[..rank]
                        .iter()
                        .any(|a| subscription(a) && a.limited_at(now))
            };
        if !held {
            return Ok(account);
        }
        held_by_limit = true;
    }
    Err(if held_by_limit {
        RunBlockedReason::AccountLimited
    } else {
        RunBlockedReason::AccountMissing
    })
}

/// The window a limit error that ends a turn is kept under: it names no window of its own.
pub const TURN_WINDOW: &str = "turn";
/// How long an account counts as limited after a limit error that names no reset: from 30
/// seconds, doubling while the errors follow one another, up to 30 minutes (RUN-16).
const FIRST_BACKOFF: Duration = Duration::seconds(30);
const MAX_BACKOFF: Duration = Duration::minutes(30);

/// Marks an account limited after a limit error ended a turn on it (section 13.3): until the
/// reset the provider reported, or by the backoff when it reported none or one already past.
/// Returns the stored observation.
pub async fn record_limit_error(
    tenant: &mut Tenant,
    account_id: AccountId,
    resets_at: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> Result<AccountLimitRow> {
    let limited_until = match resets_at.filter(|at| *at > now) {
        Some(at) => at,
        None => {
            let previous = tenant
                .account_limits(&[account_id.uuid()])
                .await
                .map_err(internal)?
                .into_iter()
                .find(|row| row.window == TURN_WINDOW && row.resets_at.is_none());
            let span = previous
                .and_then(|row| {
                    let until = row.limited_until?;
                    (until + MAX_BACKOFF >= now).then(|| (until - row.observed_at) * 2)
                })
                .map_or(FIRST_BACKOFF, |span: Duration| {
                    span.clamp(FIRST_BACKOFF, MAX_BACKOFF)
                });
            now + span
        }
    };
    tenant
        .record_account_limit(&NewAccountLimit {
            account_id: account_id.uuid(),
            window: TURN_WINDOW,
            used_fraction: Some(1.0),
            resets_at,
            limited_until: Some(limited_until),
            source: "limit_error",
        })
        .await
        .map_err(internal)
}

/// The accounts a run whose responsible member is `member` may use on a team of
/// `harness` (AGT-17, D30), in the member's order: only that member's own, never another
/// member's; subscription accounts only where they are signed in, with the current notice
/// acknowledged, and not through an unofficial client the organization forbids. Each carries
/// its limit and the member's rules, so that [`route`] picks the one a run uses on a worker.
/// Placement (WP-06) puts the run on a worker where one can be routed to, or keeps it queued
/// with the reason.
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
    let mut limited_until: BTreeMap<_, OffsetDateTime> = BTreeMap::new();
    for row in tenant.account_limits(&ids).await.map_err(internal)? {
        if let Some(until) = row.limited_until {
            let latest = limited_until.entry(row.account_id).or_insert(until);
            *latest = (*latest).max(until);
        }
    }
    let same_provider: BTreeSet<String> = tenant
        .routing_rules(member.uuid())
        .await
        .map_err(internal)?
        .into_iter()
        .filter(|rule| rule.harness == harness.as_str() && rule.same_provider_routing)
        .map(|rule| rule.provider)
        .collect();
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
            same_provider_routing: same_provider.contains(&account.provider),
            provider: account.provider,
            signed_in_on,
            limited_until: limited_until.get(&account.id).copied(),
            allow_as_fallback: account.allow_as_fallback,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(kind: AccountKind, provider: &str, on: &[WorkerId]) -> AccountCandidate {
        AccountCandidate {
            account_id: AccountId::new(),
            kind,
            provider: provider.to_owned(),
            signed_in_on: on.iter().copied().collect(),
            limited_until: None,
            allow_as_fallback: false,
            same_provider_routing: false,
        }
    }

    #[test]
    fn us_23_2_a_limited_subscription_holds_back_its_providers_other_subscriptions() {
        let (here, there) = (WorkerId::new(), WorkerId::new());
        let now = OffsetDateTime::now_utc();
        let mut first = account(AccountKind::Subscription, "openai", &[here]);
        let second = account(AccountKind::Subscription, "openai", &[here, there]);
        let other = account(AccountKind::Subscription, "anthropic", &[there]);
        let mut accounts = vec![first.clone(), second.clone(), other.clone()];
        assert_eq!(
            route(&accounts, here, now),
            Ok(&first),
            "the first in order"
        );
        assert_eq!(
            route(&accounts, there, now),
            Ok(&second),
            "the first present"
        );

        first.limited_until = Some(now + Duration::hours(1));
        accounts[0] = first.clone();
        assert_eq!(
            route(&accounts, here, now),
            Err(RunBlockedReason::AccountLimited),
            "routing between one provider's subscriptions is off by default"
        );
        assert_eq!(
            route(&accounts, there, now),
            Ok(&other),
            "not on another worker either, but another provider's account is fine"
        );
        assert_eq!(
            route(&accounts, here, now + Duration::hours(2)),
            Ok(&first),
            "the first account again once its limit lifts"
        );

        for account in &mut accounts {
            account.same_provider_routing = account.provider == "openai";
        }
        assert_eq!(
            route(&accounts, here, now).map(|a| a.account_id),
            Ok(second.account_id),
            "with same-provider routing on, the next subscription of the provider"
        );
    }

    #[test]
    fn us_23_1_an_api_key_takes_over_from_a_limited_subscription_only_when_allowed() {
        let worker = WorkerId::new();
        let now = OffsetDateTime::now_utc();
        let mut subscription = account(AccountKind::Subscription, "openai", &[worker]);
        let mut key = account(AccountKind::ApiKey, "openai", &[]);
        assert_eq!(
            route(&[subscription.clone(), key.clone()], worker, now),
            Ok(&subscription)
        );
        subscription.limited_until = Some(now + Duration::minutes(5));
        let accounts = [subscription.clone(), key.clone()];
        assert_eq!(
            route(&accounts, worker, now),
            Err(RunBlockedReason::AccountLimited)
        );
        assert_eq!(
            route(&accounts, WorkerId::new(), now),
            Err(RunBlockedReason::AccountLimited),
            "nor on a worker where the subscription is not signed in"
        );
        key.allow_as_fallback = true;
        let accounts = [subscription.clone(), key.clone()];
        assert_eq!(route(&accounts, worker, now), Ok(&key));
        assert_eq!(
            route(&[key.clone(), subscription], worker, now),
            Ok(&key),
            "a key the member ranks first is no fallback"
        );
        assert_eq!(
            route(&[], worker, now),
            Err(RunBlockedReason::AccountMissing)
        );
    }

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
