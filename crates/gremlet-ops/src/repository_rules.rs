//! Repository rules (architecture section 20.3, WP-23): a project's rules in its GitHub
//! repository's `.gremlet/rules/*.md`, read from the default branch only, through the GitHub
//! App with a token that may only read the repository's contents.
//!
//! A sync compares the default branch's head with the commit the rules last came from and, when
//! it moved, reads the folder and records the result in one transaction: each valid file is a
//! rule owned by the project with the source `repository`, its path, and a version naming the
//! commit it was read at; a file whose content changed gets a new version, a file that is gone
//! is archived, and a file that fails validation is recorded with the reason, which the
//! effective-context view shows. It runs on a push to the default branch and before a run of
//! the project's teams is sent to its worker, unless this replica read the repository's rules
//! within the last minute: a placement never waits on GitHub more than once a minute per
//! repository, however many runs start. A push to any other branch changes nothing, so
//! a rule on a working branch never applies until a person merges it. The default branch is the
//! one GitHub names when the sync runs; a repository without one keeps no rules, and the sync
//! records why. A sync stores what it read only when no sync that read the head later stored
//! first. A file whose key is an organization rule's is rejected: a rule from the repository adds
//! rules and replaces the repository's own, but never replaces or switches off what an owner
//! set. A project whose setting `repository_rules` is `"off"` reads none, and the rules it read
//! before stop applying.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use gremlet_core::id::OrganizationId;
use gremlet_core::rule_file::{self, RULES_DIR};
use gremlet_core::{Error, Result};
use gremlet_db::{
    ProjectRepositoryRow, RepositoryRuleSyncRow, RepositoryRuleVersion, RuleRow, Sight, Tenant,
};
use gremlet_integrations::pulls::PullAccess;
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::context::REPOSITORY_RULES;
use crate::github::{GitHubService, github_error, repository_of};
use crate::platform::{Platform, internal};

/// The most rule files read from one repository; the rest are rejected.
const MAX_FILES: usize = 200;
/// The largest rule file read: the body's limit with room for its front matter.
const MAX_FILE_BYTES: u64 = 40 * 1024;

/// How long a read of a repository's rules keeps a run's placement from reading them again on
/// the same replica. A push to the default branch reads them at once all the same.
const PLACEMENT_FRESH_FOR: Duration = Duration::from_secs(60);

/// When this replica last started a read of each repository's rules, whatever its outcome, so a
/// slow or failing GitHub holds up at most one placement per repository in
/// [`PLACEMENT_FRESH_FOR`].
#[derive(Default)]
pub(crate) struct RuleReads(Mutex<HashMap<Uuid, Instant>>);

impl RuleReads {
    /// Whether to read `repository`'s rules now: always without `fresh_for`, and otherwise only
    /// when no read of them started within it. A read it allows is recorded as started now.
    fn start(&self, repository: Uuid, fresh_for: Option<Duration>) -> bool {
        let now = Instant::now();
        let mut reads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let fresh = fresh_for.is_some_and(|window| {
            reads
                .get(&repository)
                .is_some_and(|started| now.duration_since(*started) < window)
        });
        if !fresh {
            reads.insert(repository, now);
        }
        !fresh
    }
}

/// A rule file as the sync read it.
struct Read {
    key: String,
    path: String,
    file: rule_file::RuleFile,
}

impl Platform {
    /// Forgets when this replica read each repository's rules, as if [`PLACEMENT_FRESH_FOR`]
    /// had passed for every one. Tests only.
    #[cfg(feature = "testing")]
    pub fn forget_repository_rule_reads(&self) {
        self.rule_reads
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Brings the rules of the project of `team_id` up to its repositories' default branches,
    /// before one of the team's runs starts, except a repository whose rules this replica began
    /// reading within [`PLACEMENT_FRESH_FOR`]. A repository GitHub cannot be asked about now
    /// keeps the rules it had; the run is never held up by it.
    pub(crate) async fn sync_team_repository_rules(&self, org: OrganizationId, team_id: Uuid) {
        let project = async {
            let mut tenant = self.tenant(org.uuid()).await?;
            let team = tenant
                .get_team(team_id, &Sight::all())
                .await
                .map_err(internal);
            let team = ended(tenant, team).await?;
            Ok::<_, Error>(team.map(|team| team.project_id))
        }
        .await;
        match project {
            Ok(Some(project_id)) => self.sync_project_repository_rules(org, project_id).await,
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%org, %error, "could not find the project whose repository rules to read");
            }
        }
    }

    /// Brings the rules of every GitHub repository of a project up to its default branch, except
    /// a repository whose rules this replica began reading within [`PLACEMENT_FRESH_FOR`].
    async fn sync_project_repository_rules(&self, org: OrganizationId, project_id: Uuid) {
        let repositories = async {
            let mut tenant = self.tenant(org.uuid()).await?;
            let repositories = tenant
                .list_project_repositories(&[project_id])
                .await
                .map_err(internal);
            ended(tenant, repositories).await
        }
        .await;
        let repositories = match repositories {
            Ok(repositories) => repositories,
            Err(error) => {
                tracing::warn!(%org, %error, "could not list the repositories whose rules to read");
                return;
            }
        };
        for repository in repositories.iter().filter(|r| r.provider == "github") {
            self.sync_repository_rules_logged(org, repository, Some(PLACEMENT_FRESH_FOR))
                .await;
        }
    }

    /// A push to a GitHub repository (section 14.4): the rules of each project repository it
    /// names are read again when the push is to that repository's default branch, as the push
    /// names it.
    pub(crate) async fn repository_rules_pushed(
        &self,
        org: OrganizationId,
        repository: &str,
        pushed_ref: &str,
        default_branch: Option<&str>,
    ) -> Result<()> {
        let Some(github) = self.github() else {
            return Ok(());
        };
        let mut tenant = self.tenant(org.uuid()).await?;
        let repositories = tenant.list_github_repositories().await.map_err(internal);
        let repositories = ended(tenant, repositories).await?;
        let web = &github.urls().web;
        for row in repositories {
            let named = repository_of(&row.remote_url, web).is_some_and(|(owner, name)| {
                format!("{owner}/{name}").eq_ignore_ascii_case(repository)
            });
            let branch = default_branch.unwrap_or(&row.default_branch);
            if named && pushed_ref == format!("refs/heads/{branch}") {
                self.sync_repository_rules_logged(org, &row, None).await;
            }
        }
        Ok(())
    }

    /// Reads one repository's rules, unless `fresh_for` is given and a read of them began on
    /// this replica within it.
    async fn sync_repository_rules_logged(
        &self,
        org: OrganizationId,
        repository: &ProjectRepositoryRow,
        fresh_for: Option<Duration>,
    ) {
        let Some(github) = self.github() else {
            return;
        };
        if !self.rule_reads.start(repository.id, fresh_for) {
            return;
        }
        if let Err(error) = self.sync_repository_rules(org, github, repository).await {
            tracing::warn!(%org, repository = %repository.remote_url, %error,
                "could not read the repository's rules; its rules stay as they were");
        }
    }

    /// Reads one repository's rules from the head of the default branch GitHub names now, when
    /// the head moved since the last sync. A repository without a default branch keeps no rules.
    async fn sync_repository_rules(
        &self,
        org: OrganizationId,
        github: &GitHubService,
        repository: &ProjectRepositoryRow,
    ) -> Result<()> {
        let Some((owner, name)) = repository_of(&repository.remote_url, &github.urls().web) else {
            return Ok(());
        };
        let mut tenant = self.tenant(org.uuid()).await?;
        let looked = async {
            let switched_off = tenant
                .get_project(repository.project_id, &Sight::all())
                .await
                .map_err(internal)?
                .is_none_or(|project| {
                    project.settings.get(REPOSITORY_RULES) == Some(&json!("off"))
                });
            if switched_off {
                return Ok(None);
            }
            let installation = tenant
                .github_installation_for_account(&owner)
                .await
                .map_err(internal)?;
            let last = tenant
                .repository_rule_syncs(repository.project_id)
                .await
                .map_err(internal)?
                .into_iter()
                .find(|sync| sync.project_repository_id == repository.id);
            Ok(Some((installation, last)))
        }
        .await;
        let Some((installation, last)) = ended(tenant, looked).await? else {
            return Ok(());
        };
        let Some(installation) = installation.filter(|i| i.suspended_at.is_none()) else {
            return Ok(());
        };
        let token = github
            .pull_token(
                installation.installation_id,
                &name,
                PullAccess::ReadContents,
            )
            .await?;
        let client = github.client();
        let full = format!("{owner}/{name}");
        let read_at = OffsetDateTime::now_utc();
        let branch = client
            .default_branch(&token, &full)
            .await
            .map_err(github_error)?;
        let head = match &branch {
            Some(branch) => client
                .branch_head(&token, &full, branch)
                .await
                .map_err(github_error)?,
            None => None,
        };
        let Some(head) = head else {
            let note = match &branch {
                Some(branch) => format!("the default branch {branch} has no commit on GitHub"),
                None => "GitHub names no default branch for the repository".to_owned(),
            };
            let sync = RepositoryRuleSyncRow {
                project_repository_id: repository.id,
                branch,
                commit: None,
                note: Some(note),
                synced_at: read_at,
                rejected: json!([]),
            };
            return self
                .record_repository_rules(org, repository, sync, Vec::new())
                .await;
        };
        let same = last.as_ref().is_some_and(|last| {
            last.commit.as_deref() == Some(head.as_str()) && last.branch == branch
        });
        if same {
            return Ok(());
        }
        let mut entries = client
            .folder(&token, &full, RULES_DIR, &head)
            .await
            .map_err(github_error)?;
        entries.retain(|entry| entry.kind == "file" && entry.name.ends_with(".md"));
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let mut read = Vec::new();
        let mut rejected = Vec::new();
        for (n, entry) in entries.iter().enumerate() {
            let reject = |reason: String| json!({ "path": entry.path, "reason": reason });
            if n >= MAX_FILES {
                rejected.push(reject(format!(
                    "a repository holds at most {MAX_FILES} rule files"
                )));
                continue;
            }
            let key = match rule_file::key_of(&entry.name) {
                Ok(key) => key,
                Err(reason) => {
                    rejected.push(reject(reason));
                    continue;
                }
            };
            if entry.size > MAX_FILE_BYTES {
                rejected.push(reject(format!(
                    "the file is {} bytes, over the limit of {MAX_FILE_BYTES}",
                    entry.size
                )));
                continue;
            }
            let Some(bytes) = client
                .file(&token, &full, &entry.path, &head)
                .await
                .map_err(github_error)?
            else {
                continue;
            };
            let Ok(text) = String::from_utf8(bytes) else {
                rejected.push(reject("the file is not UTF-8 text".to_owned()));
                continue;
            };
            match rule_file::parse(&text) {
                Ok(file) => read.push(Read {
                    key,
                    path: entry.path.clone(),
                    file,
                }),
                Err(reason) => rejected.push(reject(reason)),
            }
        }
        let sync = RepositoryRuleSyncRow {
            project_repository_id: repository.id,
            branch,
            commit: Some(head),
            note: None,
            synced_at: read_at,
            rejected: Value::Array(rejected),
        };
        self.record_repository_rules(org, repository, sync, read)
            .await
    }

    /// Stores what one sync read, unless a sync that read the head later got there first. A
    /// file whose key is an organization rule's is rejected: a rule from the repository never
    /// replaces or switches off what an owner set.
    async fn record_repository_rules(
        &self,
        org: OrganizationId,
        repository: &ProjectRepositoryRow,
        mut sync: RepositoryRuleSyncRow,
        read: Vec<Read>,
    ) -> Result<()> {
        let mut tenant = self.tenant(org.uuid()).await?;
        let recorded = async {
            let last = tenant
                .lock_repository_rule_sync(repository.id)
                .await
                .map_err(internal)?;
            let stale = last.is_some_and(|last| {
                last.synced_at > sync.synced_at
                    || (last.commit == sync.commit
                        && last.branch == sync.branch
                        && last.note == sync.note)
            });
            if stale {
                return Ok(None);
            }
            let organization_keys = tenant.organization_rule_keys().await.map_err(internal)?;
            let (read, overruling): (Vec<Read>, Vec<Read>) = read
                .into_iter()
                .partition(|r| !organization_keys.contains(&r.key));
            if let Value::Array(rejected) = &mut sync.rejected {
                rejected.extend(overruling.iter().map(|r| {
                    json!({ "path": r.path, "reason": format!(
                    "the organization has a rule with the key {}; a rule from the repository does \
                     not replace or switch off an organization rule",
                    r.key
                ) })
                }));
                rejected.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
            }
            let existing = tenant
                .repository_rules(repository.id)
                .await
                .map_err(internal)?;
            let commit = sync.commit.clone().unwrap_or_default();
            for Read { key, path, file } in &read {
                let selector = &file.selector;
                let version = RepositoryRuleVersion {
                    description: &file.description,
                    selector,
                    load_mode: file.load_mode.as_str(),
                    enabled: file.enabled,
                    body: &file.body,
                    commit: &commit,
                };
                match existing.iter().find(|row| row.key == *key) {
                    None => tenant
                        .insert_repository_rule(
                            Uuid::now_v7(),
                            repository.project_id,
                            repository.id,
                            key,
                            path,
                            &version,
                        )
                        .await
                        .map_err(internal)?,
                    Some(row) if row.archived_at.is_some() || changed(row, path, &version) => {
                        tenant
                            .add_repository_rule_version(row.id, path, &version)
                            .await
                            .map_err(internal)?
                    }
                    Some(_) => {}
                }
            }
            for row in &existing {
                if row.archived_at.is_none() && !read.iter().any(|r| r.key == row.key) {
                    tenant.archive_rule(row.id).await.map_err(internal)?;
                }
            }
            tenant
                .record_repository_rule_sync(&sync)
                .await
                .map_err(internal)?;
            Ok(Some((commit, read.len())))
        }
        .await;
        let Some((commit, rules)) = ended(tenant, recorded).await? else {
            return Ok(());
        };
        tracing::info!(%org, repository = %repository.remote_url, commit = %commit,
            rules, note = sync.note.as_deref().unwrap_or_default(),
            "read the repository's rules from its default branch");
        Ok(())
    }
}

/// Ends `tenant`'s transaction before returning: commits it when `result` is a value and rolls
/// it back when it is an error, so no early return leaves it open and holding its locks.
async fn ended<T>(tenant: Tenant, result: Result<T>) -> Result<T> {
    match result {
        Ok(value) => {
            tenant.commit().await.map_err(internal)?;
            Ok(value)
        }
        Err(error) => {
            if let Err(rollback) = tenant.rollback().await {
                tracing::warn!(%rollback, "cannot roll back a transaction; its connection is dropped");
            }
            Err(error)
        }
    }
}

/// Whether a file's content or path differs from its rule's current version.
fn changed(row: &RuleRow, path: &str, version: &RepositoryRuleVersion<'_>) -> bool {
    row.path.as_deref() != Some(path)
        || row.description != version.description
        || row.selector != *version.selector
        || row.load_mode != version.load_mode
        || row.enabled != version.enabled
        || row.body != version.body
}
