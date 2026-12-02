//! Invitations, roles, and who sees a private project or team (architecture sections 8.3
//! and 10.2). Visibility itself is [`Sight`](crate::structure::Sight): what a request sees is
//! its principal's own reach plus, for a member, the private projects and teams their grants
//! name, read by [`Tenant::grants_of`].

use time::OffsetDateTime;
use uuid::Uuid;

use crate::organization::MemberRow;
use crate::{Error, System, Tenant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationRow {
    pub id: Uuid,
    pub role: String,
    pub email: Option<String>,
    pub invited_by_member_id: Uuid,
    pub invited_by_name: String,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct NewInvitation<'a> {
    pub id: Uuid,
    pub role: &'a str,
    pub email: Option<&'a str>,
    pub token_hash: &'a [u8],
    pub invited_by_member_id: Uuid,
    /// How long the link lasts from now, by the database's clock that every expiry check uses.
    pub lifetime_seconds: f64,
}

/// What the invited person sees before accepting: an invitation that can still be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationPreviewRow {
    pub org_id: Uuid,
    pub organization_name: String,
    pub role: String,
    pub email: Option<String>,
    pub invited_by_name: String,
    pub expires_at: OffsetDateTime,
}

/// The person who joins: a new account, or one that already exists on the instance and
/// whose password the caller has checked.
#[derive(Debug, Clone)]
pub enum Joiner<'a> {
    New {
        user_id: Uuid,
        name: &'a str,
        password_hash: &'a str,
    },
    Existing {
        user_id: Uuid,
    },
}

#[derive(Debug, Clone)]
pub struct Acceptance<'a> {
    pub token_hash: &'a [u8],
    pub email: &'a str,
    pub joiner: Joiner<'a>,
    pub member_id: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcceptOutcome {
    Joined {
        org_id: Uuid,
    },
    /// Unknown, used, revoked, or expired.
    Unusable,
    /// The invitation names another email.
    WrongEmail,
    AlreadyMember,
}

/// Why a screen offers a member ticked: they answer for a team in a project that is about to
/// be private.
pub const RESPONSIBLE_FOR_A_TEAM: &str = "responsible for a team in it";

/// Why a screen offers a member ticked: they answer for the managing team a private team is
/// placed under.
pub const RESPONSIBLE_FOR_THE_MANAGING_TEAM: &str = "responsible for the managing team above it";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessGrantRow {
    pub member_id: Uuid,
    pub name: String,
    pub role: String,
    pub granted_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

/// A member a screen offers pre-ticked when it asks who should keep seeing a private project
/// or team, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedGrantRow {
    pub member_id: Uuid,
    pub name: String,
    pub reason: String,
}

/// Who a grant is given to: a member, or a team whose runs read through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantSubject {
    Member(Uuid),
    Team(Uuid),
}

impl GrantSubject {
    fn columns(self) -> (Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Member(id) => (Some(id), None),
            Self::Team(id) => (None, Some(id)),
        }
    }
}

/// A team a grant names as its subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectGrantRow {
    pub team_id: Uuid,
    pub name: String,
    pub granted_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

/// A project or a team, the two things a grant opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantTarget {
    Project(Uuid),
    Team(Uuid),
}

impl GrantTarget {
    fn columns(self) -> (&'static str, Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Project(id) => ("project", Some(id), None),
            Self::Team(id) => ("team", None, Some(id)),
        }
    }
}

/// The private projects and teams a member's grants open, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants {
    pub projects: Vec<Uuid>,
    pub teams: Vec<Uuid>,
}

impl Tenant {
    /// Reads from now on as this member: their grants open private projects and teams.
    pub async fn read_as(&mut self, member_id: Uuid) -> Result<(), Error> {
        self.read_for(Some(member_id), None).await
    }

    /// Reads from now on as this team's run: its own team and the teams above it, with their
    /// projects, and never the grants of a member it acts for.
    pub async fn read_as_team(&mut self, team_id: Uuid) -> Result<(), Error> {
        self.read_for(None, Some(team_id)).await
    }

    /// Reads from now on for no one: nothing private beyond what a role shows.
    pub async fn read_as_nobody(&mut self) -> Result<(), Error> {
        self.read_for(None, None).await
    }

    async fn read_for(
        &mut self,
        member_id: Option<Uuid>,
        team_id: Option<Uuid>,
    ) -> Result<(), Error> {
        sqlx::query(
            "SELECT set_config('gremlet.member_id', $1, true), set_config('gremlet.team_id', $2, true)",
        )
        .bind(member_id.map(|id| id.to_string()).unwrap_or_default())
        .bind(team_id.map(|id| id.to_string()).unwrap_or_default())
        .execute(self.conn())
        .await
        .map(drop)
    }

    pub async fn create_invitation(&mut self, new: &NewInvitation<'_>) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO invitation (id, org_id, role, email, token_hash, invited_by_member_id, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(secs => $7))
            "#,
            new.id,
            org_id,
            new.role,
            new.email,
            new.token_hash,
            new.invited_by_member_id,
            new.lifetime_seconds,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// Invitations that can still be accepted, newest first.
    pub async fn list_pending_invitations(&mut self) -> Result<Vec<InvitationRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            InvitationRow,
            r#"
            SELECT i.id, i.role, i.email, i.invited_by_member_id, u.name AS invited_by_name,
                i.created_at, i.expires_at
            FROM invitation i
            JOIN member m ON m.id = i.invited_by_member_id
            JOIN app_user u ON u.id = m.user_id
            WHERE i.org_id = $1 AND i.accepted_at IS NULL AND i.revoked_at IS NULL
              AND i.expires_at > now()
            ORDER BY i.created_at DESC, i.id DESC
            "#,
            org_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Revokes an invitation that can still be accepted. Returns whether one was.
    pub async fn revoke_invitation(&mut self, id: Uuid) -> Result<bool, Error> {
        let org_id = self.org_id;
        let revoked = sqlx::query!(
            r#"
            UPDATE invitation SET revoked_at = now()
            WHERE org_id = $1 AND id = $2 AND accepted_at IS NULL AND revoked_at IS NULL
              AND expires_at > now()
            "#,
            org_id,
            id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(revoked > 0)
    }

    /// Locks the organization's owners for a role change, so two changes cannot each leave
    /// the other's owner as the last one, and returns how many there are.
    pub async fn lock_owners(&mut self) -> Result<i64, Error> {
        let org_id = self.org_id;
        let owners = sqlx::query_scalar!(
            "SELECT id FROM member WHERE org_id = $1 AND role = 'owner' ORDER BY id FOR UPDATE",
            org_id,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(owners.len() as i64)
    }

    pub async fn set_member_role(
        &mut self,
        member_id: Uuid,
        role: &str,
    ) -> Result<Option<MemberRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            MemberRow,
            "UPDATE member SET role = $3 WHERE org_id = $1 AND id = $2 RETURNING id, user_id, role, deactivated_at",
            org_id,
            member_id,
            role,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The private projects and teams this member holds a grant on: what
    /// [`Sight`](crate::structure::Sight) adds to their own reach.
    pub async fn grants_of(&mut self, member_id: Uuid) -> Result<Grants, Error> {
        let org_id = self.org_id;
        let rows = sqlx::query!(
            "SELECT project_id, team_id FROM access_grant WHERE org_id = $1 AND member_id = $2 \
             ORDER BY project_id NULLS LAST, team_id NULLS LAST",
            org_id,
            member_id,
        )
        .fetch_all(self.conn())
        .await?;
        let mut grants = Grants::default();
        for row in rows {
            if let Some(project_id) = row.project_id {
                grants.projects.push(project_id);
            }
            if let Some(team_id) = row.team_id {
                grants.teams.push(team_id);
            }
        }
        Ok(grants)
    }

    /// The members granted a project or a team, by name.
    pub async fn list_access_grants(
        &mut self,
        target: GrantTarget,
    ) -> Result<Vec<AccessGrantRow>, Error> {
        let org_id = self.org_id;
        let (_, project_id, team_id) = target.columns();
        sqlx::query_as!(
            AccessGrantRow,
            r#"
            SELECT g.member_id AS "member_id!", u.name, m.role, g.granted_by_member_id,
                g.created_at
            FROM access_grant g
            JOIN member m ON m.id = g.member_id
            JOIN app_user u ON u.id = m.user_id
            WHERE g.org_id = $1
              AND g.project_id IS NOT DISTINCT FROM $2 AND g.team_id IS NOT DISTINCT FROM $3
            ORDER BY lower(u.name), g.member_id
            "#,
            org_id,
            project_id,
            team_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The members a screen should offer ticked when it asks who keeps seeing a private
    /// project or team, with the reason each is named (IAM-4): for a project, the member
    /// responsible for each team in it, who would otherwise stop seeing the team they answer
    /// for; for a team, the member responsible for the managing team above it.
    pub async fn suggested_access_grants(
        &mut self,
        target: GrantTarget,
    ) -> Result<Vec<SuggestedGrantRow>, Error> {
        let org_id = self.org_id;
        match target {
            GrantTarget::Project(project_id) => {
                sqlx::query_as!(
                    SuggestedGrantRow,
                    r#"
                SELECT m.id AS "member_id!", min(u.name) AS "name!", $3::text AS "reason!"
                FROM team t
                JOIN member m ON m.org_id = t.org_id AND m.id = t.reports_to_member_id
                JOIN app_user u ON u.id = m.user_id
                WHERE t.org_id = $1 AND t.project_id = $2
                GROUP BY m.id
                ORDER BY min(u.name), m.id
                "#,
                    org_id,
                    project_id,
                    RESPONSIBLE_FOR_A_TEAM,
                )
                .fetch_all(self.conn())
                .await
            }
            GrantTarget::Team(team_id) => {
                sqlx::query_as!(
                    SuggestedGrantRow,
                    r#"
                SELECT m.id AS "member_id!", u.name AS "name!", $3::text AS "reason!"
                FROM team t
                JOIN team parent ON parent.org_id = t.org_id AND parent.id = t.parent_team_id
                JOIN member m ON m.org_id = t.org_id AND m.id = parent.reports_to_member_id
                JOIN app_user u ON u.id = m.user_id
                WHERE t.org_id = $1 AND t.id = $2
                ORDER BY u.name, m.id
                "#,
                    org_id,
                    team_id,
                    RESPONSIBLE_FOR_THE_MANAGING_TEAM,
                )
                .fetch_all(self.conn())
                .await
            }
        }
    }

    /// The teams granted a project or a team, by name.
    pub async fn list_team_access_grants(
        &mut self,
        target: GrantTarget,
    ) -> Result<Vec<SubjectGrantRow>, Error> {
        let org_id = self.org_id;
        let (_, project_id, team_id) = target.columns();
        sqlx::query_as!(
            SubjectGrantRow,
            r#"
            SELECT g.subject_team_id AS "team_id!", t.name, g.granted_by_member_id, g.created_at
            FROM access_grant g
            JOIN team t ON t.id = g.subject_team_id
            WHERE g.org_id = $1
              AND g.project_id IS NOT DISTINCT FROM $2 AND g.team_id IS NOT DISTINCT FROM $3
            ORDER BY lower(t.name), t.id
            "#,
            org_id,
            project_id,
            team_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Grants a member or a team a project or a team. Returns false when it already had it.
    pub async fn add_access_grant(
        &mut self,
        target: GrantTarget,
        subject: GrantSubject,
        granted_by_member_id: Option<Uuid>,
    ) -> Result<bool, Error> {
        let org_id = self.org_id;
        let (resource_type, project_id, team_id) = target.columns();
        let (member_id, subject_team_id) = subject.columns();
        let added = sqlx::query!(
            r#"
            INSERT INTO access_grant (id, org_id, resource_type, project_id, team_id, member_id,
                subject_team_id, granted_by_member_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT DO NOTHING
            "#,
            Uuid::now_v7(),
            org_id,
            resource_type,
            project_id,
            team_id,
            member_id,
            subject_team_id,
            granted_by_member_id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(added > 0)
    }

    /// Takes a member's or a team's grant on a project or a team away. Returns whether it had
    /// one.
    pub async fn remove_access_grant(
        &mut self,
        target: GrantTarget,
        subject: GrantSubject,
    ) -> Result<bool, Error> {
        let org_id = self.org_id;
        let (_, project_id, team_id) = target.columns();
        let (member_id, subject_team_id) = subject.columns();
        let removed = sqlx::query!(
            r#"
            DELETE FROM access_grant
            WHERE org_id = $1 AND member_id IS NOT DISTINCT FROM $2
              AND subject_team_id IS NOT DISTINCT FROM $3
              AND project_id IS NOT DISTINCT FROM $4 AND team_id IS NOT DISTINCT FROM $5
            "#,
            org_id,
            member_id,
            subject_team_id,
            project_id,
            team_id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(removed > 0)
    }
}

impl System<'_> {
    /// The invitation behind a token, while it can still be accepted.
    pub async fn invitation_by_token(
        &self,
        token_hash: &[u8],
    ) -> Result<Option<InvitationPreviewRow>, Error> {
        let mut tx = self.pool.begin().await?;
        let Some(org_id) = route(&mut tx, token_hash).await? else {
            return Ok(None);
        };
        let row = sqlx::query_as!(
            InvitationPreviewRow,
            r#"
            SELECT i.org_id, o.name AS organization_name, i.role, i.email,
                u.name AS invited_by_name, i.expires_at
            FROM invitation i
            JOIN organization o ON o.id = i.org_id
            JOIN member m ON m.id = i.invited_by_member_id
            JOIN app_user u ON u.id = m.user_id
            WHERE i.org_id = $1 AND i.token_hash = $2
              AND i.accepted_at IS NULL AND i.revoked_at IS NULL AND i.expires_at > now()
            "#,
            org_id,
            token_hash,
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row)
    }

    /// Uses an invitation up: creates the account when the person is new, and the member
    /// with the invitation's role, in one transaction.
    pub async fn accept_invitation(
        &self,
        acceptance: &Acceptance<'_>,
    ) -> Result<AcceptOutcome, Error> {
        let mut tx = self.pool.begin().await?;
        let Some(org_id) = route(&mut tx, acceptance.token_hash).await? else {
            return Ok(AcceptOutcome::Unusable);
        };
        let Some(invitation) = sqlx::query!(
            r#"
            SELECT id, role, email FROM invitation
            WHERE org_id = $1 AND token_hash = $2
              AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()
            FOR UPDATE
            "#,
            org_id,
            acceptance.token_hash,
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(AcceptOutcome::Unusable);
        };
        if invitation
            .email
            .as_deref()
            .is_some_and(|email| !email.eq_ignore_ascii_case(acceptance.email))
        {
            return Ok(AcceptOutcome::WrongEmail);
        }
        let user_id = match acceptance.joiner {
            Joiner::New {
                user_id,
                name,
                password_hash,
            } => {
                sqlx::query!(
                    "INSERT INTO app_user (id, email, name, password_hash) VALUES ($1, $2, $3, $4)",
                    user_id,
                    acceptance.email,
                    name,
                    password_hash,
                )
                .execute(&mut *tx)
                .await?;
                user_id
            }
            Joiner::Existing { user_id } => {
                let member = sqlx::query_scalar!(
                    "SELECT id FROM member WHERE org_id = $1 AND user_id = $2",
                    org_id,
                    user_id,
                )
                .fetch_optional(&mut *tx)
                .await?;
                if member.is_some() {
                    return Ok(AcceptOutcome::AlreadyMember);
                }
                user_id
            }
        };
        sqlx::query!(
            "INSERT INTO member (id, org_id, user_id, role) VALUES ($1, $2, $3, $4)",
            acceptance.member_id,
            org_id,
            user_id,
            invitation.role,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE invitation SET accepted_at = now(), accepted_by_member_id = $3 WHERE org_id = $1 AND id = $2",
            org_id,
            invitation.id,
            acceptance.member_id,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(AcceptOutcome::Joined { org_id })
    }
}

/// The organization a token belongs to, set as the transaction's tenant.
async fn route(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    token_hash: &[u8],
) -> Result<Option<Uuid>, Error> {
    let org_id = sqlx::query_scalar!(
        "SELECT org_id FROM invitation_route WHERE token_hash = $1",
        token_hash,
    )
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(org_id) = org_id {
        sqlx::query("SELECT set_config('gremlet.org_id', $1, true)")
            .bind(org_id.to_string())
            .execute(&mut **tx)
            .await?;
    }
    Ok(org_id)
}
