use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRow {
    pub id: Uuid,
    pub issue_prefix: String,
    pub number: i64,
    pub title: String,
    pub description: String,
    pub status: String,
    pub priority: String,
    pub responsible_member_id: Uuid,
    pub created_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct NewIssue<'a> {
    pub id: Uuid,
    pub title: &'a str,
    pub description: &'a str,
    pub status: &'a str,
    pub priority: &'a str,
    pub responsible_member_id: Uuid,
    pub created_by_member_id: Option<Uuid>,
}

impl Tenant {
    /// Inserts an issue with the organization's next number.
    pub async fn insert_issue(&mut self, new: &NewIssue<'_>) -> Result<IssueRow, Error> {
        let org_id = self.org_id;
        let allocated = sqlx::query!(
            r#"
            UPDATE organization
            SET next_issue_number = next_issue_number + 1
            WHERE id = $1
            RETURNING next_issue_number - 1 AS "number!", issue_prefix
            "#,
            org_id,
        )
        .fetch_one(self.conn())
        .await?;
        let row = sqlx::query!(
            r#"
            INSERT INTO issue (
                id, org_id, number, title, description, status, priority,
                responsible_member_id, created_by_member_id
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING created_at, updated_at
            "#,
            new.id,
            org_id,
            allocated.number,
            new.title,
            new.description,
            new.status,
            new.priority,
            new.responsible_member_id,
            new.created_by_member_id,
        )
        .fetch_one(self.conn())
        .await?;
        Ok(IssueRow {
            id: new.id,
            issue_prefix: allocated.issue_prefix,
            number: allocated.number,
            title: new.title.to_owned(),
            description: new.description.to_owned(),
            status: new.status.to_owned(),
            priority: new.priority.to_owned(),
            responsible_member_id: new.responsible_member_id,
            created_by_member_id: new.created_by_member_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    /// Issues that are not archived, newest first, after a keyset cursor on the number.
    pub async fn list_issues(
        &mut self,
        status: Option<&str>,
        before_number: Option<i64>,
        limit: i64,
    ) -> Result<Vec<IssueRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            IssueRow,
            r#"
            SELECT
                i.id, o.issue_prefix, i.number, i.title, i.description, i.status, i.priority,
                i.responsible_member_id, i.created_by_member_id, i.created_at, i.updated_at
            FROM issue i
            JOIN organization o ON o.id = i.org_id
            WHERE i.org_id = $1
              AND i.archived_at IS NULL
              AND ($2::text IS NULL OR i.status = $2)
              AND ($3::bigint IS NULL OR i.number < $3)
            ORDER BY i.number DESC
            LIMIT $4
            "#,
            org_id,
            status,
            before_number,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }
}
