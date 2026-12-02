//! Worker registration, authentication, and liveness (architecture sections 4.2
//! and 4.6): what the gateway persists, and the store it persists it through.
//!
//! Pairings, worker keys, nonces, and access tokens are instance-level, like
//! sessions: the gateway reads them before it knows a worker's organization.
//! A worker's description and liveness belong to its organization.

use std::time::SystemTime;

use async_trait::async_trait;
use uuid::Uuid;

use crate::id::{AccountId, MemberId, OrganizationId, TerminalId, WorkerId};
use crate::model::{Harness, PresenceState, WorkerAvailability};

/// A storage failure.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// An unexpired, unconfirmed pairing already uses this code; draw another.
    #[error("an open pairing already uses this code")]
    CodeTaken,
    /// The backend failed.
    #[error("worker store: {0}")]
    Backend(String),
}

/// What a machine says about itself when it registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    /// The Ed25519 public key; the private half never leaves the machine.
    pub public_key: [u8; 32],
    /// The machine's host name.
    pub hostname: String,
    /// "macos", "linux", or "windows".
    pub os: String,
    /// "aarch64" or "x86_64".
    pub arch: String,
    /// The worker binary's version.
    pub worker_version: String,
}

/// A pairing to create.
#[derive(Clone, Debug)]
pub struct NewPairing {
    /// The pairing's id.
    pub id: Uuid,
    /// The code without separators, eight characters.
    pub code: String,
    /// SHA-256 of the secret the worker polls with.
    pub poll_secret_hash: [u8; 32],
    /// The machine asking to be paired.
    pub registration: Registration,
    /// When the pairing started.
    pub created_at: SystemTime,
    /// When the code stops being accepted.
    pub expires_at: SystemTime,
}

/// A pairing as stored.
#[derive(Clone, Debug)]
pub struct Pairing {
    /// The pairing as it was created.
    pub pairing: NewPairing,
    /// Set once a member confirmed the code.
    pub confirmed: Option<ConfirmedPairing>,
}

/// The outcome of a confirmed pairing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfirmedPairing {
    /// The worker the pairing created.
    pub worker_id: WorkerId,
    /// The organization it belongs to.
    pub organization_id: OrganizationId,
}

/// What the gateway needs to authenticate a worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerCredential {
    /// The worker.
    pub worker_id: WorkerId,
    /// Its organization.
    pub organization_id: OrganizationId,
    /// Its Ed25519 public key.
    pub public_key: [u8; 32],
    /// Set when it was revoked; a revoked worker is never accepted again.
    pub revoked_at: Option<SystemTime>,
    /// It belongs to the organization rather than to one member, so it runs attempts only in
    /// containers (section 7.2).
    pub shared: bool,
    /// Its owner is deactivated: it is never authenticated again, and takes no runs, until the
    /// owner is reactivated.
    pub owner_deactivated: bool,
}

/// A new connection of a worker.
#[derive(Clone, Debug)]
pub struct Connection {
    /// The connection's id.
    pub connection_id: Uuid,
    /// The gateway replica that holds it.
    pub gateway_replica: String,
    /// When it was established.
    pub at: SystemTime,
    /// The worker binary's version, from Hello.
    pub worker_version: String,
    /// Whether the worker takes new runs, from Hello.
    pub availability: WorkerAvailability,
    /// The features of Hello that the platform accepted.
    pub features: Vec<String>,
    /// The minor of the protocol version negotiated with Hello.
    pub protocol_minor: u32,
}

/// What a heartbeat learns about the connection it arrived on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// This connection is the worker's current one.
    Current,
    /// A newer connection of the same worker took over.
    Replaced,
    /// The worker was revoked.
    Revoked,
    /// The worker does not exist.
    Unknown,
}

/// The prefix of every enrollment token.
pub const ENROLLMENT_TOKEN_PREFIX: &str = "gwe_";

/// An enrollment token for `organization_id`: the prefix, the organization's
/// id as 32 hex digits, an underscore, and `secret` (URL-safe base64). The
/// organization is in clear so that the gateway can look the token up inside
/// it; the whole token is hashed, so changing it finds nothing.
pub fn enrollment_token(organization_id: OrganizationId, secret: &str) -> String {
    format!(
        "{ENROLLMENT_TOKEN_PREFIX}{}_{secret}",
        organization_id.uuid().simple()
    )
}

/// The organization an enrollment token names, or None when it is not shaped
/// like one.
pub fn enrollment_token_organization(token: &str) -> Option<OrganizationId> {
    let (organization, secret) = token
        .strip_prefix(ENROLLMENT_TOKEN_PREFIX)?
        .split_once('_')?;
    if organization.len() != 32 || secret.is_empty() {
        return None;
    }
    Uuid::try_parse(organization)
        .ok()
        .map(OrganizationId::from_uuid)
}

/// The outcome of registering with an enrollment token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enrollment {
    /// The worker was created in the token's organization and pool.
    Enrolled(ConfirmedPairing),
    /// The token is unknown, expired, revoked, or used up.
    Refused,
    /// Another worker already has this public key.
    KeyTaken,
}

/// A repository a worker holds a mirror of, from its heartbeats (section 7.7):
/// what placement reads to prefer a worker that already has a project's
/// repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryHolding {
    /// The URL the worker fetches, as the run's workspace named it.
    pub remote_url: String,
    /// `full`, `blobless`, or `shallow`.
    pub fetch: String,
    pub size_bytes: u64,
    pub last_fetch_at: Option<SystemTime>,
    /// How long the mirror's first fetch took.
    pub clone_millis: u64,
    pub warm_checkout: bool,
    /// A member's existing checkout that the machine's owner registered: the absolute path it
    /// is used at, with no mirror.
    pub checkout_path: Option<String>,
}

/// What a worker reports about its login to one harness (WRK-5, section 10.4, D70). Never
/// credential material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountReport {
    pub harness: Harness,
    /// Signed in, signed out, or unknown as the worker read it; the store turns a signed-out
    /// login that was signed in into expired.
    pub state: PresenceState,
    /// For a harness whose one login holds a login per provider (oh-my-pi): the providers it
    /// is signed in to, in the harness's own names. Empty for the others.
    pub providers: Vec<String>,
}

/// How many attempts a worker runs at once unless configured otherwise, and what the platform
/// assumes for a worker that does not report its limit (section 7.4).
pub const DEFAULT_MAX_ATTEMPTS: u32 = 4;

/// What a worker can run, from its inventory (WRK-5, WRK-7, sections 7.4 and 7.5): the
/// harnesses installed at each version, and how many attempts it takes at once.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Capabilities {
    pub harnesses: Vec<HarnessInstallation>,
    /// None from a worker that does not report it.
    pub max_attempts: Option<u32>,
}

/// One harness at one version on a worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessInstallation {
    pub harness: crate::model::Harness,
    pub version: String,
}

/// A terminal's ticket, for a sign-in or a workspace terminal:
/// `gst_<organization id as 32 hex digits>_<secret>`. It names its
/// organization in clear so that the gateway looks the terminal up inside that organization;
/// only its SHA-256 is stored, so editing the organization part finds nothing.
pub fn terminal_ticket(organization: OrganizationId, secret: &str) -> String {
    format!("gst_{}_{secret}", organization.uuid().simple())
}

/// The organization a terminal's ticket names, and the SHA-256 of the whole ticket.
pub fn parse_terminal_ticket(ticket: &str) -> Option<(OrganizationId, [u8; 32])> {
    use sha2::{Digest as _, Sha256};
    let (org, secret) = ticket.strip_prefix("gst_")?.split_once('_')?;
    if org.len() != 32 || secret.is_empty() {
        return None;
    }
    let org = Uuid::try_parse(org).ok()?;
    Some((
        OrganizationId::from_uuid(org),
        Sha256::digest(ticket.as_bytes()).into(),
    ))
}

/// A sign-in terminal whose single-use ticket was just accepted: the worker to open it on,
/// and the account whose sign-in command it runs (section 10.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInTerminal {
    pub terminal_id: TerminalId,
    pub organization_id: OrganizationId,
    pub worker_id: WorkerId,
    pub account_id: AccountId,
    /// The member who owns the account and asked for the terminal.
    pub member_id: MemberId,
    /// The account's harness, as a team names it.
    pub harness: String,
    pub provider: String,
}

/// Persistence for pairing, authentication, and liveness. Confirming a
/// pairing and revoking a worker are operations of the registry, not of this
/// store.
#[async_trait]
pub trait WorkerStore: Send + Sync + 'static {
    /// Store a new pairing. Fails with [`StoreError::CodeTaken`] when an open
    /// pairing already uses the code.
    async fn create_pairing(&self, pairing: NewPairing) -> Result<(), StoreError>;

    /// A pairing by id.
    async fn pairing(&self, id: Uuid) -> Result<Option<Pairing>, StoreError>;

    /// Register a machine with the enrollment token of `organization_id` whose
    /// SHA-256 is `token_hash`, using one of its uses, and create worker
    /// `worker_id` in that organization with the token's pool and labels.
    async fn enroll(
        &self,
        organization_id: OrganizationId,
        token_hash: [u8; 32],
        worker_id: WorkerId,
        registration: Registration,
        now: SystemTime,
    ) -> Result<Enrollment, StoreError>;

    /// A worker's credential, before its organization is known.
    async fn credential(&self, worker_id: WorkerId)
    -> Result<Option<WorkerCredential>, StoreError>;

    /// Store a single-use authentication nonce.
    async fn create_challenge(
        &self,
        worker_id: WorkerId,
        nonce: [u8; 32],
        expires_at: SystemTime,
    ) -> Result<(), StoreError>;

    /// Consume a nonce. True when it existed for this worker and had not
    /// expired; it can never be consumed again either way.
    async fn take_challenge(
        &self,
        worker_id: WorkerId,
        nonce: [u8; 32],
        now: SystemTime,
    ) -> Result<bool, StoreError>;

    /// Store an access token by its SHA-256.
    async fn create_token(
        &self,
        token_hash: [u8; 32],
        worker_id: WorkerId,
        expires_at: SystemTime,
    ) -> Result<(), StoreError>;

    /// The worker an unexpired access token belongs to, and when it expires.
    async fn token(
        &self,
        token_hash: [u8; 32],
        now: SystemTime,
    ) -> Result<Option<(WorkerId, SystemTime)>, StoreError>;

    /// Record a new connection: the worker is online on it.
    async fn connected(
        &self,
        worker: &WorkerCredential,
        connection: Connection,
    ) -> Result<(), StoreError>;

    /// Record that a worker was heard from on a connection.
    async fn heartbeat(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<Presence, StoreError>;

    /// Replace the repositories a worker holds with what it reported on a
    /// connection.
    async fn set_repositories(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        holdings: Vec<RepositoryHolding>,
        now: SystemTime,
    ) -> Result<Presence, StoreError>;

    /// Replace what a worker reports about its account homes, sent on a connection.
    async fn set_accounts(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        accounts: Vec<AccountReport>,
        now: SystemTime,
    ) -> Result<Presence, StoreError>;

    /// Replace what a worker reports it can run, sent on a connection.
    async fn set_capabilities(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        capabilities: Capabilities,
        now: SystemTime,
    ) -> Result<Presence, StoreError>;

    /// Use a sign-in terminal's ticket: once, before it expires. None when the ticket is
    /// wrong, used, or expired, or the terminal does not exist in the organization.
    async fn open_sign_in_terminal(
        &self,
        organization_id: OrganizationId,
        terminal_id: TerminalId,
        ticket_hash: [u8; 32],
        now: SystemTime,
    ) -> Result<Option<SignInTerminal>, StoreError>;

    /// Record a worker's availability, sent on a connection.
    async fn set_availability(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        availability: WorkerAvailability,
    ) -> Result<Presence, StoreError>;

    /// Record that a connection ended. Does nothing when the worker has
    /// connected again since.
    async fn disconnected(
        &self,
        worker: &WorkerCredential,
        connection_id: Uuid,
        now: SystemTime,
    ) -> Result<(), StoreError>;
}
