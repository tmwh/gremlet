use std::fmt::Display;
use std::sync::Arc;

use gremlet_core::id::{
    ApiTokenId, ApprovalId, MemberId, OAuthAuthorizationId, OrganizationId, SessionId, UserId,
};
use gremlet_core::model::{ClientKind, Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::WorkerStore;
use gremlet_core::{Error, Result};
use gremlet_db::{
    AcceptOutcome, Acceptance, Db, FirstAdministrator, Joiner, MasterKeyCheck, SessionRow,
    SetupOutcome, Sight, UserRow,
};
use gremlet_integrations::client_metadata::MetadataFetcher;
use gremlet_store::BlobStore;
use serde_json::Value;
use time::OffsetDateTime;
use tokio::sync::watch;
use uuid::Uuid;

use crate::auth::{
    self, AcceptInvitationInput, InvitationPreview, InvitationTokenInput, RateLimiter,
    SessionGrant, SessionInfo, SetupInput, SetupStatus, SignInInput, SignedIn,
};
use crate::blobs::BlobService;
use crate::credentials::{self, Audience, Caller, Grant, Throttle, TokenKind, TokenView};
use crate::feed::{self, FeedBatch, FeedStart};
use crate::github::{GitHubService, GitHubSettings};
use crate::guardrails;
use crate::isolation::Step;
use crate::keys::Keyring;
use crate::notifications::{PushService, PushSettings};
use crate::operation::{Effect, Operation};
use crate::ops::{ApprovalDecide, ApprovalGet};
use crate::registry::{Registry, Services};
use crate::runs::RunService;
use crate::sessions::SessionService;
use crate::terminals::TerminalSettings;
use crate::toolset::{self, WriteLimits};

/// Ends `tenant`'s transaction before the caller goes on: commits it when `result` is a value
/// and rolls it back when it is an error, so no early return leaves it open and holding its
/// locks. A failed commit becomes the caller's error through `failed`.
pub(crate) async fn ended<T, E>(
    tenant: gremlet_db::Tenant,
    result: std::result::Result<T, E>,
    failed: impl FnOnce(gremlet_db::Error) -> E,
) -> std::result::Result<T, E> {
    match result {
        Ok(value) => tenant.commit().await.map(|()| value).map_err(failed),
        Err(error) => {
            if let Err(rollback) = tenant.rollback().await {
                tracing::warn!(%rollback, "cannot roll back a transaction; its connection is dropped");
            }
            Err(error)
        }
    }
}

/// Logs an internal failure and turns it into an error that tells the caller nothing more.
fn unusable_invitation() -> Error {
    Error::not_found("this invitation link is unknown, used, revoked, or expired")
}

pub(crate) fn internal(error: impl Display + 'static) -> Error {
    if transient(&error) {
        tracing::warn!(%error, "a transaction ran into another one");
        return Error::transient(error.to_string()).logged();
    }
    tracing::error!(%error, "internal error");
    Error::internal(error.to_string()).logged()
}

/// Whether a deadlock or a serialization failure in the database is anywhere in this error's
/// chain of sources, so that a new transaction can get past it.
fn transient(error: &dyn std::any::Any) -> bool {
    let error: &(dyn std::error::Error + 'static) =
        if let Some(error) = error.downcast_ref::<gremlet_db::Error>() {
            error
        } else if let Some(error) = error.downcast_ref::<crate::keys::KeyringError>() {
            error
        } else if let Some(error) = error.downcast_ref::<crate::blobs::BlobServiceError>() {
            error
        } else {
            return false;
        };
    std::iter::successors(Some(error), |error| error.source()).any(|error| {
        error
            .downcast_ref::<gremlet_db::Error>()
            .and_then(gremlet_db::Error::as_database_error)
            .and_then(|error| error.code())
            .is_some_and(|code| code == "40P01" || code == "40001")
    })
}

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("cannot connect to Postgres: {0}")]
    Connect(#[source] gremlet_db::Error),
    #[error("cannot apply the database migrations: {0}")]
    Migrate(#[source] gremlet_db::MigrateError),
    #[error("cannot check the master key against the database: {0}")]
    CheckMasterKey(#[source] gremlet_db::Error),
    #[error(
        "the master key is not the one this database was set up with, so nothing encrypted          under it can be read; start the server with the original GREMLET_MASTER_KEY (restore          it from your backup) or point it at a new, empty database"
    )]
    WrongMasterKey,
}

/// What every role works with: the database and the operation registry.
pub struct Platform {
    db: Db,
    keys: Keyring,
    blobs: Option<BlobService>,
    runs: RunService,
    sessions: Option<SessionService>,
    registry: Registry,
    limits: WriteLimits,
    pub(crate) terminals: TerminalSettings,
    pub(crate) rule_reads: crate::repository_rules::RuleReads,
    github: Option<GitHubService>,
    push: PushService,
    drive_quota: Option<i64>,
    sign_in_failures: RateLimiter,
    bearer_failures: Throttle,
    /// Device sign-ins started, per address.
    pub(crate) device_starts: Throttle,
    /// Token requests refused for a bad code or token, per address.
    pub(crate) token_failures: Throttle,
    /// Requests that look up or use a password reset link, per address.
    pub(crate) password_reset_requests: Throttle,
    /// Invitation accepts refused for a link that is not valid, per address.
    invitation_failures: RateLimiter,
    pairing_lookups: std::sync::Arc<crate::ops::PairingLookups>,
    device_lookups: std::sync::Arc<Throttle>,
    /// Reads the metadata documents of MCP clients named by an address; None when no HTTP
    /// client could be built, and then such clients are refused.
    client_documents: Option<MetadataFetcher>,
    /// Client metadata documents that could not be used, per client id, kept for a minute.
    pub(crate) failed_documents: Throttle,
    /// Client metadata documents read, per requesting address.
    pub(crate) metadata_fetches: Throttle,
    changes: watch::Sender<u64>,
    pub(crate) failing: crate::isolation::Failing,
}

impl Platform {
    /// A platform whose secrets and objects are sealed under the keyring's master key.
    pub fn new(db: Db, registry: Registry, keys: Keyring) -> Self {
        let changes = watch::Sender::new(0);
        let push = PushService::new(db.clone(), keys.clone(), PushSettings::default());
        Self {
            runs: RunService::new(
                db.clone(),
                keys.clone(),
                toolset::catalogue(&registry),
                changes.clone(),
            ),
            db,
            keys,
            blobs: None,
            sessions: None,
            registry,
            limits: WriteLimits::default(),
            terminals: TerminalSettings::default(),
            rule_reads: crate::repository_rules::RuleReads::default(),
            github: None,
            push,
            drive_quota: None,
            sign_in_failures: RateLimiter::default(),
            bearer_failures: Throttle::bearer_failures(),
            device_starts: Throttle::new(
                10,
                std::time::Duration::from_secs(60),
                "too many sign-ins started from this address; try again in a minute",
            ),
            token_failures: Throttle::new(
                30,
                std::time::Duration::from_secs(60),
                "too many token requests with a code or token that is not valid; try again later",
            ),
            password_reset_requests: Throttle::new(
                10,
                std::time::Duration::from_secs(60),
                "too many password reset requests from this address; try again in a minute",
            ),
            invitation_failures: RateLimiter::default(),
            pairing_lookups: std::sync::Arc::default(),
            device_lookups: std::sync::Arc::new(crate::ops::device_lookups()),
            client_documents: MetadataFetcher::new(crate::authorization::METADATA_TIMEOUT, false)
                .ok(),
            failed_documents: Throttle::new(
                1,
                crate::authorization::FAILED_METADATA_LIFETIME,
                crate::authorization::UNREADABLE_DOCUMENT,
            ),
            metadata_fetches: Throttle::new(
                crate::authorization::METADATA_FETCHES_PER_MINUTE,
                std::time::Duration::from_secs(60),
                crate::authorization::UNREADABLE_DOCUMENT,
            ),
            changes,
            failing: crate::isolation::Failing::default(),
        }
    }

    /// Configure content storage for the platform roles.
    /// Worker downloads are authorized by the session layer (section 4.5).
    pub fn with_blob_store(mut self, objects: BlobStore) -> Self {
        let blobs = BlobService::new(self.db.clone(), objects, self.keys.clone());
        let sessions = SessionService::new(self.db.clone(), blobs);
        self.blobs = Some(sessions.blobs().clone());
        self.sessions = Some(sessions);
        self
    }

    /// Bound what a team may write through the toolset by `limits` instead of the defaults.
    pub fn with_write_limits(mut self, limits: WriteLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Serve the instance's GitHub App: its setup, installations, and the git broker
    /// (section 14.2).
    pub fn with_github(mut self, settings: GitHubSettings) -> Result<Self> {
        let github = GitHubService::new(settings, self.db.clone(), self.keys.clone())?;
        self.runs.set_github(github.clone());
        self.github = Some(github);
        Ok(self)
    }

    /// Read MCP clients' metadata documents from loopback addresses, and over plain http.
    /// Tests only: a test serves its documents on its own machine. Every other address inside
    /// the instance's network is still refused.
    #[cfg(feature = "testing")]
    pub fn with_loopback_client_documents(mut self) -> Self {
        self.client_documents =
            MetadataFetcher::new(crate::authorization::METADATA_TIMEOUT, true).ok();
        self
    }

    pub(crate) fn client_documents(&self) -> Option<&MetadataFetcher> {
        self.client_documents.as_ref()
    }

    /// The address the instance is reached at, when it is configured.
    pub fn public_url(&self) -> Option<&url::Url> {
        self.github.as_ref().and_then(GitHubService::public_url)
    }

    /// The instance's GitHub App, when the platform serves one.
    pub fn github(&self) -> Option<&GitHubService> {
        self.github.as_ref()
    }

    /// Push with `settings` instead of the defaults (section 12.3).
    pub fn with_push(mut self, settings: PushSettings) -> Self {
        self.push = PushService::new(self.db.clone(), self.keys.clone(), settings);
        self
    }

    /// The instance's web push.
    pub fn push(&self) -> &PushService {
        &self.push
    }

    /// Limit what every organization's Drives hold, in MiB over every version they keep. None
    /// sets no limit.
    pub fn with_drive_quota(mut self, mib: Option<u64>) -> Self {
        self.drive_quota =
            mib.map(|mib| i64::try_from(mib.saturating_mul(1024 * 1024)).unwrap_or(i64::MAX));
        self
    }

    /// The most bytes an organization's Drives may hold in every version they keep.
    /// What a team may write through the toolset, and a run's write-back with it.
    pub(crate) fn write_limits(&self) -> &WriteLimits {
        &self.limits
    }

    pub(crate) fn drive_quota(&self) -> Option<i64> {
        self.drive_quota
    }

    /// Limit workspace terminals by `settings` instead of the defaults.
    pub fn with_terminal_settings(mut self, settings: TerminalSettings) -> Self {
        self.terminals = settings;
        self
    }

    /// Runs: assignment, the outbox of commands to workers, and what workers report.
    pub fn runs(&self) -> &RunService {
        &self.runs
    }

    /// The content-addressed store, when configured.
    pub fn blobs(&self) -> Option<&BlobService> {
        self.blobs.as_ref()
    }

    /// Session manifests and workspace checkpoints, when content storage is configured.
    pub fn sessions(&self) -> Option<&SessionService> {
        self.sessions.as_ref()
    }

    pub async fn connect(
        database_url: &str,
        max_connections: u32,
        keys: Keyring,
    ) -> Result<Self, StartupError> {
        let db = Db::connect(database_url, max_connections)
            .await
            .map_err(StartupError::Connect)?;
        Ok(Self::new(db, Registry::standard(), keys))
    }

    pub async fn migrate(&self) -> Result<(), StartupError> {
        self.db.migrate().await.map_err(StartupError::Migrate)
    }

    /// Stops a server started with another master key than the database was set up
    /// with, before anything fails to decrypt. The first start records the key.
    pub async fn verify_master_key(&self) -> Result<MasterKeyCheck, StartupError> {
        match self
            .keys
            .check(&self.db)
            .await
            .map_err(StartupError::CheckMasterKey)?
        {
            MasterKeyCheck::Differs => Err(StartupError::WrongMasterKey),
            check => Ok(check),
        }
    }

    /// Adds a new version of an organization's data key and re-seals its secrets under
    /// it, in one transaction. Objects keep the version they were written with and keep
    /// opening. Returns the new version.
    pub async fn rotate_organization_key(&self, org_id: OrganizationId) -> Result<i32> {
        let mut tenant = self
            .db
            .begin_tenant(org_id.uuid())
            .await
            .map_err(internal)?;
        let keys = self
            .keys
            .add_version(&mut tenant)
            .await
            .map_err(|error| match error {
                crate::keys::KeyringError::Concurrent => {
                    Error::conflict("the key is being rotated by another request; try again")
                }
                error => internal(error),
            })?;
        let resealed = crate::secrets::reseal_all(&mut tenant, &keys).await?;
        tenant.commit().await.map_err(internal)?;
        let version = keys.current_version();
        tracing::info!(org_id = %org_id, version, resealed, "organization data key rotated");
        Ok(version)
    }

    pub async fn database_reachable(&self) -> bool {
        self.db.ping().await.is_ok()
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// What the gateway persists pairings, worker keys, and liveness in.
    pub fn worker_store(&self) -> Arc<dyn WorkerStore> {
        Arc::new(self.db.clone())
    }

    /// This instance's id, bound into every worker authentication signature.
    pub async fn instance_id(&self) -> Result<Uuid> {
        self.db.instance_id().await.map_err(internal)
    }

    /// Whether the instance still waits for its first administrator.
    pub async fn setup_status(&self) -> Result<SetupStatus> {
        let required = self.db.system().setup_required().await.map_err(internal)?;
        Ok(SetupStatus { required })
    }

    /// While no user exists, makes a new one-time setup code, replacing any earlier
    /// one, and returns it for the operator; `None` once setup is done (INS-2).
    pub async fn prepare_setup(&self) -> Result<Option<String>> {
        let system = self.db.system();
        if !system.setup_required().await.map_err(internal)? {
            return Ok(None);
        }
        let code = auth::new_setup_code();
        let stored = system
            .store_setup_code(&auth::setup_code_hash(&code))
            .await
            .map_err(internal)?;
        Ok(stored.then_some(code))
    }

    /// Creates the first administrator and their organization, and signs them in.
    pub async fn complete_setup(&self, input: SetupInput, address: &str) -> Result<SessionGrant> {
        auth::check_email(&input.email)?;
        auth::check_password_rules(&input.password)?;
        auth::check_setup_organization(&input.organization)?;
        auth::check_client_name(input.client_name.as_deref())?;
        let name = input.name.trim();
        if !(1..=200).contains(&name.chars().count()) {
            return Err(Error::invalid_input("name must be 1 to 200 characters"));
        }
        self.sign_in_failures
            .check(&format!("setup from {address}"), address)?;
        let password_hash = auth::hash_password(input.password).await?;
        let user_id = UserId::new();
        let outcome = self
            .db
            .system()
            .complete_setup(&FirstAdministrator {
                code_hash: &auth::setup_code_hash(&input.setup_code),
                user_id: user_id.uuid(),
                email: input.email.trim(),
                name,
                password_hash: &password_hash,
                org_id: OrganizationId::new().uuid(),
                org_slug: &input.organization.slug,
                org_name: input.organization.name.trim(),
                issue_prefix: &input.organization.issue_prefix,
                member_id: MemberId::new().uuid(),
            })
            .await
            .map_err(internal)?;
        match outcome {
            SetupOutcome::Done => {}
            SetupOutcome::AlreadyDone => {
                return Err(Error::conflict(
                    "this instance is already set up; sign in instead",
                ));
            }
            SetupOutcome::WrongCode => {
                self.sign_in_failures
                    .failed(&format!("setup from {address}"), address);
                return Err(Error::forbidden("the setup code is wrong"));
            }
        }
        tracing::info!(user_id = %user_id, "first-run setup created the first administrator");
        self.open_session(user_id, input.client, input.client_name.as_deref())
            .await
    }

    /// Signs a person in with their email and password. A wrong email and a wrong
    /// password fail the same way, in the same time.
    pub async fn sign_in(&self, input: SignInInput, address: &str) -> Result<SessionGrant> {
        auth::check_client_name(input.client_name.as_deref())?;
        let email = input.email.trim();
        self.sign_in_failures.check(email, address)?;
        let credentials = self.db.credentials(email).await.map_err(internal)?;
        let stored = credentials
            .as_ref()
            .filter(|credentials| !credentials.disabled)
            .and_then(|credentials| credentials.password_hash.clone());
        let user_id = credentials.as_ref().map(|credentials| credentials.user_id);
        let verified = auth::verify_password(stored, input.password).await;
        let Some(user_id) = user_id.filter(|_| verified) else {
            self.sign_in_failures.failed(email, address);
            return Err(Error::unauthenticated("the email or the password is wrong"));
        };
        self.sign_in_failures.succeeded(email);
        self.open_session(
            UserId::from_uuid(user_id),
            input.client,
            input.client_name.as_deref(),
        )
        .await
    }

    /// What an invitation link offers, while it can still be accepted (IAM-2). An unknown,
    /// used, revoked, and expired link answer the same.
    pub async fn invitation_preview(
        &self,
        input: InvitationTokenInput,
    ) -> Result<InvitationPreview> {
        let row = self
            .db
            .system()
            .invitation_by_token(&auth::token_hash(&input.token))
            .await
            .map_err(internal)?
            .ok_or_else(unusable_invitation)?;
        Ok(InvitationPreview {
            organization_name: row.organization_name,
            role: row.role.parse().map_err(internal)?,
            invited_by: row.invited_by_name,
            expires_at: row.expires_at.into(),
        })
    }

    /// Joins the invitation's organization with its role and signs the person in. A new
    /// email gets a new account; an email that already has one joins with that account only
    /// when the password is that account's, so an invitation never signs anyone in by an
    /// email alone. The link works once. A link bound to an email takes only that address,
    /// typed by the person, and answers another one as it answers an unknown link. Failures
    /// count against the link and the caller's address, apart from sign-in's, and a wrong
    /// password against the account as sign-in counts it.
    pub async fn accept_invitation(
        &self,
        input: AcceptInvitationInput,
        address: &str,
    ) -> Result<SessionGrant> {
        auth::check_client_name(input.client_name.as_deref())?;
        let email = input.email.trim();
        auth::check_email(email)?;
        let token_hash = auth::token_hash(&input.token);
        let link: String = token_hash
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.invitation_failures.check(&link, address)?;
        let system = self.db.system();
        let usable = system
            .invitation_by_token(&token_hash)
            .await
            .map_err(internal)?
            .is_some_and(|invitation| {
                invitation
                    .email
                    .as_deref()
                    .is_none_or(|bound| bound.eq_ignore_ascii_case(email))
            });
        if !usable {
            self.invitation_failures.failed(&link, address);
            return Err(unusable_invitation());
        }
        let existing = self.db.credentials(email).await.map_err(internal)?;
        let new_user = UserId::new();
        let password_hash;
        let name;
        let joiner = match existing {
            Some(credentials) => {
                let stored = (!credentials.disabled)
                    .then_some(credentials.password_hash)
                    .flatten();
                self.sign_in_failures.check(email, address)?;
                if !auth::verify_password(stored, input.password).await {
                    self.invitation_failures.failed(&link, address);
                    self.sign_in_failures.failed(email, address);
                    return Err(Error::unauthenticated(
                        "this email already has an account here, and the password is not its password",
                    ));
                }
                Joiner::Existing {
                    user_id: credentials.user_id,
                }
            }
            None => {
                auth::check_password_rules(&input.password)?;
                name = input
                    .name
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or_default()
                    .to_owned();
                if !(1..=200).contains(&name.chars().count()) {
                    return Err(Error::invalid_input(
                        "name must be 1 to 200 characters for a new account",
                    ));
                }
                password_hash = auth::hash_password(input.password).await?;
                Joiner::New {
                    user_id: new_user.uuid(),
                    name: &name,
                    password_hash: &password_hash,
                }
            }
        };
        let user_id = match joiner {
            Joiner::New { user_id, .. } | Joiner::Existing { user_id } => {
                UserId::from_uuid(user_id)
            }
        };
        let member_id = MemberId::new();
        let outcome = system
            .accept_invitation(&Acceptance {
                token_hash: &token_hash,
                email,
                joiner,
                member_id: member_id.uuid(),
            })
            .await
            .map_err(|error| match error.as_database_error() {
                Some(db) if db.is_unique_violation() => Error::conflict(
                    "an account with this email was just created; sign in and open the link again",
                ),
                _ => internal(error),
            })?;
        match outcome {
            AcceptOutcome::Joined { org_id } => {
                self.sign_in_failures.succeeded(email);
                tracing::info!(%org_id, %member_id, "an invitation was accepted");
            }
            AcceptOutcome::Unusable | AcceptOutcome::WrongEmail => {
                self.invitation_failures.failed(&link, address);
                return Err(unusable_invitation());
            }
            AcceptOutcome::AlreadyMember => {
                return Err(Error::conflict(
                    "you are already a member of this organization; sign in instead",
                ));
            }
        }
        self.open_session(user_id, input.client, input.client_name.as_deref())
            .await
    }

    async fn open_session(
        &self,
        user_id: UserId,
        kind: ClientKind,
        client_name: Option<&str>,
    ) -> Result<SessionGrant> {
        let token = auth::new_session_token();
        self.db
            .create_session(&gremlet_db::NewSession {
                id: SessionId::new().uuid(),
                user_id: user_id.uuid(),
                token_hash: &token.hash,
                kind: kind.as_str(),
                client_name: client_name.map(str::trim).filter(|name| !name.is_empty()),
                expires_at: OffsetDateTime::now_utc() + auth::session_lifetime(kind),
            })
            .await
            .map_err(internal)?;
        let info = self.current_session(&token.token).await?;
        let bearer = kind != ClientKind::Web;
        Ok(SessionGrant {
            signed_in: SignedIn {
                session: info
                    .session
                    .ok_or_else(|| Error::internal("a new session read back as a token"))?,
                user: info.user,
                organizations: info.organizations,
                token: bearer.then(|| token.token.clone()),
            },
            token: token.token,
        })
    }

    async fn live_session(&self, token: &str) -> Result<(SessionRow, UserRow)> {
        self.db
            .live_session(&auth::token_hash(token))
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::unauthenticated("the session is missing, expired, or revoked"))
    }

    /// The session a credential belongs to, its person, and their organizations. For a personal
    /// access token: the token, and only the organization it is bound to.
    pub async fn current_session(&self, token: &str) -> Result<SessionInfo> {
        if credentials::is_token(token) {
            return self.current_token(token).await;
        }
        let (session, user) = self.live_session(token).await?;
        let memberships = self.db.memberships(user.id).await.map_err(internal)?;
        auth::session_info(session, user, memberships)
    }

    async fn current_token(&self, token: &str) -> Result<SessionInfo> {
        let (caller, user) = self.live_token(token, None, Audience::Api).await?;
        let view = match caller.grant {
            Grant::Session => return Err(Error::internal("a token authenticated as a session")),
            Grant::Token {
                id,
                audiences,
                scopes,
                expires_at,
            } => TokenView {
                kind: TokenKind::PersonalAccessToken,
                id: Some(id),
                authorization: None,
                client: None,
                audiences,
                scopes,
                expires_at,
            },
            Grant::OAuth {
                authorization,
                client_id,
                audiences,
                scopes,
                expires_at,
            } => TokenView {
                kind: TokenKind::Oauth,
                id: None,
                authorization: Some(authorization),
                client: Some(client_id),
                audiences,
                scopes,
                expires_at,
            },
        };
        let org_id = caller.principal.org_id().uuid();
        let memberships = self
            .db
            .memberships(user.id)
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|membership| membership.org_id == org_id)
            .collect();
        auth::token_info(view, user, memberships)
    }

    /// Revokes the session a token belongs to; the next request with it fails.
    pub async fn sign_out(&self, token: &str) -> Result<()> {
        if credentials::is_token(token) {
            return Err(Error::forbidden(
                "a token is not a session: revoke a personal access token with api_token.revoke, \
                 and a CLI sign-in with oauth_authorization.revoke",
            ));
        }
        let revoked = self
            .db
            .revoke_session(&auth::token_hash(token))
            .await
            .map_err(internal)?;
        if revoked {
            Ok(())
        } else {
            Err(Error::unauthenticated(
                "the session is missing, expired, or revoked",
            ))
        }
    }

    /// Where a stream of the organization's change feed starts: after `cursor`
    /// when it is one this feed can continue from, else at the head, with `reset`
    /// set when a cursor was given.
    pub async fn feed_start(
        &self,
        principal: &Principal,
        cursor: Option<i64>,
    ) -> Result<FeedStart> {
        let mut tenant = self
            .db
            .begin_tenant(principal.org_id().uuid())
            .await
            .map_err(internal)?;
        let head = tenant.change_feed_head().await.map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        Ok(match cursor {
            Some(position) if position <= head => FeedStart {
                position,
                reset: false,
            },
            Some(_) => FeedStart {
                position: head,
                reset: true,
            },
            None => FeedStart {
                position: head,
                reset: false,
            },
        })
    }

    /// The changes after `position` the principal may see, from finished
    /// transactions only (architecture section 11.3).
    pub async fn feed(&self, principal: &Principal, position: i64) -> Result<FeedBatch> {
        let mut tenant = self
            .db
            .begin_tenant(principal.org_id().uuid())
            .await
            .map_err(internal)?;
        match principal {
            Principal::Member { member_id, .. } => tenant.read_as(member_id.uuid()).await,
            Principal::Team(caller) => tenant.read_as_team(caller.team_id.uuid()).await,
        }
        .map_err(internal)?;
        let (sight, member) = match principal {
            Principal::Member { member_id, .. } => {
                let grants = tenant.grants_of(member_id.uuid()).await.map_err(internal)?;
                let mut sight = Sight::private(crate::ops::sees_every_private(principal.role()));
                sight.projects.extend(grants.projects);
                sight.teams.extend(grants.teams);
                (sight, Some(member_id.uuid()))
            }
            Principal::Team(_) => (Sight::private(false), None),
        };
        let mut rows = tenant
            .released_changes(position, feed::TRANSACTIONS_PER_BATCH, sight.all, member)
            .await
            .map_err(internal)?;
        feed::for_reader(&mut tenant, &sight, member, &mut rows).await?;
        tenant.commit().await.map_err(internal)?;
        Ok(feed::batch(rows, position))
    }

    /// Changes whenever an operation on this replica commits a write, so streams
    /// read the feed at once instead of at their next poll.
    pub fn change_notifications(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// The member behind a credential, and what the credential lets them call: the one check of
    /// every surface (section 10.1). A session names the organization with `org`; a personal
    /// access token is bound to one and may leave it out. The member's role is read now, so a
    /// revoked, expired, or demoted credential counts from the next request. A credential that is
    /// not live, or a token without the surface's audience, is `unauthenticated`; an organization
    /// the user is not a member of is `not_found`, so its existence is not revealed.
    pub async fn authenticate(
        &self,
        token: &str,
        org: Option<OrganizationId>,
        audience: Audience,
    ) -> Result<Caller> {
        if credentials::is_token(token) {
            return Ok(self.live_token(token, org, audience).await?.0);
        }
        let org_id = org.ok_or_else(|| {
            Error::invalid_input("a session names the organization the request is for")
        })?;
        Ok(Caller {
            principal: self.session_member(token, org_id).await?,
            grant: Grant::Session,
        })
    }

    /// Refuses an address that sent too many credentials that were not valid.
    pub fn check_bearer_failures(&self, address: &str) -> Result<()> {
        self.bearer_failures.check(address)
    }

    /// Counts a credential from this address that was not valid.
    pub fn bearer_failed(&self, address: &str) {
        self.bearer_failures.failed(address);
    }

    async fn live_token(
        &self,
        token: &str,
        org: Option<OrganizationId>,
        audience: Audience,
    ) -> Result<(Caller, UserRow)> {
        let dead = || Error::unauthenticated("the token is missing, expired, or revoked");
        let bound = credentials::token_organization(token).ok_or_else(dead)?;
        if org.is_some_and(|org| org != bound) {
            return Err(Error::forbidden(
                "this token belongs to another organization than the one the request names",
            ));
        }
        let mut tenant = self.db.begin_tenant(bound.uuid()).await.map_err(internal)?;
        if token.starts_with(credentials::ACCESS_TOKEN_PREFIX) {
            let live = tenant
                .live_oauth_token(&auth::token_hash(token))
                .await
                .map_err(internal)?
                .ok_or_else(dead)?;
            let audiences = credentials::audiences(&live.audiences)?;
            if !audiences.contains(&audience) {
                return Err(Error::unauthenticated(
                    "this token is for the CLI and the REST API, not for MCP clients",
                ));
            }
            tenant.commit().await.map_err(internal)?;
            let caller = Caller {
                principal: Principal::Member {
                    org_id: bound,
                    member_id: MemberId::from_uuid(live.member_id),
                    user_id: UserId::from_uuid(live.user_id),
                    role: live.role.parse::<Role>().map_err(internal)?,
                },
                grant: Grant::OAuth {
                    authorization: OAuthAuthorizationId::from_uuid(live.family_id),
                    client_id: live.client_id,
                    audiences,
                    scopes: live.scopes,
                    expires_at: live.access_expires_at.into(),
                },
            };
            let user = UserRow {
                id: live.user_id,
                email: live.email,
                name: live.name,
                is_instance_admin: live.is_instance_admin,
            };
            return Ok((caller, user));
        }
        let live = tenant
            .live_api_token(&auth::token_hash(token))
            .await
            .map_err(internal)?
            .ok_or_else(dead)?;
        let audiences = credentials::audiences(&live.audiences)?;
        if !audiences.contains(&audience) {
            return Err(Error::unauthenticated(match audience {
                Audience::Api => "this token is for MCP clients, not for the CLI and the REST API",
                Audience::Mcp => "this token is for the CLI and the REST API, not for MCP clients",
            }));
        }
        tenant.touch_api_token(live.id).await.map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        let caller = Caller {
            principal: Principal::Member {
                org_id: bound,
                member_id: MemberId::from_uuid(live.member_id),
                user_id: UserId::from_uuid(live.user_id),
                role: live.role.parse::<Role>().map_err(internal)?,
            },
            grant: Grant::Token {
                id: ApiTokenId::from_uuid(live.id),
                audiences,
                scopes: live.scopes,
                expires_at: live.expires_at.into(),
            },
        };
        let user = UserRow {
            id: live.user_id,
            email: live.email,
            name: live.name,
            is_instance_admin: live.is_instance_admin,
        };
        Ok((caller, user))
    }

    /// A call held to what the caller's credential allows: a token calls only an operation
    /// tokens may call, and only within its scopes.
    pub async fn call_as(
        &self,
        caller: &Caller,
        via: Via,
        name: &str,
        input: Value,
    ) -> Result<Value> {
        if let Some(def) = self.registry.definition(name) {
            caller.grant.allows(&def)?;
        }
        self.call_keyed(
            caller.principal.clone(),
            via,
            name,
            input,
            None,
            caller.grant.is_session(),
        )
        .await
    }

    /// The person a live session signs in, or None for anything else: a browser coming back
    /// from GitHub is matched to the person who started the flow by its session cookie.
    pub async fn session_user(&self, token: &str) -> Option<UserId> {
        if credentials::is_token(token) {
            return None;
        }
        let (_, user) = self.live_session(token).await.ok()?;
        Some(UserId::from_uuid(user.id))
    }

    /// The member behind a session token, in the organization the request names.
    async fn session_member(&self, token: &str, org_id: OrganizationId) -> Result<Principal> {
        let (_, user) = self.live_session(token).await?;
        let user_id = user.id;
        let mut tenant = self
            .db
            .begin_tenant(org_id.uuid())
            .await
            .map_err(internal)?;
        let member = tenant
            .member_by_user(user_id)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found(format!("there is no organization {org_id}")))?;
        tenant.commit().await.map_err(internal)?;
        Ok(Principal::Member {
            org_id,
            member_id: MemberId::from_uuid(member.id),
            user_id: UserId::from_uuid(member.user_id),
            role: member.role.parse::<Role>().map_err(internal)?,
        })
    }

    pub async fn call(
        &self,
        principal: Principal,
        via: Via,
        name: &str,
        input: Value,
    ) -> Result<Value> {
        self.call_keyed(principal, via, name, input, None, true)
            .await
    }

    /// A team's toolset call. `call_id` is the worker's id for the call: a writing call seen
    /// before returns its first result instead of running again (section 9.3).
    pub async fn call_tool(
        &self,
        principal: Principal,
        name: &str,
        input: Value,
        call_id: &str,
    ) -> Result<Value> {
        self.call_keyed(
            principal,
            Via::McpInjected,
            name,
            input,
            Some(call_id),
            false,
        )
        .await
    }

    async fn call_keyed(
        &self,
        principal: Principal,
        via: Via,
        name: &str,
        input: Value,
        call_id: Option<&str>,
        session: bool,
    ) -> Result<Value> {
        let decider = principal.clone();
        let mut output = self
            .registry
            .call(
                self.services(),
                principal,
                via,
                name,
                input,
                call_id,
                session,
            )
            .await?;
        if name == ApprovalDecide::DEF.name
            && let Some(id) = guardrails::runs_now(&output)
        {
            self.run_approved(decider.org_id(), id).await?;
            output = self
                .registry
                .call(
                    self.services(),
                    decider,
                    via,
                    ApprovalGet::DEF.name,
                    serde_json::json!({ "id": id }),
                    None,
                    session,
                )
                .await?;
        }
        if self
            .registry
            .definition(name)
            .is_some_and(|def| def.effect == Effect::Write)
        {
            self.changes
                .send_modify(|count| *count = count.wrapping_add(1));
            self.runs.wake();
        }
        Ok(output)
    }

    fn services(&self) -> Services<'_> {
        Services {
            db: &self.db,
            keys: &self.keys,
            blobs: self.blobs.as_ref(),
            limits: &self.limits,
            terminals: self.terminals,
            pairing_lookups: &self.pairing_lookups,
            device_lookups: &self.device_lookups,
            github: self.github.as_ref(),
            push: &self.push,
            drive_quota: self.drive_quota,
        }
    }

    /// Runs an approved call once, as the team that made it, and wakes its issue.
    pub(crate) async fn run_approved(&self, org: OrganizationId, id: ApprovalId) -> Result<()> {
        self.registry
            .execute_approval(self.services(), org, id)
            .await?;
        self.notify_changes();
        self.runs.wake();
        Ok(())
    }

    /// Dismisses the teams hired on demand that have been idle for their managing team's
    /// idle_dismiss_after (section 9.11). Returns how many it dismissed.
    pub async fn sweep_idle_teams(&self, org: OrganizationId) -> Result<usize> {
        let idle = self
            .tenant(org.uuid())
            .await?
            .idle_on_demand_teams()
            .await
            .map_err(internal)?;
        let mut dismissed = 0;
        for team in &idle {
            let done = self
                .own_item(org, Step::IdleTeams, team.id, async || {
                    self.registry
                        .dismiss_idle_team(self.services(), org, team)
                        .await
                })
                .await;
            dismissed += usize::from(done == Some(true));
        }
        if dismissed > 0 {
            self.notify_changes();
        }
        Ok(dismissed)
    }

    pub(crate) fn database(&self) -> &Db {
        &self.db
    }

    /// A transaction confined to one organization, for work that is not an operation.
    pub(crate) async fn tenant(&self, org_id: Uuid) -> Result<gremlet_db::Tenant> {
        self.db.begin_tenant(org_id).await.map_err(internal)
    }

    /// Tells this replica's streams that the change feed moved.
    pub(crate) fn notify_changes(&self) {
        self.changes
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    pub(crate) fn db(&self) -> &Db {
        &self.db
    }

    #[cfg(feature = "testing")]
    pub(crate) fn keys(&self) -> &Keyring {
        &self.keys
    }
}
