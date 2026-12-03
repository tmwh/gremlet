//! What a team's next run would pay with (US-13.5, architecture section 10.4): the credential an
//! attempt on the worker that run would land on resolves to, whether that credential is at its
//! limit, and the cause when there is none. It answers with the scheduler's own decision, so a
//! page that shows it cannot disagree with the run it predicts, and it never returns a secret.

use gremlet_core::Result;
use gremlet_core::id::{AccountId, OrganizationKeyId, ProjectId, TeamId, WorkerId};
use gremlet_core::model::{Harness, RunBlockedReason};
use gremlet_core::timestamp::Timestamp;
use gremlet_db::{PlacementRunRow, Sight};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::structure::sight;
use crate::accounts::Credential;
use crate::operation::{
    Capability, Cx, Decision, Effect, Exposure, HttpBinding, Operation, OperationDef,
};
use crate::orchestration::Placement;
use crate::platform::internal;
use crate::scheduler::{PlacementInput, credential, login_serves, place};

/// Which credential a run pays with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    /// The worker's own sign-in for the harness.
    Login,
    /// The organization's key for the harness.
    OrganizationKey,
}

/// The credential a run would use: which one, never its secret.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TeamCredentialUse {
    /// A worker's own login, or the organization's key.
    pub kind: CredentialKind,
    /// The provider it pays.
    pub provider: String,
    /// The worker's account, for a login, and null for a key.
    pub account_id: Option<AccountId>,
    /// The organization's key, for a key, and null for a login.
    pub key_id: Option<OrganizationKeyId>,
}

/// The worker a run would land on.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TeamWorker {
    /// The worker.
    pub id: WorkerId,
    /// The worker's name, when it has one.
    pub name: Option<String>,
}

/// The credential a team's next run would use, and what it may not do.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TeamCredential {
    /// The team.
    pub team_id: TeamId,
    /// The harness every agent of the team runs on.
    pub harness: Harness,
    /// The worker the run would land on. Null when no worker would take it.
    pub worker: Option<TeamWorker>,
    /// The credential the attempt would use. Null when nothing would serve it, with the cause
    /// in [`TeamCredential::blocked`].
    pub credential: Option<TeamCredentialUse>,
    /// When the credential's limit lifts, when it is at its limit now. Null otherwise.
    pub limited_until: Option<Timestamp>,
    /// Why no credential would serve the run, or why the one that would is at its limit: the
    /// reason the run would wait with. Null when the run would start.
    pub blocked: Option<RunBlockedReason>,
}

/// The team whose next run to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamCredentialInput {
    /// The team's identifier.
    pub team_id: TeamId,
}

pub struct TeamCredentialGet;

impl Operation for TeamCredentialGet {
    type Input = TeamCredentialInput;
    type Output = TeamCredential;

    const DEF: OperationDef = OperationDef {
        name: "team.credential",
        summary: "Read the credential a team's next run would use",
        description: "Returns the credential the team's next run would use on the worker it \
            would land on, and whether that credential is at its limit: a worker's own login \
            or the organization's key for the team's harness, by kind, provider, and id, never \
            the secret itself. Null, with the cause the run would wait with, when no credential \
            would serve it or no worker would take it. A login at its limit stays the credential \
            named, with the run blocked on it and limited_until the time the platform expects \
            it to free up, which is the platform's own estimate of the reset rather than a \
            promise. The decision is the scheduler's own, so the answer is the one the run would \
            meet.",
        http: HttpBinding::get("/v1/teams/{team_id}/credential"),
        capability: Capability::Teams,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let sight = sight(cx);
        let team = cx
            .tenant()
            .get_team(input.team_id.uuid(), &sight)
            .await
            .map_err(internal)?
            .ok_or_else(|| gremlet_core::Error::not_found("no team has this id"))?;
        let harness: Harness = team.harness.parse().map_err(internal)?;
        let default_pool = cx
            .tenant()
            .get_project(team.project_id, &Sight::all())
            .await
            .map_err(internal)?
            .and_then(|project| project.default_pool);
        let workers = cx
            .tenant()
            .placement_workers(team.project_id, &team.harness)
            .await
            .map_err(internal)?;
        let ids: Vec<WorkerId> = workers.iter().map(|w| WorkerId::from_uuid(w.id)).collect();
        let credentials =
            crate::accounts::credentials(cx.tenant(), harness, team.id, &ids, None).await?;
        let policies = super::workspace::placement_policies(
            cx.tenant(),
            ProjectId::from_uuid(team.project_id),
            TeamId::from_uuid(team.id),
            &ids,
        )
        .await?
        .into_iter()
        .collect();
        let now = OffsetDateTime::now_utc();
        let placement = place(&PlacementInput {
            run: PlacementRunRow {
                id: Uuid::nil(),
                issue_id: Uuid::nil(),
                team_id: team.id,
                project_id: team.project_id,
                responsible_member_id: team.responsible_member_id,
                harness: team.harness.clone(),
                harness_version_pin: team.harness_version_pin.clone(),
                target_worker_id: team.target_worker_id,
                target_pool: team.target_pool.clone(),
                default_pool,
                queued_at: now,
                last_worker_id: None,
            },
            workers: workers.clone(),
            credentials: credentials.clone(),
            policies,
            now,
        });
        let mut answer = TeamCredential {
            team_id: input.team_id,
            harness,
            worker: None,
            credential: None,
            limited_until: None,
            blocked: None,
        };
        let Placement::Worker(worker) = placement else {
            let Placement::Blocked(reason) = placement else {
                return Ok(answer);
            };
            answer.blocked = Some(reason);
            if reason == RunBlockedReason::AccountLimited {
                // A run that only a limit keeps from starting waits for that login, so name it
                // and its lift. Several limited logins mean the scheduler names one only once
                // one of them frees up, so the read names none of them.
                let mut limited = credentials
                    .logins
                    .iter()
                    .filter(|(worker, login)| ids.contains(worker) && login.limited_at(now));
                if let (Some((worker, login)), None) = (limited.next(), limited.next()) {
                    answer.worker = Some(TeamWorker {
                        id: *worker,
                        name: cx
                            .tenant()
                            .worker(worker.uuid())
                            .await
                            .map_err(internal)?
                            .and_then(|row| row.name),
                    });
                    answer.credential = Some(TeamCredentialUse {
                        kind: CredentialKind::Login,
                        provider: login.provider.clone(),
                        account_id: Some(login.account_id),
                        key_id: None,
                    });
                    answer.limited_until = login.limited_until.map(Into::into);
                }
            }
            return Ok(answer);
        };
        answer.worker = Some(TeamWorker {
            id: worker,
            name: cx
                .tenant()
                .worker(worker.uuid())
                .await
                .map_err(internal)?
                .and_then(|row| row.name),
        });
        let serves = workers
            .iter()
            .find(|row| row.id == worker.uuid())
            .is_some_and(|row| login_serves(answer.harness, &row.features));
        match credential(&credentials, worker, serves, now) {
            Ok(Credential::Login(login)) => {
                answer.credential = Some(TeamCredentialUse {
                    kind: CredentialKind::Login,
                    provider: login.provider,
                    account_id: Some(login.account_id),
                    key_id: None,
                });
            }
            Ok(Credential::OrganizationKey(key)) => {
                answer.credential = Some(TeamCredentialUse {
                    kind: CredentialKind::OrganizationKey,
                    provider: key.provider,
                    account_id: None,
                    key_id: Some(key.key_id),
                });
            }
            Err(RunBlockedReason::AccountLimited) => {
                // A credential at its limit is still what the run would use: the key never
                // takes over from a limited login on the same worker, and a limited key is
                // not swapped for anything, so the run waits for the reset.
                match credentials.logins.get(&worker) {
                    Some(login) => {
                        answer.credential = Some(TeamCredentialUse {
                            kind: CredentialKind::Login,
                            provider: login.provider.clone(),
                            account_id: Some(login.account_id),
                            key_id: None,
                        });
                        answer.limited_until = login.limited_until.map(Into::into);
                    }
                    None => {
                        let key = credentials
                            .key
                            .clone()
                            .ok_or_else(|| internal("a limited run has no credential"))?;
                        answer.credential = Some(TeamCredentialUse {
                            kind: CredentialKind::OrganizationKey,
                            provider: key.provider,
                            account_id: None,
                            key_id: Some(key.key_id),
                        });
                        answer.limited_until = credentials.key_limited_until.map(Into::into);
                    }
                }
                answer.blocked = Some(RunBlockedReason::AccountLimited);
            }
            Err(reason) => answer.blocked = Some(reason),
        }
        Ok(answer)
    }
}
