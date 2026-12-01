use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use gremlet_core::id::{MemberId, WorkerId, WorkerPoolId};
use gremlet_core::model::{Harness, Role, WorkerAvailability, WorkerStatus};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    PairingConfirmation, WorkerHarnessRow, WorkerPlacement, WorkerPoolRow, WorkerRow,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::workspace::WorkspaceMode;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::platform::internal;
use crate::scheduler::RUNTIME_CONTAINER;

const LIST_DEFAULT_LIMIT: u32 = 50;
const LIST_MAX_LIMIT: u32 = 200;
const MAX_LABELS: usize = 20;
const DEFAULT_GRACE_SECONDS: u32 = 600;
const MAX_GRACE_SECONDS: u32 = 604_800;

/// Members confirm pairings through the API and the CLI. Teams never pair
/// machines, so the operation is not in the MCP toolsets.
pub(super) const MEMBERS_ONLY: Exposure = Exposure {
    api: true,
    mcp_remote: false,
    mcp_injected: false,
    cli: true,
};

/// A machine that runs agents for the organization.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Worker {
    /// The worker's identifier.
    pub id: WorkerId,
    /// The name the member gave it when confirming its pairing, or its host name when it was
    /// given none.
    pub name: String,
    /// The machine's host name, as it reported at pairing.
    pub hostname: String,
    /// The operating system: `macos`, `linux`, or `windows`.
    pub os: String,
    /// The CPU architecture: `aarch64` or `x86_64`.
    pub arch: String,
    /// The member a personal worker belongs to. Null for a worker of the whole organization.
    pub owner_member_id: Option<MemberId>,
    /// The pool the worker is in, if any.
    pub pool: Option<String>,
    /// Operator labels.
    pub labels: BTreeMap<String, String>,
    /// The SHA-256 fingerprint of the worker's public key, as the machine showed it at pairing.
    pub key_fingerprint: String,
    /// Whether the worker is connected.
    pub status: WorkerStatus,
    /// Whether the worker takes new runs, as its host last reported it: `accepting`, `paused`,
    /// or `draining`.
    pub availability: WorkerAvailability,
    /// The worker program's version at its last connection.
    pub worker_version: Option<String>,
    /// The member who confirmed the pairing.
    pub created_by_member_id: Option<MemberId>,
    /// When the worker was paired.
    pub created_at: Timestamp,
    /// When the current or last connection started.
    pub connected_at: Option<Timestamp>,
    /// When the worker was last heard from.
    pub last_seen_at: Option<Timestamp>,
    /// When the worker was revoked.
    pub revoked_at: Option<Timestamp>,
    /// The workspace modes the worker can make, from the features of its last connection
    /// (section 7.7): `worktree` always, `shared` and `existing` when the worker said so.
    pub workspace_modes: Vec<WorkspaceMode>,
    /// Whether the worker runs attempts in containers, from the features of its last connection
    /// (`runtime.container.v1`, section 7.3). A login that cannot serve a container, such as
    /// oh-my-pi's, is not used on such a worker.
    pub container_runtime: bool,
    /// The harnesses the worker offers, with the versions it found, from its last inventory
    /// (section 7.4). Empty until a worker that reports them connects.
    pub harnesses: Vec<WorkerHarness>,
    /// How many attempts the worker runs at once, as it last reported it. Null when it
    /// reported none: the scheduler then assumes the default of the worker protocol.
    pub max_attempts: Option<u32>,
}

/// One harness a worker offers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WorkerHarness {
    /// The harness.
    pub harness: Harness,
    /// The versions of it the worker found, in ascending text order.
    pub versions: Vec<String>,
}

impl Worker {
    /// The view of a worker, with the harness rows of that worker (any order of workers).
    fn from_row(row: WorkerRow, harness_rows: &[WorkerHarnessRow]) -> Result<Self> {
        let mut harnesses: Vec<WorkerHarness> = Vec::new();
        for offered in harness_rows.iter().filter(|h| h.worker_id == row.id) {
            let harness: Harness = offered.harness.parse().map_err(internal)?;
            match harnesses.last_mut() {
                Some(last) if last.harness == harness => {
                    last.versions.push(offered.version.clone());
                }
                _ => harnesses.push(WorkerHarness {
                    harness,
                    versions: vec![offered.version.clone()],
                }),
            }
        }
        let status = if row.revoked_at.is_some() {
            WorkerStatus::Revoked
        } else {
            row.status.parse().map_err(internal)?
        };
        Ok(Self {
            id: WorkerId::from_uuid(row.id),
            name: row.name.unwrap_or_else(|| row.hostname.clone()),
            hostname: row.hostname,
            os: row.os,
            arch: row.arch,
            owner_member_id: row.owner_member_id.map(MemberId::from_uuid),
            pool: row.pool,
            labels: serde_json::from_value(row.labels).map_err(internal)?,
            key_fingerprint: format!(
                "SHA256:{}",
                STANDARD_NO_PAD.encode(Sha256::digest(&row.public_key))
            ),
            status,
            availability: row.availability.parse().map_err(internal)?,
            worker_version: row.worker_version,
            created_by_member_id: row.created_by_member_id.map(MemberId::from_uuid),
            created_at: row.created_at.into(),
            connected_at: row.connected_at.map(Into::into),
            last_seen_at: row.last_seen_at.map(Into::into),
            revoked_at: row.revoked_at.map(Into::into),
            workspace_modes: workspace_modes(&row.features),
            container_runtime: row.features.iter().any(|f| f == RUNTIME_CONTAINER),
            harnesses,
            max_attempts: row
                .max_attempts
                .map(u32::try_from)
                .transpose()
                .map_err(internal)?,
        })
    }
}

/// The modes a worker with these features makes.
fn workspace_modes(features: &[String]) -> Vec<WorkspaceMode> {
    let mut modes = vec![WorkspaceMode::Worktree];
    modes.extend(
        [WorkspaceMode::Shared, WorkspaceMode::Existing]
            .into_iter()
            .filter(|mode| {
                mode.feature()
                    .is_some_and(|feature| features.iter().any(|f| f == feature))
            }),
    );
    modes
}

/// Who a newly paired worker belongs to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkerOwner {
    /// The confirming member: a personal worker that runs only their work.
    #[default]
    Me,
    /// The whole organization. Owners and admins only.
    Organization,
}

/// A pairing code shown by a machine, and where the machine goes.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerPairingConfirmInput {
    /// The code the machine printed, such as `K7Q4-MXAB`. Case and separators do not matter.
    pub code: String,
    /// What to call the worker: 1 to 100 characters after trimming, with no control characters.
    /// Defaults to the machine's host name.
    pub name: Option<String>,
    /// Who the worker belongs to. Defaults to `me`.
    pub owner: Option<WorkerOwner>,
    /// The pool to put the worker in.
    pub pool: Option<String>,
    /// Operator labels, at most 20.
    pub labels: Option<BTreeMap<String, String>>,
}

pub struct WorkerPairingConfirm;

impl Operation for WorkerPairingConfirm {
    type Input = WorkerPairingConfirmInput;
    type Output = Worker;

    const DEF: OperationDef = OperationDef {
        name: "worker_pairing.confirm",
        summary: "Confirm a worker pairing code",
        description: "Registers the machine that is showing this pairing code as a worker of the current \
            organization, and returns the worker. Check that the host name and key fingerprint in the \
            result are the machine in front of you, and name it, or it goes by its host name: the code lets that machine run the organization's \
            agents. On a personal computer, agents run as its user and are not confined to their \
            workspaces. A code is valid for ten minutes and once.",
        http: HttpBinding::post("/v1/worker-pairings/confirm").created(),
        capability: Capability::Workers,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"code": "K7Q4-MXAB", "name": "Mira's MacBook", "labels": {"location": "office"}}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let role = cx.principal().role();
        if input.owner.unwrap_or_default() == WorkerOwner::Organization
            && !matches!(role, Role::Owner | Role::Admin)
        {
            return Ok(Decision::Deny(
                "only owners and admins add workers for the whole organization".to_owned(),
            ));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let code = pairing_code(&input.code)?;
        let name = worker_name(input.name.as_deref())?;
        let pool = pool(input.pool.as_deref())?;
        let labels = labels(input.labels)?;
        let member_id = cx.principal().member_id();
        let owner = match input.owner.unwrap_or_default() {
            WorkerOwner::Me => Some(member_id.uuid()),
            WorkerOwner::Organization => None,
        };
        let confirmation = cx
            .tenant()
            .confirm_worker_pairing(
                &code,
                WorkerId::new().uuid(),
                &WorkerPlacement {
                    owner_member_id: owner,
                    name,
                    pool,
                    labels: &labels,
                    created_by_member_id: Some(member_id.uuid()),
                },
            )
            .await
            .map_err(internal)?;
        let row = match confirmation {
            PairingConfirmation::Confirmed(row) => *row,
            PairingConfirmation::UnknownCode => {
                return Err(Error::not_found("no open pairing has this code"));
            }
            PairingConfirmation::Expired => {
                return Err(Error::invalid_input(
                    "the pairing code expired; start the pairing again on the machine",
                ));
            }
        };
        let worker = Worker::from_row(row, &[])?;
        let label = format!("{} {}", worker.id, worker.hostname);
        cx.changed(Change::new(
            "worker",
            worker.id.uuid(),
            ChangeKind::Created,
            label,
            &worker,
            Audience::organization(),
        )?);
        Ok(worker)
    }
}

/// A pairing code as the machine printed it, without case or separators.
fn pairing_code(code: &str) -> Result<String> {
    let code: String = code
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if code.len() != 8 {
        return Err(Error::invalid_input(
            "code must be the eight characters the worker printed",
        ));
    }
    Ok(code)
}

/// How many lookups of a code that is unknown or expired a member may make in [`LOOKUP_WINDOW`].
const LOOKUP_FAILURES: usize = 10;
const LOOKUP_WINDOW: Duration = Duration::from_secs(10 * 60);

/// Failed pairing lookups per member. In memory, as sign-in failures are: each replica counts its
/// own, which bounds guessing by the number of replicas.
#[derive(Default)]
pub(crate) struct PairingLookups {
    failures: Mutex<HashMap<MemberId, Vec<Instant>>>,
}

impl PairingLookups {
    fn check(&self, member: MemberId) -> Result<()> {
        let now = Instant::now();
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        failures.retain(|_, times| {
            times.retain(|time| now.duration_since(*time) < LOOKUP_WINDOW);
            !times.is_empty()
        });
        let Some(times) = failures
            .get(&member)
            .filter(|times| times.len() >= LOOKUP_FAILURES)
        else {
            return Ok(());
        };
        let oldest = times.iter().min().copied().unwrap_or(now);
        Err(Error::rate_limited(
            "too many pairing codes that match no pairing; try again later",
            LOOKUP_WINDOW
                .saturating_sub(now.duration_since(oldest))
                .as_secs()
                .max(1),
        ))
    }

    fn failed(&self, member: MemberId) {
        self.failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(member)
            .or_default()
            .push(Instant::now());
    }
}

/// A pairing code to look at before confirming it.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerPairingLookupInput {
    /// The code the machine printed, such as `K7Q4-MXAB`. Case and separators do not matter.
    pub code: String,
}

/// The machine showing a pairing code, as it reported itself. Nothing else of the pairing.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PendingWorkerPairing {
    /// The machine's host name.
    pub hostname: String,
    /// The machine's operating system, such as `macos` or `linux`.
    pub os: String,
    /// The machine's processor architecture, such as `aarch64`.
    pub arch: String,
    /// The SHA-256 fingerprint of the machine's public key, which the machine prints beside the
    /// code: they must match.
    pub key_fingerprint: String,
    /// When the code stops working.
    pub expires_at: Timestamp,
}

pub struct WorkerPairingLookup;

impl Operation for WorkerPairingLookup {
    type Input = WorkerPairingLookupInput;
    type Output = PendingWorkerPairing;

    const DEF: OperationDef = OperationDef {
        name: "worker_pairing.lookup",
        summary: "Look at a worker pairing code before confirming it",
        description: "Returns the host name, platform, and key fingerprint the machine showing this \
            pairing code reported, and when the code expires, so that you can check it is the \
            machine in front of you before `worker_pairing.confirm`. Changes nothing. Codes that \
            match no open pairing are limited per member.",
        http: HttpBinding::post("/v1/worker-pairings/lookup"),
        capability: Capability::Workers,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"code": "P4RX-7KQM"}"#,
    };

    async fn authorize(_cx: &mut Cx, _input: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let code = pairing_code(&input.code)?;
        let member = cx.principal().member_id();
        let lookups = cx.pairing_lookups();
        lookups.check(member)?;
        let pending = cx
            .tenant()
            .pending_worker_pairing(&code)
            .await
            .map_err(internal)?;
        let Some(row) = pending.filter(|row| row.open) else {
            lookups.failed(member);
            return Err(Error::not_found(
                "no open pairing has this code; start the pairing again on the machine",
            ));
        };
        Ok(PendingWorkerPairing {
            hostname: row.hostname,
            os: row.os,
            arch: row.arch,
            key_fingerprint: format!(
                "SHA256:{}",
                STANDARD_NO_PAD.encode(Sha256::digest(&row.public_key))
            ),
            expires_at: row.expires_at.into(),
        })
    }
}

/// Which workers to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerListInput {
    /// How many workers to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of workers, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkerPage {
    /// The workers on this page.
    pub items: Vec<Worker>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct WorkerList;

impl Operation for WorkerList {
    type Input = WorkerListInput;
    type Output = WorkerPage;

    const DEF: OperationDef = OperationDef {
        name: "worker.list",
        summary: "List workers",
        description: "Lists the workers of the current organization, newest first, with whether each is \
            online and when it was last heard from, the harness versions it offers, and how many \
            attempts it runs at once. Pages with next_cursor.",
        http: HttpBinding::get("/v1/workers"),
        capability: Capability::Workers,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"limit": 20}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = limit(input.limit)?;
        let before = input.cursor.as_deref().map(decode_cursor).transpose()?;
        let mut rows = cx
            .tenant()
            .list_workers(before.map(WorkerId::uuid), i64::from(limit) + 1)
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| URL_SAFE_NO_PAD.encode(WorkerId::from_uuid(row.id).to_string()));
        let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
        let harnesses = cx.tenant().worker_harnesses(&ids).await.map_err(internal)?;
        Ok(WorkerPage {
            items: rows
                .into_iter()
                .map(|row| Worker::from_row(row, &harnesses))
                .collect::<Result<_>>()?,
            next_cursor,
        })
    }
}

/// The worker to remove.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerRemoveInput {
    /// The worker's identifier.
    pub id: WorkerId,
}

pub struct WorkerRemove;

impl Operation for WorkerRemove {
    type Input = WorkerRemoveInput;
    type Output = Worker;

    const DEF: OperationDef = OperationDef {
        name: "worker.remove",
        summary: "Remove a worker",
        description: "Removes a worker from the current organization without a restart: revokes its \
            credential, so the platform refuses the machine from now on, and closes its connection \
            at once. The machine deletes its key and stops; adding it again is a new pairing. The \
            worker stays listed as revoked. Its runs are not ended here: as for any worker that goes \
            away, a run on a shared worker of a replaceable pool starts again on another worker \
            after the pool's grace period, and every other run waits for the worker. Owners and \
            admins remove any worker; a member removes their own personal worker. Removing a \
            removed worker changes nothing.",
        http: HttpBinding::post("/v1/workers/remove"),
        capability: Capability::Workers,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        if matches!(cx.principal().role(), Role::Owner | Role::Admin) {
            return Ok(Decision::Allow);
        }
        let member_id = cx.principal().member_id().uuid();
        let owner = cx
            .tenant()
            .worker(input.id.uuid())
            .await
            .map_err(internal)?
            .map(|row| row.owner_member_id);
        Ok(match owner {
            Some(owner) if owner != Some(member_id) => Decision::Deny(
                "only owners and admins remove a worker that is not your own personal worker"
                    .to_owned(),
            ),
            _ => Decision::Allow,
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if !cx
            .tenant()
            .revoke_worker(input.id.uuid())
            .await
            .map_err(internal)?
        {
            return Err(Error::not_found("no worker has this id"));
        }
        let row = cx
            .tenant()
            .worker(input.id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no worker has this id"))?;
        let harnesses = cx
            .tenant()
            .worker_harnesses(&[row.id])
            .await
            .map_err(internal)?;
        let worker = Worker::from_row(row, &harnesses)?;
        let label = format!("{} {}", worker.id, worker.hostname);
        cx.changed(Change::new(
            "worker",
            worker.id.uuid(),
            ChangeKind::Updated,
            label,
            &worker,
            Audience::organization(),
        )?);
        Ok(worker)
    }
}

/// The settings of a pool of workers (section 7.5). A pool without settings is not replaceable.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WorkerPool {
    /// The settings' identifier.
    pub id: WorkerPoolId,
    /// The pool's name, as workers, teams and projects name it.
    pub name: String,
    /// Whether a run whose worker has been away longer than `grace_seconds` starts again on
    /// another worker of the pool. Runs on a member's personal worker, or on a worker the team
    /// targets, always wait for it.
    pub replaceable: bool,
    /// How long a worker may be away before its runs move, in seconds.
    pub grace_seconds: u32,
    /// When the settings last changed.
    pub updated_at: Timestamp,
}

impl WorkerPool {
    fn from_row(row: WorkerPoolRow) -> Result<Self> {
        Ok(Self {
            id: WorkerPoolId::from_uuid(row.id),
            name: row.name,
            replaceable: row.replaceable,
            grace_seconds: u32::try_from(row.grace_seconds).map_err(internal)?,
            updated_at: row.updated_at.into(),
        })
    }
}

/// A pool's new settings.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerPoolSetInput {
    /// The pool's name, 1 to 100 characters.
    pub name: String,
    /// Whether a run whose worker is lost starts again on another worker of the pool.
    pub replaceable: bool,
    /// How long a worker may be away before its runs move, 0 to 604800 seconds. Defaults to
    /// 600.
    #[schemars(range(min = 0, max = 604_800))]
    pub grace_seconds: Option<u32>,
}

pub struct WorkerPoolSet;

impl Operation for WorkerPoolSet {
    type Input = WorkerPoolSetInput;
    type Output = WorkerPool;

    const DEF: OperationDef = OperationDef {
        name: "worker_pool.set",
        summary: "Set a worker pool's settings",
        description: "Sets whether a pool of the current organization is replaceable and its grace \
            period. When a worker of a replaceable pool has been away longer than the grace period, \
            its runs start again on another worker of the pool; in any other pool, and on a \
            member's personal worker or a worker a team targets, they wait for it. Owners and \
            admins only.",
        http: HttpBinding::post("/v1/worker-pools"),
        capability: Capability::Workers,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"name": "linux", "replaceable": true, "grace_seconds": 600}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(
            if matches!(cx.principal().role(), Role::Owner | Role::Admin) {
                Decision::Allow
            } else {
                Decision::Deny("only owners and admins set pool settings".to_owned())
            },
        )
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let name = pool(Some(&input.name))?.unwrap_or_default();
        let grace_seconds = input.grace_seconds.unwrap_or(DEFAULT_GRACE_SECONDS);
        if grace_seconds > MAX_GRACE_SECONDS {
            return Err(Error::invalid_input(format!(
                "grace_seconds must be 0 to {MAX_GRACE_SECONDS}"
            )));
        }
        let row = cx
            .tenant()
            .set_worker_pool(
                WorkerPoolId::new().uuid(),
                name,
                input.replaceable,
                i32::try_from(grace_seconds).map_err(internal)?,
            )
            .await
            .map_err(internal)?;
        let pool = WorkerPool::from_row(row)?;
        cx.changed(Change::new(
            "worker_pool",
            pool.id.uuid(),
            ChangeKind::Updated,
            pool.name.clone(),
            &pool,
            Audience::organization(),
        )?);
        Ok(pool)
    }
}

/// No input.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerPoolListInput {}

/// The pools that have settings, by name.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkerPoolPage {
    /// The pools with settings.
    pub items: Vec<WorkerPool>,
}

pub struct WorkerPoolList;

impl Operation for WorkerPoolList {
    type Input = WorkerPoolListInput;
    type Output = WorkerPoolPage;

    const DEF: OperationDef = OperationDef {
        name: "worker_pool.list",
        summary: "List worker pool settings",
        description: "Lists the pools of the current organization that have settings, by name: \
            whether each is replaceable and its grace period. A pool not listed is not replaceable.",
        http: HttpBinding::get("/v1/worker-pools"),
        capability: Capability::Workers,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        Ok(WorkerPoolPage {
            items: cx
                .tenant()
                .list_worker_pools()
                .await
                .map_err(internal)?
                .into_iter()
                .map(WorkerPool::from_row)
                .collect::<Result<_>>()?,
        })
    }
}

/// A pool name from input: trimmed, 1 to 100 characters.
/// A worker's name from input, trimmed: 1 to 100 characters, with no control characters.
fn worker_name(name: Option<&str>) -> Result<Option<&str>> {
    let name = name.map(str::trim);
    if name.is_some_and(|name| {
        name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control)
    }) {
        return Err(Error::invalid_input(
            "name must be 1 to 100 characters, with no control characters",
        ));
    }
    Ok(name)
}

pub(super) fn pool(pool: Option<&str>) -> Result<Option<&str>> {
    let pool = pool.map(str::trim);
    if pool.is_some_and(|pool| pool.is_empty() || pool.chars().count() > 100) {
        return Err(Error::invalid_input("pool must be 1 to 100 characters"));
    }
    Ok(pool)
}

/// Operator labels from input, as stored.
pub(super) fn labels(labels: Option<BTreeMap<String, String>>) -> Result<serde_json::Value> {
    let labels = labels.unwrap_or_default();
    if labels.len() > MAX_LABELS
        || labels
            .iter()
            .any(|(key, value)| key.is_empty() || key.len() > 63 || value.len() > 255)
    {
        return Err(Error::invalid_input(format!(
            "labels: at most {MAX_LABELS}, keys 1 to 63 bytes, values up to 255 bytes"
        )));
    }
    serde_json::to_value(&labels).map_err(internal)
}

/// A list page size from input.
pub(super) fn limit(limit: Option<u32>) -> Result<u32> {
    let limit = limit.unwrap_or(LIST_DEFAULT_LIMIT);
    if !(1..=LIST_MAX_LIMIT).contains(&limit) {
        return Err(Error::invalid_input(format!(
            "limit must be 1 to {LIST_MAX_LIMIT}"
        )));
    }
    Ok(limit)
}

fn decode_cursor(cursor: &str) -> Result<WorkerId> {
    URL_SAFE_NO_PAD
        .decode(cursor)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| Error::invalid_input("cursor is not one this API returned"))
}
