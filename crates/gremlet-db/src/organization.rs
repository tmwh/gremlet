use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizationRow {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub issue_prefix: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRow {
    pub id: Uuid,
    pub user_id: Uuid,
    pub role: String,
    pub deactivated_at: Option<OffsetDateTime>,
}

/// A member as colleagues see them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColleagueRow {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub role: String,
    pub deactivated_at: Option<OffsetDateTime>,
}

impl Tenant {
    /// The organization's members with their display names, by name; deactivated ones only
    /// when asked.
    pub async fn list_members(
        &mut self,
        include_deactivated: bool,
    ) -> Result<Vec<ColleagueRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ColleagueRow,
            r#"
            SELECT m.id, u.name, u.email, m.role, m.deactivated_at
            FROM member m
            JOIN app_user u ON u.id = m.user_id
            WHERE m.org_id = $1 AND ($2 OR m.deactivated_at IS NULL)
            ORDER BY lower(u.name), m.id
            "#,
            org_id,
            include_deactivated,
        )
        .fetch_all(self.conn())
        .await
    }

    /// One member with their display name and email, deactivated or not.
    pub async fn colleague(&mut self, member_id: Uuid) -> Result<Option<ColleagueRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ColleagueRow,
            r#"
            SELECT m.id, u.name, u.email, m.role, m.deactivated_at
            FROM member m
            JOIN app_user u ON u.id = m.user_id
            WHERE m.org_id = $1 AND m.id = $2
            "#,
            org_id,
            member_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn organization(&mut self) -> Result<Option<OrganizationRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            OrganizationRow,
            "SELECT id, slug, name, issue_prefix, created_at FROM organization WHERE id = $1",
            org_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn member_by_id(&mut self, member_id: Uuid) -> Result<Option<MemberRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            MemberRow,
            "SELECT id, user_id, role, deactivated_at FROM member WHERE org_id = $1 AND id = $2",
            org_id,
            member_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The person's membership in this organization, unless it is deactivated.
    pub async fn member_by_user(&mut self, user_id: Uuid) -> Result<Option<MemberRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            MemberRow,
            "SELECT id, user_id, role, deactivated_at FROM member
             WHERE org_id = $1 AND user_id = $2 AND deactivated_at IS NULL",
            org_id,
            user_id,
        )
        .fetch_optional(self.conn())
        .await
    }
}
