//! Harness logins and keys (D67, AGT-4, AGT-17, D28, D33, D42; architecture section 10.4):
//! which provider each harness signs in to and is the official client of, the provider notices
//! acknowledged before a worker's login is signed in or used, the credentials a run may use on
//! each worker, and the limits observed on logins (section 13.3).

use std::collections::BTreeMap;
use std::time::SystemTime;

use gremlet_core::id::{AccountId, OrganizationKeyId, WorkerId};
use gremlet_core::model::{
    Harness, NoticeKind, PresenceState, RunBlockedReason, UnofficialClientLogins,
};
use gremlet_core::worker::{AccountReport, Presence, StoreError, WorkerCredential};
use gremlet_core::{Error, Result};
use gremlet_db::{AccountLimitRow, LoginRow, NewAccountLimit, Tenant};
use schemars::JsonSchema;
use serde::Serialize;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::ops::login_changes;
use crate::platform::{Platform, internal};

/// The provider a harness signs in to when none is named, and whether it is the harness's
/// only one. oh-my-pi signs in to many and has no default.
pub(crate) fn home_provider(harness: Harness) -> Option<&'static str> {
    harness.login_provider()
}

/// The provider a login or key of this harness uses: the one named, or the harness's own.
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
                "{harness} needs a provider: name the provider it signs in to, such as \
                 anthropic or openai-codex"
            )));
        }
    };
    if !provider_name(provider) {
        return Err(Error::invalid_input(
            "provider must be 1 to 40 lowercase letters, digits, and hyphens, starting with a letter",
        ));
    }
    Ok(provider.to_owned())
}

/// Whether `provider` is a provider's name: 1 to 40 lowercase letters, digits, and hyphens,
/// starting with a letter.
pub fn provider_name(provider: &str) -> bool {
    (1..=40).contains(&provider.len())
        && provider
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase())
        && provider
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether the harness is the provider's official client. Claude Code is Anthropic's and
/// Codex CLI is OpenAI's; oh-my-pi is no provider's (section 3.11).
pub(crate) fn official(harness: Harness, provider: &str) -> bool {
    home_provider(harness) == Some(provider)
}

/// A notice acknowledged before a worker's login is signed in or used (D28, D33, D67).
/// Notices ship with Gremlet, one per harness and provider, in the harness's own names of its
/// login providers (oh-my-pi's openai-codex, google-gemini-cli, ...); a material change raises
/// the version and asks again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Notice {
    /// terms: the provider's terms for its own client. risk: the harness is not the
    /// provider's official client and the provider may restrict or ban the account.
    pub kind: NoticeKind,
    /// The notice's version, which worker_login.acknowledge names.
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

const API_KEY_ALTERNATIVE: &str = "An API key carries none of this risk.";

/// What a login on a shared worker adds to its notice (D67).
const SHARED_WORKER: &str = "This is a shared worker: the teams of every member whose runs it \
     takes will use this login. The provider treats a subscription as one person's. An API key \
     is recommended for shared workers.";

/// The current notice for a login of this harness and provider, on a shared worker or on a
/// member's personal one.
pub(crate) fn notice(harness: Harness, provider: &str, shared: bool) -> Notice {
    let mut notice = base_notice(harness, provider);
    if shared {
        notice.text = format!("{} {SHARED_WORKER}", notice.text);
    }
    notice
}

fn base_notice(harness: Harness, provider: &str) -> Notice {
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
        (Harness::OhMyPi, "google-gemini-cli" | "google-antigravity") => risk(
            "oh-my-pi is not Google's official client. Google's terms for Gemini CLI and \
             Antigravity logins prohibit access through third-party software. Google may \
             restrict or ban the account, and that affects every use of it, not only Gremlet."
                .to_owned(),
        ),
        (Harness::OhMyPi, "openai-codex") => risk(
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

/// Why a login cannot be used now, or None when it can (section 10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    /// Nobody has acknowledged the login's current notice.
    NeedsAcknowledgement,
    /// A login through an unofficial client, in an organization that forbids those.
    UnofficialClientForbidden,
}

/// Whether a login is blocked, given the latest notice version acknowledged for it and the
/// organization's setting.
pub(crate) fn blocked(
    login: &LoginRow,
    acknowledged: Option<i32>,
    setting: UnofficialClientLogins,
) -> Result<Option<Blocked>> {
    let harness: Harness = login.harness.parse().map_err(internal)?;
    if setting == UnofficialClientLogins::Forbidden && !official(harness, &login.provider) {
        return Ok(Some(Blocked::UnofficialClientForbidden));
    }
    if acknowledged != Some(base_notice(harness, &login.provider).version) {
        return Ok(Some(Blocked::NeedsAcknowledgement));
    }
    Ok(None)
}

/// The latest notice version acknowledged for each login.
pub(crate) async fn acknowledged_versions(
    tenant: &mut Tenant,
    ids: &[Uuid],
) -> Result<BTreeMap<Uuid, i32>> {
    let mut versions: BTreeMap<Uuid, i32> = BTreeMap::new();
    for ack in tenant
        .account_acknowledgements(ids)
        .await
        .map_err(internal)?
    {
        let latest = versions.entry(ack.account_id).or_insert(ack.notice_version);
        *latest = (*latest).max(ack.notice_version);
    }
    Ok(versions)
}

/// Until when each login is known to be exhausted: the latest `limited_until` of its windows.
pub(crate) fn limited_until(limits: &[AccountLimitRow]) -> BTreeMap<Uuid, OffsetDateTime> {
    let mut out: BTreeMap<Uuid, OffsetDateTime> = BTreeMap::new();
    for row in limits {
        if let Some(until) = row.limited_until {
            let latest = out.entry(row.account_id).or_insert(until);
            *latest = (*latest).max(until);
        }
    }
    out
}

/// A worker's login a run may use: signed in, acknowledged, and allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginCandidate {
    pub account_id: AccountId,
    pub provider: String,
    pub limited_until: Option<OffsetDateTime>,
}

impl LoginCandidate {
    /// Whether the login is inside a limit window at `now`.
    pub fn limited_at(&self, now: OffsetDateTime) -> bool {
        self.limited_until.is_some_and(|until| until > now)
    }
}

impl Credentials {
    /// The first provider of the team's models that is not `login`'s, if any.
    pub fn mismatch(&self, login: &LoginCandidate) -> Option<&str> {
        self.model_providers
            .iter()
            .map(String::as_str)
            .find(|provider| *provider != login.provider)
    }
}

/// The organization's key for a harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCandidate {
    pub key_id: OrganizationKeyId,
    pub provider: String,
}

/// What a run of one harness may pay with: each worker's usable login, and the
/// organization's key for workers without one (D67).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    pub logins: BTreeMap<WorkerId, LoginCandidate>,
    /// The providers of the models the team names (its lead's and its agents'), for an
    /// oh-my-pi run: a worker's login serves the run only when every one is the login's
    /// provider (D28 with D67). Empty for the other harnesses, whose logins have one provider.
    pub model_providers: Vec<String>,
    /// The organization's key for the provider of the lead's model.
    pub key: Option<KeyCandidate>,
    /// Why no key serves the run, when the cause is the provider rather than a missing key:
    /// `provider_key_missing` or `provider_login_only`.
    pub key_missing: Option<RunBlockedReason>,
    /// Until when the organization's key for the harness is at its limit (AGT-10): a run that
    /// would pay with it waits for the reset instead of charging the same key again.
    pub key_limited_until: Option<OffsetDateTime>,
}

impl Credentials {
    /// Whether the organization's key is inside a limit window at `now`.
    pub fn key_limited_at(&self, now: OffsetDateTime) -> bool {
        self.key.is_some() && self.key_limited_until.is_some_and(|until| until > now)
    }
}

/// The provider in a model written `provider/id`, as oh-my-pi takes it.
pub fn model_provider(model: &str) -> Option<&str> {
    model
        .split_once('/')
        .map(|(provider, _)| provider)
        .filter(|provider| !provider.is_empty())
}

/// The organization's key a run of `harness` uses, among `keys` (the harness's), for the
/// provider of the lead's model (section 10.4). Claude Code and Codex use their own provider's
/// one key. An oh-my-pi run uses the key of its model's provider; a model that names no
/// provider uses the only key, and with several the cause is `provider_key_missing`. A
/// provider no key can serve, such as openai-codex, is `provider_login_only`.
pub fn key_for(
    harness: Harness,
    lead_model: Option<&str>,
    keys: Vec<KeyCandidate>,
) -> (Option<KeyCandidate>, Option<RunBlockedReason>) {
    let provider = home_provider(harness).or_else(|| lead_model.and_then(model_provider));
    match provider {
        None if keys.len() > 1 => (None, Some(RunBlockedReason::ProviderKeyMissing)),
        None => (keys.into_iter().next(), None),
        Some(provider) if !harness.key_providers().contains(&provider) => {
            (None, Some(RunBlockedReason::ProviderLoginOnly))
        }
        Some(provider) => match keys.into_iter().find(|key| key.provider == provider) {
            Some(key) => (Some(key), None),
            None if harness == Harness::OhMyPi => {
                (None, Some(RunBlockedReason::ProviderKeyMissing))
            }
            None => (None, None),
        },
    }
}

/// The credential an attempt uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// The worker's own login for the harness.
    Login(LoginCandidate),
    /// The organization's key for the harness.
    OrganizationKey(KeyCandidate),
}

/// The credentials for a run of `team`, whose harness is `harness`, on `workers`: the chosen
/// login of each worker only where it is signed in, with the current notice acknowledged, and
/// not through an unofficial client the organization forbids; the providers of the team's
/// models a login must match; and the key for the provider of the lead's model.
pub async fn credentials(
    tenant: &mut Tenant,
    harness: Harness,
    team: Uuid,
    workers: &[WorkerId],
    override_model: Option<&str>,
) -> Result<Credentials> {
    let team_lead = tenant
        .lead_models(&[team])
        .await
        .map_err(internal)?
        .into_iter()
        .find_map(|(_, model)| model);
    let lead_model = override_model.map(str::to_owned).or(team_lead);
    let mut models = tenant.team_models(team).await.map_err(internal)?;
    if let Some(model) = override_model {
        models.push(model.to_owned());
    }
    credentials_for(tenant, harness, lead_model.as_deref(), &models, workers).await
}

/// The credentials of `credentials` for a team that does not exist yet, from its lead's model and
/// the models of all its agents.
pub(crate) async fn credentials_for(
    tenant: &mut Tenant,
    harness: Harness,
    lead_model: Option<&str>,
    models: &[String],
    workers: &[WorkerId],
) -> Result<Credentials> {
    let ids: Vec<Uuid> = workers.iter().map(|w| w.uuid()).collect();
    let logins = tenant
        .harness_logins(harness.as_str(), &ids)
        .await
        .map_err(internal)?;
    let login_ids: Vec<Uuid> = logins.iter().map(|l| l.id).collect();
    let setting = unofficial_client_logins(tenant).await?;
    let acknowledged = acknowledged_versions(tenant, &login_ids).await?;
    let limited = limited_until(&tenant.account_limits(&login_ids).await.map_err(internal)?);
    let mut out = Credentials::default();
    for login in logins {
        if !login.chosen
            || login.state != PresenceState::SignedIn.as_str()
            || blocked(&login, acknowledged.get(&login.id).copied(), setting)?.is_some()
        {
            continue;
        }
        out.logins.insert(
            WorkerId::from_uuid(login.worker_id),
            LoginCandidate {
                account_id: AccountId::from_uuid(login.id),
                limited_until: limited.get(&login.id).copied(),
                provider: login.provider,
            },
        );
    }
    if harness.login_provider().is_none() {
        out.model_providers = providers_of(models);
    }
    let keys = tenant
        .harness_keys_for(harness.as_str())
        .await
        .map_err(internal)?;
    let limits: BTreeMap<OrganizationKeyId, Option<OffsetDateTime>> = keys
        .iter()
        .map(|key| (OrganizationKeyId::from_uuid(key.id), key.limited_until))
        .collect();
    let keys: Vec<KeyCandidate> = keys
        .into_iter()
        .map(|key| KeyCandidate {
            key_id: OrganizationKeyId::from_uuid(key.id),
            provider: key.provider,
        })
        .collect();
    (out.key, out.key_missing) = key_for(harness, lead_model, keys);
    out.key_limited_until = out.key.as_ref().and_then(|key| limits[&key.key_id]);
    Ok(out)
}

/// The providers the models of `team`'s agents name, each once, in order.
pub(crate) async fn model_providers(tenant: &mut Tenant, team: Uuid) -> Result<Vec<String>> {
    Ok(providers_of(
        &tenant.team_models(team).await.map_err(internal)?,
    ))
}

/// The providers `models` name, each once, in order.
fn providers_of(models: &[String]) -> Vec<String> {
    let mut providers: Vec<String> = models
        .iter()
        .filter_map(|model| model_provider(model))
        .map(str::to_owned)
        .collect();
    providers.sort();
    providers.dedup();
    providers
}

impl Platform {
    /// Records the harness logins a worker reports on a connection, as the worker store does,
    /// and shows that worker's logins in the change feed, where every member sees them.
    pub async fn report_accounts(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        accounts: Vec<AccountReport>,
        now: SystemTime,
    ) -> std::result::Result<Presence, StoreError> {
        let backend = |error: Error| StoreError::Backend(error.to_string());
        let presence = self
            .worker_store()
            .set_accounts(worker, connection_id, accounts, now)
            .await?;
        if presence == Presence::Current {
            let mut work = self
                .work(worker.organization_id.uuid())
                .await
                .map_err(backend)?;
            work.changes = login_changes(&mut work.tenant, worker.worker_id.uuid())
                .await
                .map_err(backend)?;
            self.commit(work).await.map_err(backend)?;
        }
        Ok(presence)
    }
}

/// The window a limit error that ends a turn is kept under: it names no window of its own.
pub const TURN_WINDOW: &str = "turn";
/// How long a login counts as limited after a limit error that names no reset: from 30
/// seconds, doubling while the errors follow one another, up to 30 minutes (RUN-16).
const FIRST_BACKOFF: Duration = Duration::seconds(30);
const MAX_BACKOFF: Duration = Duration::minutes(30);

/// Marks the organization's key for `harness` limited after a limit error ended a turn that
/// paid with it (AGT-10, section 10.4): until the reset the provider reported, or by the same
/// backoff a login gets when it named none. Returns when the limit lifts.
pub async fn record_key_limit_error(
    tenant: &mut Tenant,
    harness: Harness,
    resets_at: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> Result<OffsetDateTime> {
    let limited_until = match resets_at.filter(|at| *at > now) {
        Some(at) => at,
        None => {
            let previous = tenant
                .harness_keys_for(harness.as_str())
                .await
                .map_err(internal)?
                .into_iter()
                .find_map(|key| key.limited_until);
            let span = previous
                .and_then(|until| (until + MAX_BACKOFF >= now).then(|| (until - now) * 2))
                .map_or(FIRST_BACKOFF, |span: Duration| {
                    span.clamp(FIRST_BACKOFF, MAX_BACKOFF)
                });
            now + span
        }
    };
    tenant
        .record_harness_key_limit(harness.as_str(), resets_at, limited_until, now)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("the organization has no key for this harness"))?;
    Ok(limited_until)
}

/// Marks a login limited after a limit error ended a turn on it (section 13.3): until the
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
            provider_for(Harness::OhMyPi, Some("openai-codex")).unwrap(),
            "openai-codex"
        );
        assert!(provider_for(Harness::OhMyPi, Some("Google")).is_err());
    }

    #[test]
    fn only_oh_my_pi_logins_carry_a_risk_notice_naming_the_provider() {
        assert!(official(Harness::ClaudeCode, "anthropic"));
        assert!(official(Harness::Codex, "openai"));
        assert!(!official(Harness::OhMyPi, "anthropic"));
        assert_eq!(
            notice(Harness::ClaudeCode, "anthropic", false).kind,
            NoticeKind::Terms
        );
        for provider in [
            "anthropic",
            "google-gemini-cli",
            "google-antigravity",
            "openai-codex",
            "xai-oauth",
        ] {
            let notice = notice(Harness::OhMyPi, provider, false);
            assert_eq!(notice.kind, NoticeKind::Risk);
            assert_eq!(notice.confirmation.as_deref(), Some(provider));
            assert!(notice.text.contains("may restrict or ban the account"));
            assert!(notice.text.ends_with(API_KEY_ALTERNATIVE));
        }
    }

    #[test]
    fn a_login_on_a_shared_worker_says_that_every_members_teams_use_it() {
        for (harness, provider) in [
            (Harness::ClaudeCode, "anthropic"),
            (Harness::OhMyPi, "google-gemini-cli"),
        ] {
            let personal = notice(harness, provider, false);
            let shared = notice(harness, provider, true);
            assert_eq!(shared.version, personal.version);
            assert!(!personal.text.contains(SHARED_WORKER));
            assert_eq!(shared.text, format!("{} {SHARED_WORKER}", personal.text));
        }
    }
}
