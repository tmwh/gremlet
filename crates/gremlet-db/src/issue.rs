use serde_json::Value;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{Error, Sight, Tenant};

/// The name of the issue tree trigger's refusal, if `error` is one.
pub fn issue_tree_violation(error: &Error) -> Option<String> {
    let database = error.as_database_error()?;
    (database.code().as_deref() == Some("23514") && database.message().starts_with("issue tree: "))
        .then(|| {
            database
                .message()
                .trim_start_matches("issue tree: ")
                .to_owned()
        })
}

/// An issue as one member sees it: the unread counts are theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub project_key: String,
    pub number: i64,
    pub title: String,
    pub description: String,
    pub status: String,
    pub priority: String,
    pub assignee_team_id: Option<Uuid>,
    pub assignee_member_id: Option<Uuid>,
    pub parent_issue_id: Option<Uuid>,
    pub due_date: Option<Date>,
    pub labels: Vec<String>,
    pub responsible_member_id: Uuid,
    pub created_by_member_id: Option<Uuid>,
    pub created_by_agent_id: Option<Uuid>,
    pub unread_comments: i64,
    pub unread_mentions: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub closed_at: Option<OffsetDateTime>,
    pub archived_at: Option<OffsetDateTime>,
    /// The model this issue's run uses, instead of the team lead's. Null: the team's.
    pub model: Option<String>,
    /// The effort this issue's run uses, instead of the team lead's. Null: the team's.
    pub effort: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewIssue<'a> {
    pub id: Uuid,
    pub project_id: Uuid,
    pub title: &'a str,
    pub description: &'a str,
    pub status: &'a str,
    pub closed: bool,
    pub priority: &'a str,
    pub assignee_team_id: Option<Uuid>,
    pub assignee_member_id: Option<Uuid>,
    pub parent_issue_id: Option<Uuid>,
    pub due_date: Option<Date>,
    pub responsible_member_id: Uuid,
    pub created_by_member_id: Option<Uuid>,
    pub created_by_agent_id: Option<Uuid>,
    /// The key its creator made up for it, unique in the organization.
    pub client_key: Option<&'a str>,
}

/// The issue a client key was used for, and who created it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyedIssueRow {
    pub id: Uuid,
    pub created_by_member_id: Option<Uuid>,
    pub created_by_agent_id: Option<Uuid>,
}

/// Fields of an issue to change. A `None` leaves a field as it is; `Some(None)` clears one
/// that can be empty. `assignee` replaces the team and the member together.
#[derive(Debug, Clone, Default)]
pub struct IssueChanges<'a> {
    pub title: Option<&'a str>,
    pub description: Option<&'a str>,
    /// The new status and whether it is a closed one.
    pub status: Option<(&'a str, bool)>,
    pub priority: Option<&'a str>,
    pub assignee: Option<(Option<Uuid>, Option<Uuid>)>,
    pub parent_issue_id: Option<Option<Uuid>>,
    pub due_date: Option<Option<Date>>,
}

/// Which issues to list, as seen by `viewer`.
#[derive(Debug, Clone, Default)]
pub struct IssueFilter<'a> {
    pub viewer: Uuid,
    pub sight: Sight,
    pub project_id: Option<Uuid>,
    pub assignee_team_id: Option<Uuid>,
    pub assignee_member_id: Option<Uuid>,
    pub responsible_member_id: Option<Uuid>,
    pub parent_issue_id: Option<Uuid>,
    pub statuses: Option<&'a [String]>,
    pub priority: Option<&'a str>,
    pub label: Option<&'a str>,
    pub unread: bool,
    pub include_archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRelationRow {
    pub issue_id: Uuid,
    pub related_issue_id: Uuid,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub author_member_id: Option<Uuid>,
    pub author_agent_id: Option<Uuid>,
    pub body: String,
    pub delivery: String,
    pub delivery_state: String,
    pub client_key: Option<String>,
    pub mentions: Vec<Uuid>,
    pub created_at: OffsetDateTime,
    pub edited_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct NewComment<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub author_member_id: Option<Uuid>,
    /// The agent who wrote it, for a team's comment. Exactly one author is set.
    pub author_agent_id: Option<Uuid>,
    pub body: &'a str,
    pub delivery: &'a str,
    pub client_key: Option<&'a str>,
    pub mentions: &'a [Uuid],
}

impl Tenant {
    /// Inserts an issue with the next number of its project and records its key.
    /// The issue created with a client key, if there is one.
    /// Waits until no other transaction is creating `what` (an issue, a comment) with this
    /// client key in the organization, and holds the key until this one ends. Two sends that
    /// overlap with one key then run one after the other, so the second finds what the first
    /// made instead of failing on the key's unique index.
    pub async fn lock_client_key(&mut self, what: &str, client_key: &str) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('gremlet.client_key:' || $1 || ':' || $2::uuid::text || ':' || $3, 0))",
            what,
            org_id,
            client_key,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn issue_by_client_key(
        &mut self,
        client_key: &str,
    ) -> Result<Option<KeyedIssueRow>, Error> {
        sqlx::query_as!(
            KeyedIssueRow,
            "SELECT id, created_by_member_id, created_by_agent_id FROM issue WHERE client_key = $1",
            client_key,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn insert_issue(&mut self, new: &NewIssue<'_>) -> Result<IssueRow, Error> {
        let org_id = self.org_id;
        let number = sqlx::query_scalar!(
            r#"
            UPDATE project SET next_issue_number = next_issue_number + 1
            WHERE id = $1
            RETURNING next_issue_number - 1 AS "number!"
            "#,
            new.project_id,
        )
        .fetch_one(self.conn())
        .await?;
        sqlx::query!(
            r#"
            INSERT INTO issue (
                id, org_id, project_id, number, title, description, status, priority,
                assignee_team_id, assignee_member_id, parent_issue_id, due_date,
                responsible_member_id, created_by_member_id, created_by_agent_id, closed_at,
                client_key
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15,
                    CASE WHEN $16 THEN now() END, $17)
            "#,
            new.id,
            org_id,
            new.project_id,
            number,
            new.title,
            new.description,
            new.status,
            new.priority,
            new.assignee_team_id,
            new.assignee_member_id,
            new.parent_issue_id,
            new.due_date,
            new.responsible_member_id,
            new.created_by_member_id,
            new.created_by_agent_id,
            new.closed,
            new.client_key,
        )
        .execute(self.conn())
        .await?;
        self.insert_issue_key(new.id, new.project_id, number)
            .await?;
        Ok(self
            .get_issue(new.id, new.responsible_member_id, &Sight::all())
            .await?
            .expect("the issue just inserted is visible"))
    }

    async fn insert_issue_key(
        &mut self,
        issue_id: Uuid,
        project_id: Uuid,
        number: i64,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            "INSERT INTO issue_key (id, org_id, issue_id, project_id, number) VALUES ($1, $2, $3, $4, $5)",
            Uuid::now_v7(),
            org_id,
            issue_id,
            project_id,
            number,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// The issue a key has ever named: the key's project, current or retired, and its number.
    pub async fn issue_id_by_key(&mut self, key: &str, number: i64) -> Result<Option<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT ik.issue_id FROM project_key pk
            JOIN issue_key ik ON ik.project_id = pk.project_id
            WHERE pk.key = $1 AND ik.number = $2
            "#,
            key,
            number,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// An issue the caller may see, with `viewer`'s unread counts.
    pub async fn get_issue(
        &mut self,
        id: Uuid,
        viewer: Uuid,
        sight: &Sight,
    ) -> Result<Option<IssueRow>, Error> {
        sqlx::query_as!(
            IssueRow,
            r#"
            SELECT
                i.id, i.project_id, p.key AS project_key, i.number, i.title, i.description,
                i.status, i.priority, i.assignee_team_id, i.assignee_member_id, i.parent_issue_id,
                i.due_date,
                array(
                    SELECT l.name FROM issue_label il JOIN label l ON l.id = il.label_id
                    WHERE il.issue_id = i.id ORDER BY lower(l.name)
                ) AS "labels!",
                i.responsible_member_id, i.created_by_member_id, i.created_by_agent_id,
                (
                    SELECT count(*) FROM comment c
                    WHERE c.issue_id = i.id AND c.delivery_state <> 'canceled'
                      AND c.author_member_id IS DISTINCT FROM $1
                      AND c.created_at > coalesce(
                          (SELECT s.last_read_at FROM issue_read_state s
                           WHERE s.issue_id = i.id AND s.member_id = $1), '-infinity')
                ) AS "unread_comments!",
                (
                    SELECT count(*) FROM comment_mention cm JOIN comment c ON c.id = cm.comment_id
                    WHERE c.issue_id = i.id AND cm.member_id = $1 AND c.delivery_state <> 'canceled'
                      AND c.author_member_id IS DISTINCT FROM $1
                      AND c.created_at > coalesce(
                          (SELECT s.last_read_at FROM issue_read_state s
                           WHERE s.issue_id = i.id AND s.member_id = $1), '-infinity')
                ) AS "unread_mentions!",
                i.created_at, i.updated_at, i.closed_at, i.archived_at, i.model, i.effort
            FROM issue i JOIN project p ON p.id = i.project_id
            WHERE i.id = $2 AND ($3 OR p.visibility = 'organization' OR p.id = ANY($4))
            "#,
            viewer,
            id,
            sight.all,
            &sight.projects,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Issues, newest first, after a keyset cursor on the id.
    pub async fn list_issues(
        &mut self,
        filter: &IssueFilter<'_>,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<IssueRow>, Error> {
        sqlx::query_as!(
            IssueRow,
            r#"
            SELECT
                i.id, i.project_id, p.key AS project_key, i.number, i.title, i.description,
                i.status, i.priority, i.assignee_team_id, i.assignee_member_id, i.parent_issue_id,
                i.due_date,
                array(
                    SELECT l.name FROM issue_label il JOIN label l ON l.id = il.label_id
                    WHERE il.issue_id = i.id ORDER BY lower(l.name)
                ) AS "labels!",
                i.responsible_member_id, i.created_by_member_id, i.created_by_agent_id,
                (
                    SELECT count(*) FROM comment c
                    WHERE c.issue_id = i.id AND c.delivery_state <> 'canceled'
                      AND c.author_member_id IS DISTINCT FROM $1
                      AND c.created_at > coalesce(
                          (SELECT s.last_read_at FROM issue_read_state s
                           WHERE s.issue_id = i.id AND s.member_id = $1), '-infinity')
                ) AS "unread_comments!",
                (
                    SELECT count(*) FROM comment_mention cm JOIN comment c ON c.id = cm.comment_id
                    WHERE c.issue_id = i.id AND cm.member_id = $1 AND c.delivery_state <> 'canceled'
                      AND c.author_member_id IS DISTINCT FROM $1
                      AND c.created_at > coalesce(
                          (SELECT s.last_read_at FROM issue_read_state s
                           WHERE s.issue_id = i.id AND s.member_id = $1), '-infinity')
                ) AS "unread_mentions!",
                i.created_at, i.updated_at, i.closed_at, i.archived_at, i.model, i.effort
            FROM issue i JOIN project p ON p.id = i.project_id
            WHERE ($2 OR p.visibility = 'organization' OR p.id = ANY($15))
              AND ($3 OR i.archived_at IS NULL)
              AND ($4::uuid IS NULL OR i.project_id = $4)
              AND ($5::uuid IS NULL OR i.assignee_team_id = $5)
              AND ($6::uuid IS NULL OR i.assignee_member_id = $6)
              AND ($7::uuid IS NULL OR i.responsible_member_id = $7)
              AND ($8::uuid IS NULL OR i.parent_issue_id = $8)
              AND ($9::text[] IS NULL OR i.status = ANY($9))
              AND ($10::text IS NULL OR i.priority = $10)
              AND ($11::text IS NULL OR EXISTS (
                    SELECT 1 FROM issue_label il JOIN label l ON l.id = il.label_id
                    WHERE il.issue_id = i.id AND lower(l.name) = lower($11)))
              AND (NOT $12 OR EXISTS (
                    SELECT 1 FROM comment c
                    WHERE c.issue_id = i.id AND c.delivery_state <> 'canceled'
                      AND c.author_member_id IS DISTINCT FROM $1
                      AND c.created_at > coalesce(
                          (SELECT s.last_read_at FROM issue_read_state s
                           WHERE s.issue_id = i.id AND s.member_id = $1), '-infinity')))
              AND ($13::uuid IS NULL OR i.id < $13)
            ORDER BY i.id DESC
            LIMIT $14
            "#,
            filter.viewer,
            filter.sight.all,
            filter.include_archived,
            filter.project_id,
            filter.assignee_team_id,
            filter.assignee_member_id,
            filter.responsible_member_id,
            filter.parent_issue_id,
            filter.statuses,
            filter.priority,
            filter.label,
            filter.unread,
            before,
            limit,
            &filter.sight.projects,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn update_issue(
        &mut self,
        id: Uuid,
        changes: &IssueChanges<'_>,
    ) -> Result<bool, Error> {
        let (status, closed) = match changes.status {
            Some((status, closed)) => (Some(status), closed),
            None => (None, false),
        };
        let (set_assignee, team, member) = match changes.assignee {
            Some((team, member)) => (true, team, member),
            None => (false, None, None),
        };
        let (set_parent, parent) = match changes.parent_issue_id {
            Some(parent) => (true, parent),
            None => (false, None),
        };
        let (set_due, due) = match changes.due_date {
            Some(due) => (true, due),
            None => (false, None),
        };
        let updated = sqlx::query!(
            r#"
            UPDATE issue SET
                title = COALESCE($2, title),
                description = COALESCE($3, description),
                status = COALESCE($4, status),
                closed_at = CASE
                    WHEN $4::text IS NULL THEN closed_at
                    WHEN $5 THEN coalesce(closed_at, now())
                    ELSE NULL END,
                priority = COALESCE($6, priority),
                assignee_team_id = CASE WHEN $7 THEN $8 ELSE assignee_team_id END,
                assignee_member_id = CASE WHEN $7 THEN $9 ELSE assignee_member_id END,
                parent_issue_id = CASE WHEN $10 THEN $11 ELSE parent_issue_id END,
                due_date = CASE WHEN $12 THEN $13 ELSE due_date END,
                updated_at = now()
            WHERE id = $1
            "#,
            id,
            changes.title,
            changes.description,
            status,
            closed,
            changes.priority,
            set_assignee,
            team,
            member,
            set_parent,
            parent,
            set_due,
            due,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// The model and effort one issue's run uses instead of the team lead's (AGT-6), which
    /// decide which credential can pay for the run.
    pub async fn issue_run_model(
        &mut self,
        id: Uuid,
    ) -> Result<(Option<String>, Option<String>), Error> {
        let row = sqlx::query!("SELECT model, effort FROM issue WHERE id = $1", id)
            .fetch_optional(self.conn())
            .await?;
        Ok(row
            .map(|row| (row.model, row.effort))
            .unwrap_or((None, None)))
    }

    /// Sets the model and effort one issue's run uses, instead of the team lead's (AGT-6). Both
    /// null clears the override: the issue runs on the team's own again.
    pub async fn set_issue_model(
        &mut self,
        id: Uuid,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE issue SET model = $2, effort = $3, updated_at = now()
            WHERE id = $1
            "#,
            id,
            model,
            effort,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// Moves an issue to another project: a number from that project's counter, a new key row,
    /// and no team (a team works in its own project).
    pub async fn move_issue(&mut self, id: Uuid, project_id: Uuid) -> Result<(), Error> {
        let number = sqlx::query_scalar!(
            r#"
            UPDATE project SET next_issue_number = next_issue_number + 1
            WHERE id = $1
            RETURNING next_issue_number - 1 AS "number!"
            "#,
            project_id,
        )
        .fetch_one(self.conn())
        .await?;
        sqlx::query!(
            r#"
            UPDATE issue SET project_id = $2, number = $3, assignee_team_id = NULL, updated_at = now()
            WHERE id = $1
            "#,
            id,
            project_id,
            number,
        )
        .execute(self.conn())
        .await?;
        self.insert_issue_key(id, project_id, number).await
    }

    /// Unassigns the open issues assigned to a team and returns their ids.
    pub async fn unassign_open_issues_of_team(
        &mut self,
        team_id: Uuid,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            "UPDATE issue SET assignee_team_id = NULL, updated_at = now() WHERE assignee_team_id = $1 AND closed_at IS NULL RETURNING id",
            team_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Replaces an issue's labels by name, creating the ones that do not exist yet.
    pub async fn set_issue_labels(
        &mut self,
        issue_id: Uuid,
        names: &[String],
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!("DELETE FROM issue_label WHERE issue_id = $1", issue_id)
            .execute(self.conn())
            .await?;
        for name in names {
            sqlx::query!(
                "INSERT INTO label (id, org_id, name) VALUES ($1, $2, $3) ON CONFLICT (org_id, lower(name)) DO NOTHING",
                Uuid::now_v7(),
                org_id,
                name,
            )
            .execute(self.conn())
            .await?;
            sqlx::query!(
                r#"
                INSERT INTO issue_label (org_id, issue_id, label_id)
                SELECT $1, $2, id FROM label WHERE lower(name) = lower($3)
                ON CONFLICT DO NOTHING
                "#,
                org_id,
                issue_id,
                name,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    pub async fn list_labels(&mut self) -> Result<Vec<String>, Error> {
        sqlx::query_scalar!("SELECT name FROM label ORDER BY lower(name)")
            .fetch_all(self.conn())
            .await
    }

    pub async fn insert_issue_relation(
        &mut self,
        issue_id: Uuid,
        related_issue_id: Uuid,
        kind: &str,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO issue_relation (org_id, issue_id, related_issue_id, kind)
            VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING
            "#,
            org_id,
            issue_id,
            related_issue_id,
            kind,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    pub async fn delete_issue_relation(
        &mut self,
        issue_id: Uuid,
        related_issue_id: Uuid,
        kind: &str,
    ) -> Result<bool, Error> {
        let deleted = sqlx::query!(
            "DELETE FROM issue_relation WHERE issue_id = $1 AND related_issue_id = $2 AND kind = $3",
            issue_id,
            related_issue_id,
            kind,
        )
        .execute(self.conn())
        .await?;
        Ok(deleted.rows_affected() > 0)
    }

    /// The relations an issue takes part in, from either side.
    pub async fn issue_relations(
        &mut self,
        issue_ids: &[Uuid],
    ) -> Result<Vec<IssueRelationRow>, Error> {
        sqlx::query_as!(
            IssueRelationRow,
            r#"
            SELECT issue_id, related_issue_id, kind FROM issue_relation
            WHERE issue_id = ANY($1) OR related_issue_id = ANY($1)
            ORDER BY created_at, issue_id, related_issue_id
            "#,
            issue_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The keys of issues, by id, for showing relations.
    pub async fn issue_keys(
        &mut self,
        ids: &[Uuid],
        sight: &Sight,
    ) -> Result<Vec<(Uuid, String)>, Error> {
        let rows = sqlx::query!(
            r#"
            SELECT i.id, p.key || '-' || i.number AS "key!"
            FROM issue i JOIN project p ON p.id = i.project_id
            WHERE i.id = ANY($1) AND ($2 OR p.visibility = 'organization' OR p.id = ANY($3))
            "#,
            ids,
            sight.all,
            &sight.projects,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows.into_iter().map(|row| (row.id, row.key)).collect())
    }

    pub async fn insert_comment(&mut self, new: &NewComment<'_>) -> Result<CommentRow, Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO comment (id, org_id, issue_id, author_member_id, author_agent_id, body,
                delivery, client_key)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            new.id,
            org_id,
            new.issue_id,
            new.author_member_id,
            new.author_agent_id,
            new.body,
            new.delivery,
            new.client_key,
        )
        .execute(self.conn())
        .await?;
        for member in new.mentions {
            sqlx::query!(
                "INSERT INTO comment_mention (org_id, comment_id, member_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
                org_id,
                new.id,
                member,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(self
            .get_comment(new.id)
            .await?
            .expect("the comment just inserted is visible"))
    }

    pub async fn get_comment(&mut self, id: Uuid) -> Result<Option<CommentRow>, Error> {
        sqlx::query_as!(
            CommentRow,
            r#"
            SELECT c.id, c.issue_id, c.author_member_id, c.author_agent_id, c.body, c.delivery,
                c.delivery_state, c.client_key,
                array(SELECT cm.member_id FROM comment_mention cm WHERE cm.comment_id = c.id
                      ORDER BY cm.member_id) AS "mentions!",
                c.created_at, c.edited_at
            FROM comment c WHERE c.id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The comment a client key already created, if any.
    pub async fn comment_by_client_key(
        &mut self,
        client_key: &str,
    ) -> Result<Option<CommentRow>, Error> {
        let id = sqlx::query_scalar!("SELECT id FROM comment WHERE client_key = $1", client_key)
            .fetch_optional(self.conn())
            .await?;
        match id {
            Some(id) => self.get_comment(id).await,
            None => Ok(None),
        }
    }

    /// An issue's comments, oldest first, after a keyset cursor on the id.
    pub async fn list_comments(
        &mut self,
        issue_id: Uuid,
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<CommentRow>, Error> {
        sqlx::query_as!(
            CommentRow,
            r#"
            SELECT c.id, c.issue_id, c.author_member_id, c.author_agent_id, c.body, c.delivery,
                c.delivery_state, c.client_key,
                array(SELECT cm.member_id FROM comment_mention cm WHERE cm.comment_id = c.id
                      ORDER BY cm.member_id) AS "mentions!",
                c.created_at, c.edited_at
            FROM comment c
            WHERE c.issue_id = $1 AND ($2::uuid IS NULL OR c.id > $2)
            ORDER BY c.id
            LIMIT $3
            "#,
            issue_id,
            after,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Edits a comment that has not been taken yet. Returns whether it was still pending.
    pub async fn update_pending_comment(
        &mut self,
        id: Uuid,
        body: Option<&str>,
        delivery: Option<&str>,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE comment SET
                body = COALESCE($2, body),
                delivery = COALESCE($3, delivery),
                edited_at = CASE WHEN $2::text IS NULL THEN edited_at ELSE now() END
            WHERE id = $1 AND delivery_state = 'pending'
            "#,
            id,
            body,
            delivery,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// Withdraws a comment that has not been taken yet. Returns whether it was still pending.
    pub async fn cancel_pending_comment(&mut self, id: Uuid) -> Result<bool, Error> {
        let updated = sqlx::query!(
            "UPDATE comment SET delivery_state = 'canceled' WHERE id = $1 AND delivery_state = 'pending'",
            id,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// Marks everything on an issue read for a member, as of now.
    pub async fn mark_issue_read(&mut self, issue_id: Uuid, member_id: Uuid) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO issue_read_state (org_id, issue_id, member_id, last_read_at)
            VALUES ($1, $2, $3, clock_timestamp())
            ON CONFLICT (issue_id, member_id) DO UPDATE SET last_read_at = excluded.last_read_at
            "#,
            org_id,
            issue_id,
            member_id,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }
}

#[allow(dead_code)]
type Unused = Value;
