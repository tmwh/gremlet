//! Organization key operations (D67, AGT-4; architecture section 10.4): the organization's API
//! keys, one per harness and, for oh-my-pi, one per provider, which a run uses on a worker
//! without a usable login for its harness. Owners
//! and admins list, set, and delete them; any other member is refused. A key is sealed in a
//! secret of the organization and never returned.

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
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;
use crate::secrets;

/// The organization's API key for one harness and provider. Never the key itself.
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
            Audience::organization(),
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
    /// By harness and provider: at most one for claude_code and for codex, one per provider for
    /// oh_my_pi.
    pub items: Vec<OrganizationKey>,
}

pub struct OrganizationKeyList;

impl Operation for OrganizationKeyList {
    type Input = OrganizationKeyListInput;
    type Output = OrganizationKeyListing;

    const DEF: OperationDef = OperationDef {
        name: "organization_key.list",
        summary: "List the organization's harness keys",
        description: "Lists the organization's API keys: for each, its harness, provider, who \
            set it, and when. A run on a worker without a usable login for its harness uses the \
            key of its harness for the provider of its lead's model. Only owners and admins \
            list them. The key itself is never returned.",
        http: HttpBinding::get("/v1/organization/keys"),
        capability: Capability::Accounts,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "list the organization's keys",
        ))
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
    /// (openai); required for oh_my_pi, one of anthropic, google, and openai.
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
        summary: "Set the organization's key for a harness and provider",
        description: "Sets the organization's API key for a harness and provider, replacing \
            the one it had for them. claude_code takes an anthropic key and codex an openai one; \
            oh_my_pi takes one key per provider it can give a key to: anthropic, google, and \
            openai. A subscription's provider, such as openai-codex, takes no key. Runs on \
            workers without a usable login for the harness use the key of their lead's model's \
            provider; a worker's login that is at its limit is never replaced by it on that \
            worker. The key is stored encrypted and never returned. Only owners and admins can \
            set it.",
        http: HttpBinding::post("/v1/organization/keys"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"harness": "codex", "api_key": "sk-example"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "set the organization's harness keys",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = accounts::provider_for(input.harness, input.provider.as_deref())?;
        let accepted = input.harness.key_providers();
        if !accepted.contains(&provider.as_str()) {
            return Err(Error::invalid_input(format!(
                "{} takes no key for {provider}, only for {}; a subscription's provider takes \
                 only a worker's login",
                input.harness,
                accepted.join(", ")
            )));
        }
        let member = cx.principal().member_id();
        let replaced = cx
            .tenant()
            .delete_harness_key(input.harness.as_str(), &provider)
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
    /// The provider of the key. Leave it out for claude_code and codex, and for oh_my_pi when
    /// the organization has one oh_my_pi key.
    pub provider: Option<String>,
}

pub struct OrganizationKeyDelete;

impl Operation for OrganizationKeyDelete {
    type Input = OrganizationKeyDeleteInput;
    type Output = OrganizationKey;

    const DEF: OperationDef = OperationDef {
        name: "organization_key.delete",
        summary: "Delete the organization's key for a harness and provider",
        description: "Deletes the organization's API key for a harness and provider, and the \
            encrypted key with it: runs on workers without a usable login for the harness that \
            needed it wait until a login or a new key is there. The provider may be left out \
            when the harness has one key. Returns what was deleted, without the key. Only \
            owners and admins can delete it.",
        http: HttpBinding::post("/v1/organization/keys/delete"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"harness": "claude_code"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "delete the organization's harness keys",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let provider = match (input.provider, accounts::home_provider(input.harness)) {
            (Some(provider), _) => accounts::provider_for(input.harness, Some(&provider))?,
            (None, Some(own)) => own.to_owned(),
            (None, None) => {
                let mut keys = cx
                    .tenant()
                    .harness_keys_for(input.harness.as_str())
                    .await
                    .map_err(internal)?;
                if keys.len() > 1 {
                    let providers: Vec<String> = keys.into_iter().map(|key| key.provider).collect();
                    return Err(Error::invalid_input(format!(
                        "the organization has {} keys for {}; name the provider: {}",
                        providers.len(),
                        input.harness,
                        providers.join(", ")
                    )));
                }
                keys.pop().map(|key| key.provider).ok_or_else(|| {
                    Error::not_found(format!("the organization has no {} key", input.harness))
                })?
            }
        };
        let row = cx
            .tenant()
            .delete_harness_key(input.harness.as_str(), &provider)
            .await
            .map_err(internal)?
            .ok_or_else(|| {
                Error::not_found(format!(
                    "the organization has no {} key for {provider}",
                    input.harness
                ))
            })?;
        let key = OrganizationKey::from_row(row)?;
        key.changed(cx, ChangeKind::Deleted)?;
        Ok(key)
    }
}
