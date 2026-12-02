//! Secret values (SEC-1, architecture section 10.5): sealing them for storage, and
//! resolving the ones a run may see into its environment. No operation returns a value;
//! the only way out is [resolve_for_attempt], on the run-assignment path.

use std::collections::BTreeMap;
use std::fmt;

use gremlet_core::id::{IssueId, SecretId};
use gremlet_core::model::{SECRET_MIN_BYTES, SecretScopeKind};
use gremlet_core::{Error, Result};
use gremlet_db::{SealedSecretRow, SecretScope, Tenant};
use gremlet_store::{NONCE_BYTES, OrganizationKeys, SealedValue};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::keys::Keyring;
use crate::platform::internal;

/// The most bytes a secret value may have.
pub const VALUE_MAX_BYTES: usize = 64 * 1024;

/// A secret's plaintext. Zeroized when dropped; its Debug output never shows it.
#[derive(Clone)]
pub struct SecretValue(Zeroizing<String>);

impl SecretValue {
    /// A value from input: 8 bytes to 64 KiB of text without NUL characters, which an
    /// environment variable cannot hold. A shorter value could not be scrubbed from what a run
    /// sends. The error never repeats the value.
    pub fn new(value: String) -> Result<Self> {
        let value = Zeroizing::new(value);
        if value.len() < SECRET_MIN_BYTES {
            return Err(Error::invalid_input(format!(
                "value must be at least {SECRET_MIN_BYTES} bytes: a shorter value cannot be \
                 scrubbed from a run's output, so it could reach the transcript"
            )));
        }
        if value.len() > VALUE_MAX_BYTES {
            return Err(Error::invalid_input(format!(
                "value must be at most {VALUE_MAX_BYTES} bytes"
            )));
        }
        if value.contains('\0') {
            return Err(Error::invalid_input(
                "value must not contain a NUL character",
            ));
        }
        if crate::credentials::holds_token(&value) {
            return Err(Error::invalid_input(
                "value holds a Gremlet token, which would let a run act as the person who made \
                 it; give the run what it needs through its team's grants instead",
            ));
        }
        Ok(Self(value))
    }

    /// The plaintext, for the worker's environment only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue(<redacted>)")
    }
}

pub(crate) fn scope_kind(scope: SecretScope) -> SecretScopeKind {
    match scope {
        SecretScope::Organization => SecretScopeKind::Organization,
        SecretScope::Project(_) => SecretScopeKind::Project,
        SecretScope::Member(_) => SecretScopeKind::Member,
        SecretScope::Issue(_) => SecretScopeKind::Issue,
    }
}

fn row_scope(row: &SealedSecretRow) -> Result<SecretScope> {
    let kind: SecretScopeKind = row.scope.parse().map_err(internal)?;
    let missing = || internal(format!("secret {} has no {} id", row.id, row.scope));
    Ok(match kind {
        SecretScopeKind::Organization => SecretScope::Organization,
        SecretScopeKind::Project => SecretScope::Project(row.project_id.ok_or_else(missing)?),
        SecretScopeKind::Member => SecretScope::Member(row.member_id.ok_or_else(missing)?),
        SecretScopeKind::Issue => SecretScope::Issue(row.issue_id.ok_or_else(missing)?),
    })
}

/// What a sealed value is bound to: its row, scope, and name. A ciphertext copied to
/// another row, scope, or name does not open.
fn identity(id: Uuid, scope: SecretScope, name: &str) -> [Vec<u8>; 4] {
    let scope_id = match scope {
        SecretScope::Organization => Vec::new(),
        SecretScope::Project(id) | SecretScope::Member(id) | SecretScope::Issue(id) => {
            id.as_bytes().to_vec()
        }
    };
    [
        id.as_bytes().to_vec(),
        scope.as_str().as_bytes().to_vec(),
        scope_id,
        name.as_bytes().to_vec(),
    ]
}

pub(crate) fn seal(
    keys: &OrganizationKeys,
    id: Uuid,
    scope: SecretScope,
    name: &str,
    value: &SecretValue,
) -> Result<SealedValue> {
    let identity = identity(id, scope, name);
    let fields: Vec<&[u8]> = identity.iter().map(Vec::as_slice).collect();
    keys.seal_value(&fields, value.expose().as_bytes())
        .map_err(internal)
}

pub(crate) fn open(keys: &OrganizationKeys, row: &SealedSecretRow) -> Result<SecretValue> {
    let identity = identity(row.id, row_scope(row)?, &row.name);
    let fields: Vec<&[u8]> = identity.iter().map(Vec::as_slice).collect();
    let nonce: [u8; NONCE_BYTES] = row
        .nonce
        .as_slice()
        .try_into()
        .map_err(|_| internal(format!("secret {} has a malformed nonce", row.id)))?;
    let plaintext = keys
        .open_value(
            &fields,
            &SealedValue {
                key_version: row.key_version,
                nonce,
                ciphertext: row.ciphertext.clone(),
            },
        )
        .map_err(|error| internal(format!("secret {} does not open: {error}", row.id)))?;
    let text = String::from_utf8(plaintext.to_vec())
        .map_err(|_| internal(format!("secret {} is not text", row.id)))?;
    Ok(SecretValue(Zeroizing::new(text)))
}

/// Re-seals every secret of the tenant's organization under its current key version.
pub(crate) async fn reseal_all(tenant: &mut Tenant, keys: &OrganizationKeys) -> Result<usize> {
    let rows = tenant.lock_all_secrets().await.map_err(internal)?;
    for row in &rows {
        let value = open(keys, row)?;
        let sealed = seal(keys, row.id, row_scope(row)?, &row.name, &value)?;
        tenant
            .update_secret_value(
                row.id,
                &sealed.ciphertext,
                &sealed.nonce,
                sealed.key_version,
                false,
            )
            .await
            .map_err(internal)?;
    }
    Ok(rows.len())
}

/// One environment variable a run receives.
#[derive(Debug, Clone)]
pub struct InjectedSecret {
    /// Which secret it came from, for the attempt's record of what it received.
    pub secret_id: SecretId,
    /// Which scope won for this name.
    pub scope: SecretScopeKind,
    /// The environment variable's name.
    pub name: String,
    pub value: SecretValue,
}

/// The secrets a run may see, one per name after precedence, sorted by name. Its Debug
/// output shows names and scopes only.
#[derive(Debug, Clone, Default)]
pub struct RunSecrets {
    pub secrets: Vec<InjectedSecret>,
}

impl RunSecrets {
    /// The environment variables, by name.
    pub fn environment(&self) -> impl Iterator<Item = (&str, &str)> {
        self.secrets
            .iter()
            .map(|secret| (secret.name.as_str(), secret.value.expose()))
    }

    /// The secrets delivered, for the attempt's record.
    pub fn secret_ids(&self) -> impl Iterator<Item = SecretId> + '_ {
        self.secrets.iter().map(|secret| secret.secret_id)
    }
}

fn precedence(scope: SecretScopeKind) -> u8 {
    match scope {
        SecretScopeKind::Organization => 0,
        SecretScopeKind::Project => 1,
        SecretScopeKind::Member => 2,
        SecretScopeKind::Issue => 3,
    }
}

/// The secrets a run on `issue` may see: the organization's, the issue's project's, its
/// responsible member's (architecture section 10.5, rule 3), and the issue's own; on a
/// name clash the issue's wins over the member's, the member's over the project's, and
/// the project's over the organization's (SEC-1). Marks them used.
///
/// Only the run-assignment path calls this, in the transaction that hands an attempt to
/// its worker ([`crate::runs::RunService::outbox`]); nothing in the registry reaches it.
pub(crate) async fn resolve_for_attempt(
    keyring: &Keyring,
    tenant: &mut Tenant,
    issue: IssueId,
) -> Result<RunSecrets> {
    let (project_id, member_id) = tenant
        .secret_scope_of_issue(issue.uuid())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no issue has this id"))?;
    let rows = tenant
        .secrets_in_scope(project_id, member_id, issue.uuid())
        .await
        .map_err(internal)?;
    if rows.is_empty() {
        return Ok(RunSecrets::default());
    }
    let keys = keyring
        .existing_keys(tenant)
        .await
        .map_err(internal)?
        .ok_or_else(|| internal("secrets exist but the organization has no data key"))?;
    let mut winners: BTreeMap<String, InjectedSecret> = BTreeMap::new();
    for row in &rows {
        let scope = scope_kind(row_scope(row)?);
        if winners
            .get(&row.name)
            .is_some_and(|winner| precedence(winner.scope) >= precedence(scope))
        {
            continue;
        }
        winners.insert(
            row.name.clone(),
            InjectedSecret {
                secret_id: SecretId::from_uuid(row.id),
                scope,
                name: row.name.clone(),
                value: open(&keys, row)?,
            },
        );
    }
    Ok(RunSecrets {
        secrets: winners.into_values().collect(),
    })
}

/// The organization's API key for a harness, for the assignment that uses it, read each time
/// the assignment is sent ([`crate::runs::RunService::outbox`]). None once the key is gone.
pub(crate) async fn open_harness_key(
    keyring: &Keyring,
    tenant: &mut Tenant,
    key_id: Uuid,
) -> Result<Option<SecretValue>> {
    let Some(row) = tenant.sealed_harness_key(key_id).await.map_err(internal)? else {
        return Ok(None);
    };
    let keys = keyring
        .existing_keys(tenant)
        .await
        .map_err(internal)?
        .ok_or_else(|| {
            internal("an organization key exists but the organization has no data key")
        })?;
    open(&keys, &row).map(Some)
}

#[cfg(all(test, feature = "testing"))]
mod tests;
