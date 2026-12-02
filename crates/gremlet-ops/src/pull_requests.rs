//! Pull requests owned by issues (GIT-3; architecture sections 14.3 and 14.4): the repository
//! and installation a pull request belongs to, the reconciler that keeps each open one current
//! with conditional requests, the CI result it turns into a trigger on the owning issue, and the
//! webhook that makes a pull request due for a look at once. Webhooks and polling share one path,
//! so they produce the same triggers with the same dedupe keys.

use gremlet_core::id::{OrganizationId, ProjectRepositoryId, PullRequestId};
use gremlet_core::model::{IssueStatus, StatusType, TriggerKind};
use gremlet_core::{Error, Result};
use gremlet_db::{ProjectRepositoryRow, PullRequestRow, PullRequestState, Tenant};
use gremlet_integrations::pulls::{Check, Conditional, Pull, PullAccess, parse_time};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::github::{GitHubService, github_error, repository_of};
use crate::isolation::Step;
use crate::orchestration::{Source, add_trigger};
use crate::platform::{Platform, internal};

/// The most pull requests one pass looks at in an organization.
const BATCH: i64 = 50;
/// When a look failed, the next one waits this long.
const RETRY: Duration = Duration::minutes(2);

/// Conclusions of a completed check that fail it.
const FAILED: &[&str] = &[
    "failure",
    "timed_out",
    "cancelled",
    "action_required",
    "startup_failure",
];

/// A GitHub repository of a project, with the installation that reaches it.
pub(crate) struct Repo {
    pub row: ProjectRepositoryRow,
    /// owner/name.
    pub full: String,
    pub name: String,
    /// GitHub's installation id.
    pub installation_id: i64,
    /// The row of the organization's installation.
    pub installation_row: Uuid,
}

/// The GitHub repository of the project that `chosen` names, or its only one.
pub(crate) async fn project_repository(
    tenant: &mut Tenant,
    github: &GitHubService,
    project_id: Uuid,
    chosen: Option<ProjectRepositoryId>,
) -> Result<Repo> {
    let web = github.urls().web.clone();
    let repositories: Vec<(ProjectRepositoryRow, (String, String))> = tenant
        .list_project_repositories(&[project_id])
        .await
        .map_err(internal)?
        .into_iter()
        .filter(|row| row.provider == "github")
        .filter_map(|row| repository_of(&row.remote_url, &web).map(|named| (row, named)))
        .collect();
    let (row, (owner, name)) = match chosen {
        Some(id) => repositories
            .into_iter()
            .find(|(row, _)| row.id == id.uuid())
            .ok_or_else(|| {
                Error::not_found(format!(
                    "{id} is not a GitHub repository of this team's project"
                ))
            })?,
        None => {
            let count = repositories.len();
            let mut repositories = repositories.into_iter();
            match (repositories.next(), count) {
                (Some(only), 1) => only,
                (None, _) => {
                    return Err(Error::invalid_input(
                        "this team's project has no repository on the instance's GitHub",
                    ));
                }
                _ => {
                    return Err(Error::invalid_input(format!(
                        "this team's project has {count} GitHub repositories: give repository_id"
                    )));
                }
            }
        }
    };
    with_installation(tenant, row, owner, name).await
}

/// The project's repository `owner/name`.
pub(crate) async fn named_repository(
    tenant: &mut Tenant,
    github: &GitHubService,
    project_id: Uuid,
    owner: &str,
    name: &str,
) -> Result<Repo> {
    let web = github.urls().web.clone();
    let row = tenant
        .list_project_repositories(&[project_id])
        .await
        .map_err(internal)?
        .into_iter()
        .find(|row| {
            row.provider == "github"
                && repository_of(&row.remote_url, &web).is_some_and(|(o, n)| {
                    o.eq_ignore_ascii_case(owner) && n.eq_ignore_ascii_case(name)
                })
        })
        .ok_or_else(|| {
            Error::invalid_input(format!(
                "{owner}/{name} is not a GitHub repository of this team's project"
            ))
        })?;
    let (owner, name) = repository_of(&row.remote_url, &web)
        .ok_or_else(|| internal("a repository lost its name"))?;
    with_installation(tenant, row, owner, name).await
}

async fn with_installation(
    tenant: &mut Tenant,
    row: ProjectRepositoryRow,
    owner: String,
    name: String,
) -> Result<Repo> {
    let installation = tenant
        .github_installation_for_account(&owner)
        .await
        .map_err(internal)?
        .ok_or_else(|| {
            Error::invalid_input(format!(
                "the organization has not connected the GitHub App on {owner}"
            ))
        })?;
    if installation.suspended_at.is_some() {
        return Err(Error::invalid_input(format!(
            "the GitHub App's installation on {owner} is suspended"
        )));
    }
    Ok(Repo {
        row,
        full: format!("{owner}/{name}"),
        name,
        installation_id: installation.installation_id,
        installation_row: installation.id,
    })
}

/// GitHub's id of the installation a pull request was recorded with.
pub(crate) async fn installation_of(tenant: &mut Tenant, row: &PullRequestRow) -> Result<i64> {
    tenant
        .github_installations()
        .await
        .map_err(internal)?
        .into_iter()
        .find(|installation| installation.id == row.installation_id)
        .map(|installation| installation.installation_id)
        .ok_or_else(|| Error::invalid_input("the pull request's GitHub installation is gone"))
}

/// A token for pull request work on the repository of a recorded pull request.
pub(crate) async fn token_for(
    tenant: &mut Tenant,
    github: &GitHubService,
    row: &PullRequestRow,
    access: PullAccess,
) -> Result<gremlet_integrations::github::Secret> {
    let installation = installation_of(tenant, row).await?;
    let name = row
        .github_repository
        .split_once('/')
        .map(|(_, name)| name)
        .unwrap_or(&row.github_repository);
    github.pull_token(installation, name, access).await
}

/// The state Gremlet keeps: open, closed, or merged.
pub(crate) fn state_of(pull: &Pull) -> &str {
    if pull.merged_at.is_some() {
        "merged"
    } else if pull.state == "open" {
        "open"
    } else {
        "closed"
    }
}

/// What GitHub says now, as the row keeps it.
pub(crate) fn pull_state(pull: &Pull) -> PullRequestState<'_> {
    PullRequestState {
        title: &pull.title,
        head_ref: &pull.head_ref,
        head_sha: &pull.head_sha,
        base_ref: &pull.base_ref,
        state: state_of(pull),
        draft: pull.draft,
        mergeable_state: &pull.mergeable_state,
        merged_at: pull.merged_at.as_deref().and_then(parse_time),
    }
}

/// How long until an open pull request is looked at again: often while it is young, less as it
/// ages. A webhook makes it due at once whatever this says.
pub(crate) fn poll_interval(created_at: OffsetDateTime, now: OffsetDateTime) -> Duration {
    let age = now - created_at;
    if age < Duration::HOUR {
        Duration::seconds(30)
    } else if age < Duration::DAY {
        Duration::minutes(2)
    } else if age < Duration::days(7) {
        Duration::minutes(10)
    } else {
        Duration::minutes(30)
    }
}

/// One verdict over the checks of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Verdict {
    /// failing, pending, passing, or none.
    pub verdict: &'static str,
    pub failing: Vec<Check>,
    pub pending: usize,
}

pub(crate) fn verdict(checks: &[Check]) -> Verdict {
    let failing: Vec<Check> = checks
        .iter()
        .filter(|check| {
            check.status == "completed"
                && check
                    .conclusion
                    .as_deref()
                    .is_some_and(|conclusion| FAILED.contains(&conclusion))
        })
        .cloned()
        .collect();
    let pending = checks
        .iter()
        .filter(|check| check.status != "completed")
        .count();
    let verdict = if !failing.is_empty() {
        "failing"
    } else if pending > 0 {
        "pending"
    } else if checks.is_empty() {
        "none"
    } else {
        "passing"
    };
    Verdict {
        verdict,
        failing,
        pending,
    }
}

/// Wakes the owning issue with the CI result of a pull request's head, at most once per head
/// commit: at once when a check failed, and when every check completed and passed. Nothing for
/// checks still running without a failure, or for an issue no team holds or that is closed.
pub(crate) async fn record_ci(
    tenant: &mut Tenant,
    row: &PullRequestRow,
    head_sha: &str,
    checks: &[Check],
) -> Result<bool> {
    let result = verdict(checks);
    let conclusion = match result.verdict {
        "failing" => "failure",
        "passing" => "success",
        _ => return Ok(false),
    };
    if tenant
        .issue_team(row.issue_id)
        .await
        .map_err(internal)?
        .is_none()
    {
        return Ok(false);
    }
    let open = tenant
        .issue_status(row.issue_id)
        .await
        .map_err(internal)?
        .and_then(|status| status.parse::<IssueStatus>().ok())
        .is_some_and(|status| status.status_type() == StatusType::Open);
    if !open {
        return Ok(false);
    }
    let failing: Vec<Value> = result
        .failing
        .iter()
        .map(|check| {
            json!({ "name": check.name, "conclusion": check.conclusion, "job_id": check.job_id,
                "url": check.url })
        })
        .collect();
    add_trigger(
        tenant,
        row.issue_id,
        TriggerKind::CiResult,
        json!({
            "pull_request_id": PullRequestId::from_uuid(row.id),
            "repository": row.github_repository,
            "number": row.number,
            "url": row.url,
            "head_sha": head_sha,
            "conclusion": conclusion,
            "checks": checks.len(),
            "pending": result.pending,
            "failing": failing,
        }),
        Source::default(),
        &format!("ci_result:{}:{head_sha}", row.id),
    )
    .await
}

/// A webhook delivery's fate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookOutcome {
    /// The signature is missing or wrong: nothing was done.
    Refused,
    /// Handled before: a redelivery is a no-op.
    Duplicate,
    /// Recorded; an owned pull request it names is due for a look.
    Accepted,
}

/// The repository, pull request number, and head commit a webhook event names.
fn event_target(event: &str, body: &Value) -> Option<(String, Option<i32>, Option<String>)> {
    let repository = body["repository"]["full_name"].as_str()?.to_owned();
    let number = |value: &Value| value.as_i64().and_then(|n| i32::try_from(n).ok());
    let sha = |value: &Value| value.as_str().map(str::to_owned);
    let (number, head) = match event {
        "pull_request" | "pull_request_review" | "pull_request_review_comment" => {
            (number(&body["pull_request"]["number"]), None)
        }
        "issue_comment" if body["issue"]["pull_request"].is_object() => {
            (number(&body["issue"]["number"]), None)
        }
        "check_run" => (
            number(&body["check_run"]["pull_requests"][0]["number"]),
            sha(&body["check_run"]["head_sha"]),
        ),
        "check_suite" => (
            number(&body["check_suite"]["pull_requests"][0]["number"]),
            sha(&body["check_suite"]["head_sha"]),
        ),
        "status" => (None, sha(&body["sha"])),
        _ => return None,
    };
    (number.is_some() || head.is_some()).then_some((repository, number, head))
}

impl Platform {
    /// A delivery to the GitHub webhook (section 14.4): checks the signature, records the
    /// delivery so that a redelivery does nothing, and makes the owned pull requests the event
    /// names due for a look by the reconciler, which turns what changed into triggers.
    pub async fn github_webhook(
        &self,
        event: &str,
        delivery: &str,
        signature: &str,
        body: &[u8],
    ) -> Result<WebhookOutcome> {
        let Some(github) = self.github() else {
            return Ok(WebhookOutcome::Refused);
        };
        if !github.webhook_signed(body, signature).await? {
            return Ok(WebhookOutcome::Refused);
        }
        if delivery.is_empty() || delivery.len() > 100 || event.len() > 100 {
            return Err(Error::invalid_input("a delivery has an id and an event"));
        }
        let system = self.database().system();
        if !system
            .record_github_delivery(delivery, event)
            .await
            .map_err(internal)?
        {
            return Ok(WebhookOutcome::Duplicate);
        }
        let Ok(payload) = serde_json::from_slice::<Value>(body) else {
            return Ok(WebhookOutcome::Accepted);
        };
        if event == "push" {
            let (Some(repository), Some(pushed_ref), Some(installation)) = (
                payload["repository"]["full_name"].as_str(),
                payload["ref"].as_str(),
                payload["installation"]["id"].as_i64(),
            ) else {
                return Ok(WebhookOutcome::Accepted);
            };
            if let Some(org_id) = system
                .github_installation_org(installation)
                .await
                .map_err(internal)?
            {
                self.repository_rules_pushed(
                    OrganizationId::from_uuid(org_id),
                    repository,
                    pushed_ref,
                    payload["repository"]["default_branch"].as_str(),
                )
                .await?;
            }
            return Ok(WebhookOutcome::Accepted);
        }
        let Some((repository, number, head)) = event_target(event, &payload) else {
            return Ok(WebhookOutcome::Accepted);
        };
        let Some(org_id) = payload["installation"]["id"].as_i64() else {
            return Ok(WebhookOutcome::Accepted);
        };
        let Some(org_id) = system
            .github_installation_org(org_id)
            .await
            .map_err(internal)?
        else {
            return Ok(WebhookOutcome::Accepted);
        };
        let mut tenant = self.tenant(org_id).await?;
        tenant
            .pull_requests_due_now(&repository, number, head.as_deref())
            .await
            .map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        Ok(WebhookOutcome::Accepted)
    }

    /// Looks at the organization's open pull requests that are due (section 14.4): their state
    /// and their head's checks, with conditional requests, storing what changed and waking the
    /// owning issue with its CI result. A pull request GitHub cannot be asked about now is
    /// looked at again later. Returns how many were looked at.
    pub async fn poll_pull_requests(&self, org: OrganizationId) -> Result<usize> {
        let Some(github) = self.github() else {
            return Ok(0);
        };
        let due = self
            .in_work(org, async |work| {
                work.tenant.due_pull_requests(BATCH).await.map_err(internal)
            })
            .await?;
        for row in &due {
            let polled = self
                .own_item(org, Step::PullRequests, row.id, async || {
                    self.poll_pull_request(org, github, row).await
                })
                .await;
            if polled.is_some() {
                continue;
            }
            let later = self.in_work(org, async |work| {
                work.tenant
                    .record_pull_request_poll(
                        row.id,
                        [
                            row.pull_etag.as_deref(),
                            row.checks_etag.as_deref(),
                            row.status_etag.as_deref(),
                        ],
                        Some(OffsetDateTime::now_utc() + RETRY),
                    )
                    .await
                    .map_err(internal)
            });
            if let Err(error) = later.await {
                tracing::warn!(%org, pull_request = %PullRequestId::from_uuid(row.id), %error,
                    "cannot put off looking at a pull request");
            }
        }
        Ok(due.len())
    }

    async fn poll_pull_request(
        &self,
        org: OrganizationId,
        github: &GitHubService,
        row: &PullRequestRow,
    ) -> Result<()> {
        let token = self
            .in_work(org, async |work| {
                token_for(&mut work.tenant, github, row, PullAccess::Read).await
            })
            .await?;
        let client = github.client();
        let repository = &row.github_repository;
        let number = i64::from(row.number);
        let (pull, pull_etag) = match client
            .pull(&token, repository, number, row.pull_etag.as_deref())
            .await
            .map_err(github_error)?
        {
            Conditional::NotModified => (None, row.pull_etag.clone()),
            Conditional::Fresh { value, etag } => (Some(value), etag),
        };
        let head = pull
            .as_ref()
            .map_or(row.head_sha.as_str(), |pull| pull.head_sha.as_str())
            .to_owned();
        let moved = head != row.head_sha;
        let (checks_etag, status_etag) = if moved {
            (None, None)
        } else {
            (row.checks_etag.clone(), row.status_etag.clone())
        };
        let runs = client
            .check_runs(&token, repository, &head, checks_etag.as_deref())
            .await
            .map_err(github_error)?;
        let statuses = client
            .statuses(&token, repository, &head, status_etag.as_deref())
            .await
            .map_err(github_error)?;
        let changed = !matches!(
            (&runs, &statuses),
            (Conditional::NotModified, Conditional::NotModified)
        );
        let mut checks = Vec::new();
        let mut etags = [checks_etag, status_etag];
        if changed {
            for (index, answer) in [runs, statuses].into_iter().enumerate() {
                let answer = match answer {
                    Conditional::Fresh { .. } => answer,
                    Conditional::NotModified if index == 0 => client
                        .check_runs(&token, repository, &head, None)
                        .await
                        .map_err(github_error)?,
                    Conditional::NotModified => client
                        .statuses(&token, repository, &head, None)
                        .await
                        .map_err(github_error)?,
                };
                if let Conditional::Fresh { value, etag } = answer {
                    checks.extend(value);
                    etags[index] = etag;
                }
            }
        }

        self.in_work(org, async |work| {
            let tenant = &mut work.tenant;
            if let Some(pull) = &pull {
                tenant
                    .update_pull_request(row.id, &pull_state(pull))
                    .await
                    .map_err(internal)?;
            }
            let open = pull
                .as_ref()
                .map_or(row.state == "open", |p| state_of(p) == "open");
            if changed && open {
                record_ci(tenant, row, &head, &checks).await?;
            }
            let now = OffsetDateTime::now_utc();
            tenant
                .record_pull_request_poll(
                    row.id,
                    [
                        pull_etag.as_deref(),
                        etags[0].as_deref(),
                        etags[1].as_deref(),
                    ],
                    open.then(|| now + poll_interval(row.created_at, now)),
                )
                .await
                .map_err(internal)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::{Check, verdict};

    fn check(status: &str, conclusion: Option<&str>) -> Check {
        Check {
            name: "build".to_owned(),
            status: status.to_owned(),
            conclusion: conclusion.map(str::to_owned),
            job_id: Some(1),
            url: String::new(),
        }
    }

    #[test]
    fn a_failure_decides_at_once_and_a_pass_waits_for_every_check() {
        let failed = [
            check("completed", Some("failure")),
            check("in_progress", None),
        ];
        assert_eq!(verdict(&failed).verdict, "failing");
        let running = [check("completed", Some("success")), check("queued", None)];
        assert_eq!(verdict(&running).verdict, "pending");
        let passed = [
            check("completed", Some("success")),
            check("completed", Some("skipped")),
            check("completed", Some("neutral")),
        ];
        assert_eq!(verdict(&passed).verdict, "passing");
        assert_eq!(verdict(&[]).verdict, "none");
    }
}
