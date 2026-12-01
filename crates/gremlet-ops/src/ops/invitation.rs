//! Invitations (IAM-2): owners and admins invite a person by link with a role. The link's
//! token is shown once and stored only as a hash; it works once and lasts seven days. An
//! invitation that names an email can be accepted only with that email. Accepting is a
//! public route (`Platform::accept_invitation`), not an operation.

use gremlet_core::id::{InvitationId, MemberId};
use gremlet_core::model::Role;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::structure::managers_only;
use super::worker::MEMBERS_ONLY;
use crate::auth;
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;

/// How long an invitation link works.
const LIFETIME: time::Duration = time::Duration::days(7);

/// Who may give a role, by inviting or by changing one: only an owner makes an owner.
pub(super) fn may_give(cx: &Cx, role: Role) -> Decision {
    if role == Role::Owner && cx.principal().role() != Role::Owner {
        Decision::Deny("only owners make owners".to_owned())
    } else {
        managers_only(cx, Capability::Accounts, "invite people and change roles")
    }
}

/// An invitation that can still be accepted. Its token is never shown again.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Invitation {
    /// The invitation's identifier.
    pub id: InvitationId,
    /// The role the invited person gets.
    pub role: Role,
    /// The only email address that can accept it, when the invitation names one.
    pub email: Option<String>,
    /// The member who invited.
    pub invited_by_member_id: MemberId,
    /// Their name.
    pub invited_by: String,
    /// When it was made.
    pub created_at: Timestamp,
    /// When the link stops working.
    pub expires_at: Timestamp,
}

impl TryFrom<gremlet_db::InvitationRow> for Invitation {
    type Error = Error;

    fn try_from(row: gremlet_db::InvitationRow) -> Result<Self> {
        Ok(Self {
            id: InvitationId::from_uuid(row.id),
            role: row.role.parse().map_err(internal)?,
            email: row.email,
            invited_by_member_id: MemberId::from_uuid(row.invited_by_member_id),
            invited_by: row.invited_by_name,
            created_at: row.created_at.into(),
            expires_at: row.expires_at.into(),
        })
    }
}

/// The invitations the caller may see and revoke: an invitation to the owner role only to an
/// owner, as only an owner gives that role.
async fn pending(cx: &mut Cx) -> Result<Vec<Invitation>> {
    let owner = cx.principal().role() == Role::Owner;
    let invitations: Vec<Invitation> = cx
        .tenant()
        .list_pending_invitations()
        .await
        .map_err(internal)?
        .into_iter()
        .map(Invitation::try_from)
        .collect::<Result<_>>()?;
    Ok(invitations
        .into_iter()
        .filter(|invitation| owner || invitation.role != Role::Owner)
        .collect())
}

/// The role to give and, optionally, the one email that may accept.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InvitationCreateInput {
    /// owner, admin, or member. Only an owner invites an owner.
    pub role: Role,
    /// Binds the invitation to this email address. Nothing is sent: give the person the link.
    pub email: Option<String>,
}

/// A new invitation and its link, shown once.
#[derive(Debug, Serialize, JsonSchema)]
pub struct InvitationCreated {
    /// The invitation.
    pub invitation: Invitation,
    /// The link's token. It is shown only now.
    pub token: String,
    /// The path of the link on this instance, `/invite/<token>`.
    pub path: String,
}

pub struct InvitationCreate;

impl Operation for InvitationCreate {
    type Input = InvitationCreateInput;
    type Output = InvitationCreated;

    const DEF: OperationDef = OperationDef {
        name: "invitation.create",
        summary: "Invite a person by link",
        description: "Makes an invitation link with a role. The link works once and lasts \
            seven days; its token is in the response only this once. Nothing is sent: the link \
            is the secret, so give it to the person as you would a password. With email, the \
            person must also type that address to accept, and the link never shows it; whoever \
            holds the link and knows the address can join, since no mail proves it is theirs. \
            Owners and admins only, and only an owner invites an owner.",
        http: HttpBinding::post("/v1/invitations").created(),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"role": "member", "email": "dana@example.com"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        Ok(may_give(cx, input.role))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let email = input.email.as_deref().map(str::trim);
        if let Some(email) = email {
            auth::check_email(email)?;
        }
        let token = auth::new_session_token();
        let id = InvitationId::new();
        let inviter = cx.principal().member_id();
        cx.tenant()
            .create_invitation(&gremlet_db::NewInvitation {
                id: id.uuid(),
                role: input.role.as_str(),
                email,
                token_hash: &token.hash,
                invited_by_member_id: inviter.uuid(),
                lifetime_seconds: LIFETIME.as_seconds_f64(),
            })
            .await
            .map_err(internal)?;
        let invitation = pending(cx)
            .await?
            .into_iter()
            .find(|invitation| invitation.id == id)
            .ok_or_else(|| internal("a new invitation is not pending"))?;
        cx.changed(
            Change::new(
                "invitation",
                id.uuid(),
                ChangeKind::Created,
                format!("{} invitation", invitation.role),
                &invitation,
            )?
            .for_member(inviter),
        );
        Ok(InvitationCreated {
            invitation,
            path: format!("/invite/{}", token.token),
            token: token.token,
        })
    }
}

/// No input: every invitation of the organization that can still be accepted.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InvitationListInput {}

/// Invitations that can still be accepted, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct InvitationPage {
    /// Every pending invitation.
    pub items: Vec<Invitation>,
}

pub struct InvitationList;

impl Operation for InvitationList {
    type Input = InvitationListInput;
    type Output = InvitationPage;

    const DEF: OperationDef = OperationDef {
        name: "invitation.list",
        summary: "List pending invitations",
        description: "Lists the invitations that can still be accepted, newest first, without \
            their links. Owners and admins only, and an invitation to the owner role only to \
            an owner.",
        http: HttpBinding::get("/v1/invitations"),
        capability: Capability::Accounts,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, Capability::Accounts, "see invitations"))
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        Ok(InvitationPage {
            items: pending(cx).await?,
        })
    }
}

/// The invitation to revoke.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InvitationRevokeInput {
    /// The invitation's identifier.
    pub invitation_id: InvitationId,
}

pub struct InvitationRevoke;

impl Operation for InvitationRevoke {
    type Input = InvitationRevokeInput;
    type Output = Invitation;

    const DEF: OperationDef = OperationDef {
        name: "invitation.revoke",
        summary: "Revoke an invitation",
        description: "Stops a pending invitation's link from working. An invitation that was \
            accepted, revoked, or has expired is not found. Owners and admins only, and only an \
            owner revokes an invitation to the owner role.",
        http: HttpBinding::post("/v1/invitations/{invitation_id}/revoke"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"invitation_id": "inv_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Capability::Accounts,
            "revoke invitations",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let not_found = || Error::not_found("no pending invitation has this identifier");
        let invitation = pending(cx)
            .await?
            .into_iter()
            .find(|invitation| invitation.id == input.invitation_id)
            .ok_or_else(not_found)?;
        if !cx
            .tenant()
            .revoke_invitation(input.invitation_id.uuid())
            .await
            .map_err(internal)?
        {
            return Err(not_found());
        }
        cx.changed(
            Change::new(
                "invitation",
                invitation.id.uuid(),
                ChangeKind::Deleted,
                format!("{} invitation", invitation.role),
                &invitation,
            )?
            .for_member(cx.principal().member_id()),
        );
        Ok(invitation)
    }
}
