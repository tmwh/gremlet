//! Organization key operations (D67; architecture section 10.4): the organization's API key for
//! each harness, which a run uses on a worker without a usable login for that harness. Owners
//! and admins set and delete them; every member may list them. A key is sealed in a secret of
//! the organization and never returned.

use gremlet_core::id::{MemberId, OrganizationKeyId};
use gremlet_core::model::Harness;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{HarnessKeyRow, NewHarnessKey, NewSecret, SecretScope};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::secret::SecretValueInput;
use super::structure::managers_only;
use super::worker::MEMBERS_ONLY;
use crate::accounts;
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;
use crate::secrets;

/// The organization's API key for one harness. Never the key itself.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct OrganizationKey {
    /// The key's identifier.
    pub id: OrganizationKeyId,
    /// The harness it pays for.
    pub harness: Harness,
    /// The provider it is a key of, such as anthropic.
    pub provider: String,
    /// Who set it.
    pub created_by_member_id: Option<MemberId>,
    /// When it was set.
    pub created_at: Timestamp,
}

impl OrganizationKey {
    fn from_row(row: HarnessKeyRow) -> Result<Self> {
        Ok(Self {
            id: OrganizationKeyId::from_uuid(row.id),
            harness: row.harness.parse().map_err(internal)?,
            provider: row.provider,
            created_by_member_id: row.created_by_member_id.map(MemberId::from_uuid),
            created_at: row.created_at.into(),
        })
    }

    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        let change = Change::new(
            "organization_harness_key",
            self.id.uuid(),
            kind,
            format!("{} key ({})", self.harness, self.provider),
            self,
        )?;
        cx.changed(change);
        Ok(())
    }
}

/// No input: every key of the organization.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrganizationKeyListInput {}

/// The organization's keys.
#[derive(Debug, Serialize, JsonSchema)]
pub struct OrganizationKeyListing {
    /// One per harness at most, by harness.
    pub items: Vec<OrganizationKey>,
}

pub struct OrganizationKeyList;

impl Operation for OrganizationKeyList {
    type Input = OrganizationKeyListInput;
    type Output = OrganizationKeyListing;

    const DEF: OperationDef = OperationDef {
        name: "organization_key.list",
        summary: "List the organization's harness keys",
        description: "Lists the organization's API key for each harness that has one: its \
            harness, provider, who set it, and when. A run on a worker without a usable login \
            for its harness uses this key. The key itself is never returned.",
        http: HttpBinding::get("/v1/organization/keys"),
        capability: Capability::Accounts,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let rows = cx.tenant().harness_keys().await.map_err(internal)?;
        Ok(OrganizationKeyListing {
            items: rows
                .into_iter()
                .map(OrganizationKey::from_row)
                .collect::<Result<_>>()?,
        })
    }
}

/// The key to set.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrganizationKeySetInput {
    /// The harness it pays for.
    pub harness: Harness,
    /// The provider it is a key of. Leave it out for claude_code (anthropic) and codex
    /// (openai); required for oh_my_pi.
    pub provider: Option<String>,
    /// The provider's API key. Stored encrypted; no operation ever returns it.
    pub api_key: SecretValueInput,
}

pub struct OrganizationKeySet;

impl Operation for OrganizationKeySet {
    type Input = OrganizationKeySetInput;
    type Output = OrganizationKey;

    const DEF: OperationDef = OperationDef {
        name: "organization_key.set",
        summary: "Set the organization's key for a harness",
        description: "Sets the organization's API key for a harness, replacing the one it had. \
            Runs on workers without a usable login for the harness use it; a worker's login \
            that is at its limit is never replaced by it on that worker. The key is stored \
            encrypted and never returned. Only owners and admins can set it.",
        http: HttpBinding::post("/v1/organization/keys"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"harness": "codex", "api_key": "sk-example"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, "set the organization's harness keys"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let member = cx.principal().member_id();
        let replaced = cx
            .tenant()
            .delete_harness_key(input.harness.as_str())
            .await
            .map_err(internal)?;
        let id = Uuid::now_v7();
        let secret_id = Uuid::now_v7();
        let scope = SecretScope::Organization;
        let name = format!("GREMLET_ORGANIZATION_KEY_{}", id.simple());
        let keyring = cx.keys.clone();
        let keys = keyring.keys(cx.tenant()).await.map_err(internal)?;
        let sealed = secrets::seal(&keys, secret_id, scope, &name, &input.api_key.0)?;
        cx.tenant()
            .insert_secret(&NewSecret {
                id: secret_id,
                scope,
                name: &name,
                ciphertext: &sealed.ciphertext,
                nonce: &sealed.nonce,
                key_version: sealed.key_version,
                created_by_member_id: Some(member.uuid()),
            })
            .await
            .map_err(internal)?;
        let row = cx
            .tenant()
            .insert_harness_key(&NewHarnessKey {
                id,
                harness: input.harness.as_str(),
                provider: &provider,
                secret_id,
                created_by_member_id: member.uuid(),
            })
            .await
            .map_err(internal)?;
        if let Some(old) = replaced {
            OrganizationKey::from_row(old)?.changed(cx, ChangeKind::Deleted)?;
        }
        let key = OrganizationKey::from_row(row)?;
        key.changed(cx, ChangeKind::Created)?;
        Ok(key)
    }
}

/// The key to delete.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrganizationKeyDeleteInput {
    /// The harness whose key to delete.
    pub harness: Harness,
}

pub struct OrganizationKeyDelete;

impl Operation for OrganizationKeyDelete {
    type Input = OrganizationKeyDeleteInput;
    type Output = OrganizationKey;

    const DEF: OperationDef = OperationDef {
        name: "organization_key.delete",
        summary: "Delete the organization's key for a harness",
        description: "Deletes the organization's API key for a harness, and the encrypted key \
            with it: runs on workers without a usable login for the harness wait as \
            account_missing until a login or a new key is there. Returns what was deleted, \
            without the key. Only owners and admins can delete it.",
        http: HttpBinding::post("/v1/organization/keys/delete"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"harness": "claude_code"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(cx, "delete the organization's harness keys"))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = cx
            .tenant()
            .delete_harness_key(input.harness.as_str())
            .await
            .map_err(internal)?
            .ok_or_else(|| {
                Error::not_found(format!("the organization has no {} key", input.harness))
            })?;
        let key = OrganizationKey::from_row(row)?;
        key.changed(cx, ChangeKind::Deleted)?;
        Ok(key)
    }
}
