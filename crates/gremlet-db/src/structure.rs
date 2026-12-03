//! Company structure (architecture section 8.4): projects, their keys and
//! repositories, the tree of teams, and each team's agents, grants, and revisions.
//!
//! Reads that hide private projects and teams take a [`Sight`]: everything for owners and
//! admins, nothing private for members until access grants arrive, and for a team's run its own
//! team and project and the teams above it with theirs. The tree of teams is checked
//! by a trigger in the database; [`team_tree_violation`] recognises its refusal.

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// The message of a refusal raised by the team tree trigger, if `error` is one.
pub fn team_tree_violation(error: &Error) -> Option<String> {
    let database = error.as_database_error()?;
    (database.code().as_deref() == Some("23514") && database.message().starts_with("team tree: "))
        .then(|| {
            database
                .message()
                .trim_start_matches("team tree: ")
                .to_owned()
        })
}

/// The name of the unique constraint `error` violated, if it is a unique violation.
pub fn unique_violation(error: &Error) -> Option<&str> {
    let database = error.as_database_error()?;
    (database.code().as_deref() == Some("23505"))
        .then(|| database.constraint())
        .flatten()
}

/// Whether `error` is a lock wait that ran past the transaction's `lock_timeout`.
pub fn lock_not_available(error: &Error) -> bool {
    error
        .as_database_error()
        .and_then(|database| database.code())
        .as_deref()
        == Some("55P03")
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRow {
    pub id: Uuid,
    pub key: String,
    pub next_issue_number: i64,
    pub name: String,
    pub instructions: String,
    pub default_pool: Option<String>,
    pub visibility: String,
    pub settings: Value,
    pub created_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub archived_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct NewProject<'a> {
    pub id: Uuid,
    pub key: &'a str,
    pub name: &'a str,
    pub instructions: &'a str,
    pub default_pool: Option<&'a str>,
    pub visibility: &'a str,
    pub settings: &'a Value,
    pub created_by_member_id: Option<Uuid>,
}

/// Fields of a project to change. A `None` leaves the field as it is; `default_pool` is
/// `Some(None)` to clear it.
#[derive(Debug, Clone, Default)]
pub struct ProjectChanges<'a> {
    pub name: Option<&'a str>,
    pub instructions: Option<&'a str>,
    pub default_pool: Option<Option<&'a str>>,
    pub visibility: Option<&'a str>,
    pub settings: Option<&'a Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRepositoryRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub provider: String,
    pub remote_url: String,
    pub github_repository_id: Option<i64>,
    pub default_branch: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct NewProjectRepository<'a> {
    pub id: Uuid,
    pub project_id: Uuid,
    pub provider: &'a str,
    pub remote_url: &'a str,
    pub github_repository_id: Option<i64>,
    pub default_branch: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TeamRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub project_key: String,
    pub parent_team_id: Option<Uuid>,
    pub reports_to_member_id: Option<Uuid>,
    pub name: String,
    pub slug: String,
    pub purpose: String,
    pub harness: String,
    pub harness_version_pin: Option<String>,
    pub disciplines: Vec<String>,
    pub instructions: String,
    pub repo_access: String,
    /// The team's level for each repository of its project it overrides, by repository id.
    pub repositories: Value,
    pub origin: String,
    pub target_worker_id: Option<Uuid>,
    pub target_pool: Option<String>,
    pub responsible_member_id: Uuid,
    pub visibility: String,
    pub settings: Value,
    pub config_revision: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub dismissed_at: Option<OffsetDateTime>,
    pub archived_at: Option<OffsetDateTime>,
    pub template_slug: Option<String>,
    pub template_version: Option<i32>,
    pub template_child_key: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewTeam<'a> {
    pub id: Uuid,
    pub project_id: Uuid,
    pub parent_team_id: Option<Uuid>,
    pub reports_to_member_id: Option<Uuid>,
    pub name: &'a str,
    pub slug: &'a str,
    pub purpose: &'a str,
    pub harness: &'a str,
    pub harness_version_pin: Option<&'a str>,
    pub disciplines: &'a [String],
    pub instructions: &'a str,
    pub repo_access: &'a str,
    pub origin: &'a str,
    pub target_worker_id: Option<Uuid>,
    pub target_pool: Option<&'a str>,
    pub responsible_member_id: Uuid,
    pub visibility: &'a str,
    pub settings: &'a Value,
}

/// Fields of a team to change; see [`ProjectChanges`]. `target` replaces the worker and the
/// pool together: `Some((None, None))` lets the project's default pool decide.
#[derive(Debug, Clone, Default)]
pub struct TeamChanges<'a> {
    pub name: Option<&'a str>,
    pub purpose: Option<&'a str>,
    pub harness: Option<&'a str>,
    pub harness_version_pin: Option<Option<&'a str>>,
    pub disciplines: Option<&'a [String]>,
    pub instructions: Option<&'a str>,
    pub repo_access: Option<&'a str>,
    pub target: Option<(Option<Uuid>, Option<&'a str>)>,
    pub responsible_member_id: Option<Uuid>,
    pub visibility: Option<&'a str>,
    pub settings: Option<&'a Value>,
}

/// Which teams to list.
#[derive(Debug, Clone, Default)]
pub struct TeamFilter {
    pub project_id: Option<Uuid>,
    pub parent_team_id: Option<Uuid>,
    pub include_archived: bool,
    pub sight: Sight,
}

/// The private projects and teams a reader sees; organization-visible ones are always seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sight {
    /// Every private project and team: owners and admins.
    pub all: bool,
    /// Private projects seen by id.
    pub projects: Vec<Uuid>,
    /// Private teams seen by id, within projects the reader sees.
    pub teams: Vec<Uuid>,
}

impl Sight {
    /// Every private project and team.
    pub fn all() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }

    /// Owners and admins see everything; anyone else nothing private.
    pub fn private(all: bool) -> Self {
        Self {
            all,
            ..Self::default()
        }
    }

    pub fn sees_project(&self, id: Uuid) -> bool {
        self.all || self.projects.contains(&id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRow {
    pub id: Uuid,
    pub team_id: Uuid,
    pub kind: String,
    pub name: String,
    pub handle: String,
    pub avatar_seed: String,
    pub role_description: String,
    pub instructions: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub tools: Option<Vec<String>>,
    pub repo_access: Option<String>,
    /// The agent's level for each repository of its team's project it narrows, by repository id.
    pub repositories: Value,
    pub position: i32,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub archived_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct NewAgent<'a> {
    pub id: Uuid,
    pub team_id: Uuid,
    pub kind: &'a str,
    pub name: &'a str,
    pub handle: &'a str,
    pub avatar_seed: &'a str,
    pub role_description: &'a str,
    pub instructions: &'a str,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub tools: Option<&'a [String]>,
    pub repo_access: Option<&'a str>,
}

/// Fields of an agent to change; see [`ProjectChanges`].
#[derive(Debug, Clone, Default)]
pub struct AgentChanges<'a> {
    pub name: Option<&'a str>,
    pub role_description: Option<&'a str>,
    pub instructions: Option<&'a str>,
    pub model: Option<Option<&'a str>>,
    pub effort: Option<Option<&'a str>>,
    pub tools: Option<Option<&'a [String]>>,
    pub repo_access: Option<Option<&'a str>>,
    pub position: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamGrantRow {
    pub team_id: Uuid,
    pub capability: String,
    pub scope: String,
}

impl Tenant {
    pub async fn insert_project(&mut self, new: &NewProject<'_>) -> Result<ProjectRow, Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO project (
                id, org_id, key, name, instructions, default_pool, visibility, settings,
                created_by_member_id
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            new.id,
            org_id,
            new.key,
            new.name,
            new.instructions,
            new.default_pool,
            new.visibility,
            new.settings,
            new.created_by_member_id,
        )
        .execute(self.conn())
        .await?;
        self.insert_project_key(new.id, new.key).await?;
        self.project_row(new.id).await
    }

    /// Whether a project of the organization has ever had this key.
    pub async fn project_key_taken(&mut self, key: &str) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM project_key WHERE key = $1) AS "exists!""#,
            key,
        )
        .fetch_one(self.conn())
        .await
    }

    async fn insert_project_key(&mut self, project_id: Uuid, key: &str) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            "INSERT INTO project_key (id, org_id, project_id, key) VALUES ($1, $2, $3, $4)",
            Uuid::now_v7(),
            org_id,
            project_id,
            key,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    async fn project_row(&mut self, id: Uuid) -> Result<ProjectRow, Error> {
        sqlx::query_as!(
            ProjectRow,
            r#"
            SELECT id, key, next_issue_number, name, instructions, default_pool, visibility,
                settings, created_by_member_id, created_at, updated_at, archived_at
            FROM project WHERE id = $1
            "#,
            id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// A project the caller may see.
    pub async fn get_project(
        &mut self,
        id: Uuid,
        sight: &Sight,
    ) -> Result<Option<ProjectRow>, Error> {
        sqlx::query_as!(
            ProjectRow,
            r#"
            SELECT id, key, next_issue_number, name, instructions, default_pool, visibility,
                settings, created_by_member_id, created_at, updated_at, archived_at
            FROM project
            WHERE id = $1 AND ($2 OR visibility = 'organization' OR id = ANY($3))
            "#,
            id,
            sight.all,
            &sight.projects,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Projects, newest first, after a keyset cursor on the id.
    pub async fn list_projects(
        &mut self,
        sight: &Sight,
        include_archived: bool,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<ProjectRow>, Error> {
        sqlx::query_as!(
            ProjectRow,
            r#"
            SELECT id, key, next_issue_number, name, instructions, default_pool, visibility,
                settings, created_by_member_id, created_at, updated_at, archived_at
            FROM project
            WHERE ($1 OR visibility = 'organization' OR id = ANY($5))
              AND ($2 OR archived_at IS NULL)
              AND ($3::uuid IS NULL OR id < $3)
            ORDER BY id DESC
            LIMIT $4
            "#,
            sight.all,
            include_archived,
            before,
            limit,
            &sight.projects,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn update_project(
        &mut self,
        id: Uuid,
        changes: &ProjectChanges<'_>,
    ) -> Result<Option<ProjectRow>, Error> {
        let (set_pool, pool) = match changes.default_pool {
            Some(pool) => (true, pool),
            None => (false, None),
        };
        let updated = sqlx::query!(
            r#"
            UPDATE project SET
                name = COALESCE($2, name),
                instructions = COALESCE($3, instructions),
                default_pool = CASE WHEN $4 THEN $5 ELSE default_pool END,
                visibility = COALESCE($6, visibility),
                settings = COALESCE($7, settings),
                updated_at = now()
            WHERE id = $1
            "#,
            id,
            changes.name,
            changes.instructions,
            set_pool,
            pool,
            changes.visibility,
            changes.settings,
        )
        .execute(self.conn())
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(None);
        }
        self.project_row(id).await.map(Some)
    }

    /// Gives a project a new key and retires its current one, which stays reserved.
    pub async fn change_project_key(&mut self, id: Uuid, key: &str) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE project_key SET retired_at = now() WHERE project_id = $1 AND retired_at IS NULL",
            id,
        )
        .execute(self.conn())
        .await?;
        self.insert_project_key(id, key).await?;
        sqlx::query!(
            "UPDATE project SET key = $2, updated_at = now() WHERE id = $1",
            id,
            key,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    pub async fn archive_project(&mut self, id: Uuid) -> Result<Option<ProjectRow>, Error> {
        sqlx::query!(
            "UPDATE project SET archived_at = coalesce(archived_at, now()), updated_at = now() WHERE id = $1",
            id,
        )
        .execute(self.conn())
        .await?;
        self.get_project(id, &Sight::all()).await
    }

    /// Teams of a project that are not archived.
    pub async fn count_active_teams(&mut self, project_id: Uuid) -> Result<i64, Error> {
        sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM team WHERE project_id = $1 AND archived_at IS NULL"#,
            project_id,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn insert_project_repository(
        &mut self,
        new: &NewProjectRepository<'_>,
    ) -> Result<ProjectRepositoryRow, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ProjectRepositoryRow,
            r#"
            INSERT INTO project_repository (
                id, org_id, project_id, provider, remote_url, github_repository_id, default_branch
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, project_id, provider, remote_url, github_repository_id, default_branch,
                created_at
            "#,
            new.id,
            org_id,
            new.project_id,
            new.provider,
            new.remote_url,
            new.github_repository_id,
            new.default_branch,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn list_project_repositories(
        &mut self,
        project_ids: &[Uuid],
    ) -> Result<Vec<ProjectRepositoryRow>, Error> {
        sqlx::query_as!(
            ProjectRepositoryRow,
            r#"
            SELECT id, project_id, provider, remote_url, github_repository_id, default_branch,
                created_at
            FROM project_repository WHERE project_id = ANY($1) ORDER BY project_id, created_at, id
            "#,
            project_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Every GitHub repository of the organization's projects.
    pub async fn list_github_repositories(&mut self) -> Result<Vec<ProjectRepositoryRow>, Error> {
        sqlx::query_as!(
            ProjectRepositoryRow,
            r#"
            SELECT id, project_id, provider, remote_url, github_repository_id, default_branch,
                created_at
            FROM project_repository WHERE provider = 'github' ORDER BY project_id, created_at, id
            "#,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn delete_project_repository(
        &mut self,
        id: Uuid,
    ) -> Result<Option<ProjectRepositoryRow>, Error> {
        sqlx::query!(
            r#"
            UPDATE context_item SET archived_at = now(), updated_at = now()
            WHERE project_repository_id = $1 AND archived_at IS NULL
            "#,
            id,
        )
        .execute(self.conn())
        .await?;
        sqlx::query_as!(
            ProjectRepositoryRow,
            r#"
            DELETE FROM project_repository WHERE id = $1
            RETURNING id, project_id, provider, remote_url, github_repository_id, default_branch,
                created_at
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn insert_team(&mut self, new: &NewTeam<'_>) -> Result<TeamRow, Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO team (
                id, org_id, project_id, parent_team_id, reports_to_member_id, name, slug, purpose,
                harness, harness_version_pin, disciplines, instructions, repo_access, origin,
                target_worker_id, target_pool, responsible_member_id, visibility, settings
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19)
            "#,
            new.id,
            org_id,
            new.project_id,
            new.parent_team_id,
            new.reports_to_member_id,
            new.name,
            new.slug,
            new.purpose,
            new.harness,
            new.harness_version_pin,
            new.disciplines,
            new.instructions,
            new.repo_access,
            new.origin,
            new.target_worker_id,
            new.target_pool,
            new.responsible_member_id,
            new.visibility,
            new.settings,
        )
        .execute(self.conn())
        .await?;
        self.team_row(new.id).await
    }

    /// Records the template version a new team was instantiated from, and the child entry of
    /// its parent's template it fills.
    pub async fn set_team_template(
        &mut self,
        id: Uuid,
        version_id: Uuid,
        child_id: Option<Uuid>,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE team SET template_version_id = $2, template_child_id = $3 WHERE id = $1",
            id,
            version_id,
            child_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The slugs of a project's teams, archived ones included: a slug stays taken.
    pub async fn team_slugs(&mut self, project_id: Uuid) -> Result<Vec<String>, Error> {
        sqlx::query_scalar!("SELECT slug FROM team WHERE project_id = $1", project_id)
            .fetch_all(self.conn())
            .await
    }

    async fn team_row(&mut self, id: Uuid) -> Result<TeamRow, Error> {
        sqlx::query_as!(
            TeamRow,
            r#"
            SELECT t.id, t.project_id, p.key AS project_key, t.parent_team_id,
                t.reports_to_member_id, t.name, t.slug, t.purpose, t.harness,
                t.harness_version_pin, t.disciplines, t.instructions, t.repo_access, t.origin,
                t.target_worker_id, t.target_pool, t.responsible_member_id, t.visibility,
                t.settings, t.config_revision, t.created_at, t.updated_at, t.dismissed_at,
                t.archived_at, tt.slug AS "template_slug?", tv.version AS "template_version?",
                tc.key AS "template_child_key?",
                COALESCE((SELECT jsonb_object_agg(ra.repository_id::text, ra.repo_access)
                    FROM team_repository_access ra
                    WHERE ra.org_id = t.org_id AND ra.team_id = t.id), '{}'::jsonb)
                    AS "repositories!"
            FROM team t JOIN project p ON p.id = t.project_id
                LEFT JOIN team_template_version tv ON tv.id = t.template_version_id
                LEFT JOIN team_template tt ON tt.id = tv.template_id
                LEFT JOIN team_template_child tc ON tc.id = t.template_child_id
            WHERE t.id = $1
            "#,
            id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// What a team's run sees: the team and every team above it, to the depth cap, with their
    /// projects, private or not; nothing else private.
    pub async fn team_sight(&mut self, team_id: Uuid) -> Result<Sight, Error> {
        let rows = sqlx::query!(
            r#"
            SELECT t.id, t.project_id FROM team_lineage($1) l JOIN team t ON t.id = l.id
            ORDER BY l.depth
            "#,
            team_id,
        )
        .fetch_all(self.conn())
        .await?;
        let mut sight = Sight::default();
        for row in rows {
            sight.teams.push(row.id);
            if !sight.projects.contains(&row.project_id) {
                sight.projects.push(row.project_id);
            }
        }
        // A grant whose subject is the team, or a team above it, opens what it names to this
        // team's runs: the same reach, which no member inherits from the team.
        let granted = sqlx::query!(
            r#"
            SELECT g.project_id, g.team_id FROM access_grant g
            WHERE g.org_id = (SELECT org_id FROM team WHERE id = $1)
              AND g.subject_team_id IN (SELECT l.id FROM team_lineage($1) l)
            ORDER BY g.project_id NULLS LAST, g.team_id NULLS LAST
            "#,
            team_id,
        )
        .fetch_all(self.conn())
        .await?;
        for row in granted {
            if let Some(project_id) = row.project_id
                && !sight.projects.contains(&project_id)
            {
                sight.projects.push(project_id);
            }
            if let Some(team_id) = row.team_id
                && !sight.teams.contains(&team_id)
            {
                sight.teams.push(team_id);
            }
        }
        Ok(sight)
    }

    /// A team the caller may see: a private team, or a team in a private project, is hidden.
    pub async fn get_team(&mut self, id: Uuid, sight: &Sight) -> Result<Option<TeamRow>, Error> {
        sqlx::query_as!(
            TeamRow,
            r#"
            SELECT t.id, t.project_id, p.key AS project_key, t.parent_team_id,
                t.reports_to_member_id, t.name, t.slug, t.purpose, t.harness,
                t.harness_version_pin, t.disciplines, t.instructions, t.repo_access, t.origin,
                t.target_worker_id, t.target_pool, t.responsible_member_id, t.visibility,
                t.settings, t.config_revision, t.created_at, t.updated_at, t.dismissed_at,
                t.archived_at, tt.slug AS "template_slug?", tv.version AS "template_version?",
                tc.key AS "template_child_key?",
                COALESCE((SELECT jsonb_object_agg(ra.repository_id::text, ra.repo_access)
                    FROM team_repository_access ra
                    WHERE ra.org_id = t.org_id AND ra.team_id = t.id), '{}'::jsonb)
                    AS "repositories!"
            FROM team t JOIN project p ON p.id = t.project_id
                LEFT JOIN team_template_version tv ON tv.id = t.template_version_id
                LEFT JOIN team_template tt ON tt.id = tv.template_id
                LEFT JOIN team_template_child tc ON tc.id = t.template_child_id
            WHERE t.id = $1
              AND ($2 OR ((t.visibility = 'organization' OR t.id = ANY($4))
                AND (p.visibility = 'organization' OR p.id = ANY($3))))
            "#,
            id,
            sight.all,
            &sight.projects,
            &sight.teams,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Teams, newest first, after a keyset cursor on the id.
    pub async fn list_teams(
        &mut self,
        filter: &TeamFilter,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<TeamRow>, Error> {
        sqlx::query_as!(
            TeamRow,
            r#"
            SELECT t.id, t.project_id, p.key AS project_key, t.parent_team_id,
                t.reports_to_member_id, t.name, t.slug, t.purpose, t.harness,
                t.harness_version_pin, t.disciplines, t.instructions, t.repo_access, t.origin,
                t.target_worker_id, t.target_pool, t.responsible_member_id, t.visibility,
                t.settings, t.config_revision, t.created_at, t.updated_at, t.dismissed_at,
                t.archived_at, tt.slug AS "template_slug?", tv.version AS "template_version?",
                tc.key AS "template_child_key?",
                COALESCE((SELECT jsonb_object_agg(ra.repository_id::text, ra.repo_access)
                    FROM team_repository_access ra
                    WHERE ra.org_id = t.org_id AND ra.team_id = t.id), '{}'::jsonb)
                    AS "repositories!"
            FROM team t JOIN project p ON p.id = t.project_id
                LEFT JOIN team_template_version tv ON tv.id = t.template_version_id
                LEFT JOIN team_template tt ON tt.id = tv.template_id
                LEFT JOIN team_template_child tc ON tc.id = t.template_child_id
            WHERE ($1 OR ((t.visibility = 'organization' OR t.id = ANY($8))
                AND (p.visibility = 'organization' OR p.id = ANY($7))))
              AND ($2 OR t.archived_at IS NULL)
              AND ($3::uuid IS NULL OR t.project_id = $3)
              AND ($4::uuid IS NULL OR t.parent_team_id = $4)
              AND ($5::uuid IS NULL OR t.id < $5)
            ORDER BY t.id DESC
            LIMIT $6
            "#,
            filter.sight.all,
            filter.include_archived,
            filter.project_id,
            filter.parent_team_id,
            before,
            limit,
            &filter.sight.projects,
            &filter.sight.teams,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn update_team(
        &mut self,
        id: Uuid,
        changes: &TeamChanges<'_>,
    ) -> Result<Option<TeamRow>, Error> {
        let (set_pin, pin) = match changes.harness_version_pin {
            Some(pin) => (true, pin),
            None => (false, None),
        };
        let (set_target, worker, pool) = match changes.target {
            Some((worker, pool)) => (true, worker, pool),
            None => (false, None, None),
        };
        let updated = sqlx::query!(
            r#"
            UPDATE team SET
                name = COALESCE($2, name),
                purpose = COALESCE($3, purpose),
                harness = COALESCE($4, harness),
                harness_version_pin = CASE WHEN $5 THEN $6 ELSE harness_version_pin END,
                disciplines = COALESCE($7, disciplines),
                instructions = COALESCE($8, instructions),
                repo_access = COALESCE($9, repo_access),
                target_worker_id = CASE WHEN $10 THEN $11 ELSE target_worker_id END,
                target_pool = CASE WHEN $10 THEN $12 ELSE target_pool END,
                responsible_member_id = COALESCE($13, responsible_member_id),
                visibility = COALESCE($14, visibility),
                settings = COALESCE($15, settings),
                updated_at = now()
            WHERE id = $1
            "#,
            id,
            changes.name,
            changes.purpose,
            changes.harness,
            set_pin,
            pin,
            changes.disciplines,
            changes.instructions,
            changes.repo_access,
            set_target,
            worker,
            pool,
            changes.responsible_member_id,
            changes.visibility,
            changes.settings,
        )
        .execute(self.conn())
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(None);
        }
        self.team_row(id).await.map(Some)
    }

    /// Locks a team and the ancestors of its new parent in id order, so concurrent moves
    /// cannot each pass the tree check and still form a cycle together.
    pub async fn lock_team_chain(
        &mut self,
        id: Uuid,
        new_parent: Option<Uuid>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            WITH RECURSIVE up AS (
                SELECT id, parent_team_id, 1 AS n FROM team WHERE id = $2
                UNION ALL
                SELECT t.id, t.parent_team_id, up.n + 1 FROM team t JOIN up ON t.id = up.parent_team_id
                WHERE up.n < 32
            )
            SELECT t.id FROM team t
            WHERE t.id = $1 OR t.id IN (SELECT id FROM up)
            ORDER BY t.id
            FOR UPDATE OF t
            "#,
            id,
            new_parent,
        )
        .fetch_all(self.conn())
        .await
        .map(drop)
    }

    /// Moves a team under another team, or under a member at the top of the chart.
    pub async fn move_team(
        &mut self,
        id: Uuid,
        parent_team_id: Option<Uuid>,
        reports_to_member_id: Option<Uuid>,
    ) -> Result<Option<TeamRow>, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE team SET parent_team_id = $2, reports_to_member_id = $3, updated_at = now()
            WHERE id = $1
            "#,
            id,
            parent_team_id,
            reports_to_member_id,
        )
        .execute(self.conn())
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(None);
        }
        self.team_row(id).await.map(Some)
    }

    /// Archives a team and its agents.
    pub async fn archive_team(&mut self, id: Uuid) -> Result<Option<TeamRow>, Error> {
        let updated = sqlx::query!(
            "UPDATE team SET archived_at = coalesce(archived_at, now()), updated_at = now() WHERE id = $1",
            id,
        )
        .execute(self.conn())
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(None);
        }
        sqlx::query!(
            "UPDATE agent SET archived_at = coalesce(archived_at, now()), updated_at = now() WHERE team_id = $1",
            id,
        )
        .execute(self.conn())
        .await?;
        self.team_row(id).await.map(Some)
    }

    /// Teams that report to a team and are not archived.
    pub async fn count_active_subteams(&mut self, team_id: Uuid) -> Result<i64, Error> {
        sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM team WHERE parent_team_id = $1 AND archived_at IS NULL"#,
            team_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Raises a team's configuration revision and returns the new one.
    pub async fn bump_team_revision(&mut self, team_id: Uuid) -> Result<i64, Error> {
        sqlx::query_scalar!(
            "UPDATE team SET config_revision = config_revision + 1, updated_at = now() WHERE id = $1 RETURNING config_revision",
            team_id,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn insert_team_revision(
        &mut self,
        team_id: Uuid,
        revision: i64,
        snapshot: &Value,
        author_member_id: Option<Uuid>,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO team_revision (id, org_id, team_id, revision, snapshot, author_member_id)
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
            Uuid::now_v7(),
            org_id,
            team_id,
            revision,
            snapshot,
            author_member_id,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// Replaces a team's grants.
    pub async fn replace_team_grants(
        &mut self,
        team_id: Uuid,
        grants: &[(String, String)],
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!("DELETE FROM team_grant WHERE team_id = $1", team_id)
            .execute(self.conn())
            .await?;
        for (capability, scope) in grants {
            sqlx::query!(
                r#"
                INSERT INTO team_grant (id, org_id, team_id, capability, scope)
                VALUES ($1, $2, $3, $4, $5)
                "#,
                Uuid::now_v7(),
                org_id,
                team_id,
                capability,
                scope,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    pub async fn team_grants(&mut self, team_ids: &[Uuid]) -> Result<Vec<TeamGrantRow>, Error> {
        sqlx::query_as!(
            TeamGrantRow,
            r#"
            SELECT team_id, capability, scope FROM team_grant
            WHERE team_id = ANY($1) ORDER BY team_id, capability, scope
            "#,
            team_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn insert_agent(&mut self, new: &NewAgent<'_>) -> Result<AgentRow, Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO agent (
                id, org_id, team_id, kind, name, handle, avatar_seed, role_description,
                instructions, model, effort, tools, repo_access, position
            )
            VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13,
                (SELECT coalesce(max(position) + 1, 0) FROM agent WHERE team_id = $3)
            )
            "#,
            new.id,
            org_id,
            new.team_id,
            new.kind,
            new.name,
            new.handle,
            new.avatar_seed,
            new.role_description,
            new.instructions,
            new.model,
            new.effort,
            new.tools,
            new.repo_access,
        )
        .execute(self.conn())
        .await?;
        self.agent_row(new.id).await
    }

    async fn agent_row(&mut self, id: Uuid) -> Result<AgentRow, Error> {
        sqlx::query_as!(
            AgentRow,
            r#"
            SELECT id, team_id, kind, name, handle, avatar_seed, role_description, instructions,
                model, effort, tools, repo_access, position, created_at, updated_at, archived_at,
                COALESCE((SELECT jsonb_object_agg(ra.repository_id::text, ra.repo_access)
                    FROM agent_repository_access ra
                    WHERE ra.org_id = agent.org_id AND ra.agent_id = agent.id), '{}'::jsonb)
                    AS "repositories!"
            FROM agent WHERE id = $1
            "#,
            id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Replaces a team's per-repository access (TEAM-20): the rows given become its only ones.
    pub async fn set_team_repository_access(
        &mut self,
        team_id: Uuid,
        project_id: Uuid,
        access: &[(Uuid, &str)],
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            "DELETE FROM team_repository_access WHERE team_id = $1",
            team_id,
        )
        .execute(self.conn())
        .await?;
        for (repository_id, repo_access) in access {
            sqlx::query!(
                r#"
                INSERT INTO team_repository_access (id, org_id, project_id, team_id, repository_id,
                    repo_access)
                VALUES ($1, $2, $3, $4, $5, $6)
                "#,
                Uuid::now_v7(),
                org_id,
                project_id,
                team_id,
                repository_id,
                repo_access,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// Replaces an agent's per-repository access (TEAM-20): the rows given become its only ones.
    pub async fn set_agent_repository_access(
        &mut self,
        agent_id: Uuid,
        team_id: Uuid,
        project_id: Uuid,
        access: &[(Uuid, &str)],
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            "DELETE FROM agent_repository_access WHERE agent_id = $1",
            agent_id,
        )
        .execute(self.conn())
        .await?;
        for (repository_id, repo_access) in access {
            sqlx::query!(
                r#"
                INSERT INTO agent_repository_access (id, org_id, project_id, team_id, agent_id,
                    repository_id, repo_access)
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
                Uuid::now_v7(),
                org_id,
                project_id,
                team_id,
                agent_id,
                repository_id,
                repo_access,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// An agent whose team the caller may see.
    pub async fn get_agent(&mut self, id: Uuid, sight: &Sight) -> Result<Option<AgentRow>, Error> {
        sqlx::query_as!(
            AgentRow,
            r#"
            SELECT a.id, a.team_id, a.kind, a.name, a.handle, a.avatar_seed, a.role_description,
                a.instructions, a.model, a.effort, a.tools, a.repo_access, a.position,
                a.created_at, a.updated_at, a.archived_at,
                COALESCE((SELECT jsonb_object_agg(ra.repository_id::text, ra.repo_access)
                    FROM agent_repository_access ra
                    WHERE ra.org_id = a.org_id AND ra.agent_id = a.id), '{}'::jsonb)
                    AS "repositories!"
            FROM agent a
            JOIN team t ON t.id = a.team_id
            JOIN project p ON p.id = t.project_id
            WHERE a.id = $1
              AND ($2 OR ((t.visibility = 'organization' OR t.id = ANY($4))
                AND (p.visibility = 'organization' OR p.id = ANY($3))))
            "#,
            id,
            sight.all,
            &sight.projects,
            &sight.teams,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The agents of teams, leads first and then by position.
    pub async fn list_agents(
        &mut self,
        team_ids: &[Uuid],
        include_archived: bool,
    ) -> Result<Vec<AgentRow>, Error> {
        sqlx::query_as!(
            AgentRow,
            r#"
            SELECT id, team_id, kind, name, handle, avatar_seed, role_description, instructions,
                model, effort, tools, repo_access, position, created_at, updated_at, archived_at,
                COALESCE((SELECT jsonb_object_agg(ra.repository_id::text, ra.repo_access)
                    FROM agent_repository_access ra
                    WHERE ra.org_id = agent.org_id AND ra.agent_id = agent.id), '{}'::jsonb)
                    AS "repositories!"
            FROM agent
            WHERE team_id = ANY($1) AND ($2 OR archived_at IS NULL)
            ORDER BY team_id, (kind <> 'lead'), position, id
            "#,
            team_ids,
            include_archived,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn update_agent(
        &mut self,
        id: Uuid,
        changes: &AgentChanges<'_>,
    ) -> Result<Option<AgentRow>, Error> {
        let (set_model, model) = match changes.model {
            Some(model) => (true, model),
            None => (false, None),
        };
        let (set_effort, effort) = match changes.effort {
            Some(effort) => (true, effort),
            None => (false, None),
        };
        let (set_tools, tools) = match changes.tools {
            Some(tools) => (true, tools),
            None => (false, None),
        };
        let (set_access, access) = match changes.repo_access {
            Some(access) => (true, access),
            None => (false, None),
        };
        let updated = sqlx::query!(
            r#"
            UPDATE agent SET
                name = COALESCE($2, name),
                role_description = COALESCE($3, role_description),
                instructions = COALESCE($4, instructions),
                model = CASE WHEN $5 THEN $6 ELSE model END,
                effort = CASE WHEN $7 THEN $8 ELSE effort END,
                tools = CASE WHEN $9 THEN $10 ELSE tools END,
                repo_access = CASE WHEN $11 THEN $12 ELSE repo_access END,
                position = COALESCE($13, position),
                updated_at = now()
            WHERE id = $1
            "#,
            id,
            changes.name,
            changes.role_description,
            changes.instructions,
            set_model,
            model,
            set_effort,
            effort,
            set_tools,
            tools,
            set_access,
            access,
            changes.position,
        )
        .execute(self.conn())
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(None);
        }
        self.agent_row(id).await.map(Some)
    }

    pub async fn archive_agent(&mut self, id: Uuid) -> Result<Option<AgentRow>, Error> {
        let updated = sqlx::query!(
            "UPDATE agent SET archived_at = coalesce(archived_at, now()), updated_at = now() WHERE id = $1",
            id,
        )
        .execute(self.conn())
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(None);
        }
        self.agent_row(id).await.map(Some)
    }

    /// Whether a worker of the organization has this id.
    pub async fn worker_exists(&mut self, id: Uuid) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM worker WHERE id = $1) AS "exists!""#,
            id
        )
        .fetch_one(self.conn())
        .await
    }

    /// Whether the member with this id is active: none when the organization has no such
    /// member, false when they are deactivated.
    pub async fn member_active(&mut self, id: Uuid) -> Result<Option<bool>, Error> {
        sqlx::query_scalar!(
            r#"SELECT deactivated_at IS NULL AS "active!" FROM member WHERE id = $1"#,
            id
        )
        .fetch_optional(self.conn())
        .await
    }
}
