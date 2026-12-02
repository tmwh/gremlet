//! Using a password reset link (TMW-158): the two requests the reset page makes without a
//! session. Both answer the same for a token that is unknown, used, revoked, or expired, and
//! both are limited per address.

use gremlet_core::id::MemberId;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::NewAuditEvent;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::auth;
use crate::platform::{Platform, internal};

/// The same answer for every link that cannot be used, so a guess learns nothing.
const NOT_USABLE: &str = "this password reset link does not work: it is wrong, used, or expired";

/// A reset token, as the reset page sends it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordResetLookupInput {
    pub token: String,
}

/// Who a working reset link is for.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PasswordResetView {
    /// The email of the person the link is for.
    pub email: String,
    /// When the link stops working.
    pub expires_at: Timestamp,
}

/// A reset token and the new password.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordResetInput {
    pub token: String,
    /// The new password, by the same rules as at sign-up.
    pub password: String,
}

impl Platform {
    /// Who a reset link is for, while it works.
    pub async fn password_reset_lookup(
        &self,
        input: PasswordResetLookupInput,
        address: &str,
    ) -> Result<PasswordResetView> {
        self.password_reset_requests.check(address)?;
        self.password_reset_requests.failed(address);
        let (email, expires_at) = self
            .db()
            .password_reset_email(&auth::token_hash(&input.token))
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found(NOT_USABLE))?;
        Ok(PasswordResetView {
            email,
            expires_at: expires_at.into(),
        })
    }

    /// Sets the person's new password with a reset link, then ends every session and token of
    /// theirs in every organization. It does not sign them in.
    pub async fn use_password_reset(&self, input: PasswordResetInput, address: &str) -> Result<()> {
        self.password_reset_requests.check(address)?;
        self.password_reset_requests.failed(address);
        auth::check_password_rules(&input.password)?;
        let hash = auth::token_hash(&input.token);
        if self
            .db()
            .password_reset_email(&hash)
            .await
            .map_err(internal)?
            .is_none()
        {
            return Err(Error::not_found(NOT_USABLE));
        }
        let password_hash = auth::hash_password(input.password).await?;
        let used = self
            .db()
            .system()
            .use_password_reset(&hash, &password_hash)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found(NOT_USABLE))?;
        let memberships = self
            .db()
            .memberships(used.user_id)
            .await
            .map_err(internal)?;
        let mut audited = false;
        for membership in &memberships {
            let mut tenant = self
                .db()
                .begin_tenant(membership.org_id)
                .await
                .map_err(internal)?;
            tenant
                .revoke_member_api_tokens(membership.member_id, membership.member_id)
                .await
                .map_err(internal)?;
            tenant
                .revoke_member_oauth_tokens(membership.member_id, membership.member_id)
                .await
                .map_err(internal)?;
            if membership.org_id == used.org_id {
                audit(&mut tenant, Some(membership.member_id));
                audited = true;
            }
            tenant.commit().await.map_err(internal)?;
        }
        if !audited {
            let mut tenant = self
                .db()
                .begin_tenant(used.org_id)
                .await
                .map_err(internal)?;
            audit(&mut tenant, None);
            tenant.commit().await.map_err(internal)?;
        }
        Ok(())
    }
}

fn audit(tenant: &mut gremlet_db::Tenant, member: Option<Uuid>) {
    let summary = match member {
        Some(member) => format!(
            "{} set a new password with a reset link; every session and token of theirs ended",
            MemberId::from_uuid(member)
        ),
        None => "a reset link made here set a new password".to_owned(),
    };
    tenant.append_audit_event(&NewAuditEvent {
        id: Uuid::now_v7(),
        occurred_at: OffsetDateTime::now_utc(),
        principal_type: "system",
        principal_id: Uuid::nil(),
        on_behalf_of_member_id: member,
        via: "system",
        operation: "password_reset.used",
        resource_type: Some("member"),
        resource_id: member,
        decision: "allowed",
        summary: &summary,
    });
}
