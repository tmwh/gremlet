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
}

impl Tenant {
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
            "SELECT id, user_id, role FROM member WHERE org_id = $1 AND id = $2",
            org_id,
            member_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn member_by_user(&mut self, user_id: Uuid) -> Result<Option<MemberRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            MemberRow,
            "SELECT id, user_id, role FROM member WHERE org_id = $1 AND user_id = $2",
            org_id,
            user_id,
        )
        .fetch_optional(self.conn())
        .await
    }
}
