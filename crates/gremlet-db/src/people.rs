//! People (TMW-158): deactivating members, what a member is responsible for, and password reset
//! links.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::system::System;
use crate::{Db, Error, Tenant};

/// One organization a person belongs to, read across organizations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonMembershipRow {
    pub org_id: Uuid,
    pub member_id: Uuid,
    pub role: String,
    pub deactivated: bool,
}

/// Something a member is responsible for, by id and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedRow {
    pub id: Uuid,
    pub name: String,
}

/// An open issue a member is responsible for or assigned to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponsibleIssueRow {
    pub id: Uuid,
    pub number: i64,
    pub title: String,
    pub responsible: bool,
    pub assigned: bool,
}

/// A hiring policy that names a member as its approver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApproverPolicyRow {
    pub id: Uuid,
    pub scope_type: String,
    pub scope_id: Uuid,
}

/// A pending approval that waits on a member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingApprovalRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub summary: String,
}

/// A new password reset link.
#[derive(Debug, Clone)]
pub struct NewPasswordReset<'a> {
    pub id: Uuid,
    pub user_id: Uuid,
    pub token_hash: &'a [u8],
    pub created_by_member_id: Uuid,
    pub expires_at: OffsetDateTime,
}

/// A password reset link that was used: whose, and where it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedPasswordReset {
    pub user_id: Uuid,
    pub org_id: Uuid,
}

impl Tenant {
    /// The person's memberships in every organization. The tenant policy shows only this
    /// organization's members, so this reads through the policy that shows a person their own
    /// memberships, naming the person for these statements only.
    pub async fn person_memberships(
        &mut self,
        user_id: Uuid,
    ) -> Result<Vec<PersonMembershipRow>, Error> {
        let previous: Option<String> =
            sqlx::query_scalar("SELECT current_setting('gremlet.user_id', true)")
                .fetch_one(self.conn())
                .await?;
        sqlx::query("SELECT set_config('gremlet.user_id', $1, true)")
            .bind(user_id.to_string())
            .execute(self.conn())
            .await?;
        let rows = sqlx::query_as!(
            PersonMembershipRow,
            r#"
            SELECT org_id, id AS member_id, role, deactivated_at IS NOT NULL AS "deactivated!"
            FROM member
            WHERE user_id = $1
            ORDER BY org_id
            "#,
            user_id,
        )
        .fetch_all(self.conn())
        .await;
        sqlx::query("SELECT set_config('gremlet.user_id', $1, true)")
            .bind(previous.unwrap_or_default())
            .execute(self.conn())
            .await?;
        rows
    }

    /// How many owners of the organization are not deactivated, locking them, so two owners
    /// deactivating each other at once cannot leave none.
    pub async fn active_owner_count(&mut self) -> Result<i64, Error> {
        let org_id = self.org_id;
        sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM (
                SELECT 1 FROM member
                WHERE org_id = $1 AND role = 'owner' AND deactivated_at IS NULL
                FOR UPDATE
            ) owners
            "#,
            org_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Deactivates a member, or reactivates one with `by` none. Returns whether it changed.
    pub async fn set_member_deactivated(
        &mut self,
        member_id: Uuid,
        by: Option<Uuid>,
    ) -> Result<bool, Error> {
        let org_id = self.org_id;
        let changed = sqlx::query!(
            r#"
            UPDATE member
            SET deactivated_at = CASE WHEN $3::uuid IS NULL THEN NULL ELSE now() END,
                deactivated_by_member_id = $3
            WHERE org_id = $1 AND id = $2 AND (deactivated_at IS NULL) = ($3::uuid IS NOT NULL)
            "#,
            org_id,
            member_id,
            by,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Revokes the person's live sessions. A session serves every organization of the person,
    /// so this is for a person who has no other organization left.
    pub async fn revoke_person_sessions(&mut self, user_id: Uuid) -> Result<u64, Error> {
        Ok(sqlx::query!(
            "UPDATE client_session SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
            user_id,
        )
        .execute(self.conn())
        .await?
        .rows_affected())
    }

    /// The teams a member is responsible for.
    pub async fn teams_responsible_to(&mut self, member_id: Uuid) -> Result<Vec<NamedRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            NamedRow,
            r#"
            SELECT id, name FROM team
            WHERE org_id = $1 AND responsible_member_id = $2 AND archived_at IS NULL
            ORDER BY lower(name), id
            "#,
            org_id,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The teams that report to a member.
    pub async fn teams_reporting_to(&mut self, member_id: Uuid) -> Result<Vec<NamedRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            NamedRow,
            r#"
            SELECT id, name FROM team
            WHERE org_id = $1 AND reports_to_member_id = $2 AND archived_at IS NULL
            ORDER BY lower(name), id
            "#,
            org_id,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The open issues a member is responsible for or assigned to.
    pub async fn issues_of_member(
        &mut self,
        member_id: Uuid,
    ) -> Result<Vec<ResponsibleIssueRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ResponsibleIssueRow,
            r#"
            SELECT id, number, title,
                responsible_member_id = $2 AS "responsible!",
                coalesce(assignee_member_id = $2, false) AS "assigned!"
            FROM issue
            WHERE org_id = $1 AND archived_at IS NULL AND status NOT IN ('done', 'canceled')
              AND (responsible_member_id = $2 OR assignee_member_id = $2)
            ORDER BY number
            "#,
            org_id,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// How many runs that have not ended a member is responsible for.
    pub async fn live_runs_of_member(&mut self, member_id: Uuid) -> Result<i64, Error> {
        let org_id = self.org_id;
        sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM run
            WHERE org_id = $1 AND responsible_member_id = $2 AND state <> 'ended'
            "#,
            org_id,
            member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The member's personal workers.
    pub async fn personal_workers_of(&mut self, member_id: Uuid) -> Result<Vec<NamedRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            NamedRow,
            r#"
            SELECT id, coalesce(name, hostname) AS "name!" FROM worker
            WHERE org_id = $1 AND owner_member_id = $2
            ORDER BY lower(coalesce(name, hostname)), id
            "#,
            org_id,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The hiring policies that name a member as their approver.
    pub async fn policies_approved_by(
        &mut self,
        member_id: Uuid,
    ) -> Result<Vec<ApproverPolicyRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ApproverPolicyRow,
            r#"
            SELECT id, scope_type, scope_id FROM hiring_policy
            WHERE org_id = $1 AND approver_member_id = $2
            ORDER BY scope_type, scope_id
            "#,
            org_id,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The pending approvals a member decides: those naming them as approver, and those with no
    /// approver on an issue they are responsible for.
    pub async fn approvals_waiting_on(
        &mut self,
        member_id: Uuid,
    ) -> Result<Vec<WaitingApprovalRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            WaitingApprovalRow,
            r#"
            SELECT a.id, a.issue_id, a.summary
            FROM approval a
            JOIN issue i ON i.org_id = a.org_id AND i.id = a.issue_id
            WHERE a.org_id = $1 AND a.state = 'pending' AND a.expires_at > now()
              AND coalesce(a.approver_member_id, i.responsible_member_id) = $2
            ORDER BY a.created_at, a.id
            "#,
            org_id,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Whether the issue's responsible member is deactivated.
    pub async fn issue_responsible_deactivated(&mut self, issue_id: Uuid) -> Result<bool, Error> {
        let org_id = self.org_id;
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM issue i
                JOIN member m ON m.org_id = i.org_id AND m.id = i.responsible_member_id
                WHERE i.org_id = $1 AND i.id = $2 AND m.deactivated_at IS NOT NULL
            ) AS "deactivated!"
            "#,
            org_id,
            issue_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// How many reset links were made for a person, and how many by a member, in the last hour.
    pub async fn recent_password_resets(
        &mut self,
        user_id: Uuid,
        by_member_id: Uuid,
    ) -> Result<(i64, i64), Error> {
        let row = sqlx::query!(
            r#"
            SELECT
                (SELECT count(*) FROM password_reset
                 WHERE user_id = $1 AND created_at > now() - interval '1 hour') AS "person!",
                (SELECT count(*) FROM password_reset
                 WHERE created_by_member_id = $2 AND created_at > now() - interval '1 hour') AS "creator!"
            "#,
            user_id,
            by_member_id,
        )
        .fetch_one(self.conn())
        .await?;
        Ok((row.person, row.creator))
    }

    /// Stores a reset link for a person and revokes their earlier links that were not used.
    pub async fn create_password_reset(&mut self, new: &NewPasswordReset<'_>) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            UPDATE password_reset SET revoked_at = now()
            WHERE user_id = $1 AND used_at IS NULL AND revoked_at IS NULL
            "#,
            new.user_id,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            r#"
            INSERT INTO password_reset (id, user_id, token_hash, org_id, created_by_member_id, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
            new.id,
            new.user_id,
            new.token_hash,
            org_id,
            new.created_by_member_id,
            new.expires_at,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }
}

impl Db {
    /// The email of the person a reset link is for, and when it expires, while the link can be
    /// used: not used, not revoked, not expired, and for a person who is not disabled.
    pub async fn password_reset_email(
        &self,
        token_hash: &[u8],
    ) -> Result<Option<(String, OffsetDateTime)>, Error> {
        let row = sqlx::query!(
            r#"
            SELECT u.email, r.expires_at
            FROM password_reset r
            JOIN app_user u ON u.id = r.user_id
            WHERE r.token_hash = $1 AND r.used_at IS NULL AND r.revoked_at IS NULL
              AND r.expires_at > now() AND u.disabled_at IS NULL
            "#,
            token_hash,
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|row| (row.email, row.expires_at)))
    }
}

impl System<'_> {
    /// Uses a reset link: sets the person's password, marks the link used, and revokes every
    /// session of the person, in one transaction. Nothing when the link cannot be used.
    pub async fn use_password_reset(
        &self,
        token_hash: &[u8],
        password_hash: &str,
    ) -> Result<Option<UsedPasswordReset>, Error> {
        let mut tx = self.pool.begin().await?;
        let Some(reset) = sqlx::query!(
            r#"
            SELECT r.id, r.user_id, r.org_id
            FROM password_reset r
            JOIN app_user u ON u.id = r.user_id
            WHERE r.token_hash = $1 AND r.used_at IS NULL AND r.revoked_at IS NULL
              AND r.expires_at > now() AND u.disabled_at IS NULL
            FOR UPDATE OF r
            "#,
            token_hash,
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(None);
        };
        sqlx::query!(
            "UPDATE password_reset SET used_at = now() WHERE id = $1",
            reset.id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE app_user SET password_hash = $2 WHERE id = $1",
            reset.user_id,
            password_hash,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE client_session SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
            reset.user_id,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(UsedPasswordReset {
            user_id: reset.user_id,
            org_id: reset.org_id,
        }))
    }
}
