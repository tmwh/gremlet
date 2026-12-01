use std::collections::BTreeMap;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;

use gremlet_core::model::Via;
use gremlet_core::principal::Principal;
use gremlet_core::{Error, ErrorCode, Result};
use gremlet_db::{Db, NewAuditEvent, NewChangeEvent, ToolWriteClaim};
use schemars::{Schema, SchemaGenerator};
use serde_json::{Map, Value};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::blobs::BlobService;
use crate::keys::Keyring;
use crate::operation::{Change, Cx, Decision, Effect, HttpMethod, Operation, OperationDef};
use crate::platform::internal;
use crate::toolset::{self, WriteLimits};

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

enum Outcome {
    Done(Value),
    Denied(String),
}

trait Entry: Send + Sync {
    fn def(&self) -> OperationDef;
    fn input_schema(&self, generator: &mut SchemaGenerator) -> Schema;
    fn output_schema(&self, generator: &mut SchemaGenerator) -> Schema;
    fn decode_http(&self, path: &[(String, String)], query: &str, body: &[u8]) -> Result<Value>;
    fn run<'a>(&'a self, cx: &'a mut Cx, input: Value) -> BoxFuture<'a, Result<Outcome>>;
}

struct Typed<O>(PhantomData<fn() -> O>);

fn invalid(error: impl std::fmt::Display) -> Error {
    Error::invalid_input(error.to_string())
}

impl<O: Operation> Entry for Typed<O> {
    fn def(&self) -> OperationDef {
        O::DEF
    }

    fn input_schema(&self, generator: &mut SchemaGenerator) -> Schema {
        generator.subschema_for::<O::Input>()
    }

    fn output_schema(&self, generator: &mut SchemaGenerator) -> Schema {
        generator.subschema_for::<O::Output>()
    }

    fn decode_http(&self, path: &[(String, String)], query: &str, body: &[u8]) -> Result<Value> {
        match O::DEF.http.method {
            HttpMethod::Get => {
                let mut pairs: Vec<(String, String)> =
                    serde_urlencoded::from_str(query).map_err(invalid)?;
                if let Some((name, _)) = pairs
                    .iter()
                    .find(|(name, _)| path.iter().any(|(p, _)| p == name))
                {
                    return Err(Error::invalid_input(format!("{name} is a path parameter")));
                }
                pairs.extend_from_slice(path);
                let encoded = serde_urlencoded::to_string(&pairs).map_err(invalid)?;
                let input: O::Input = serde_urlencoded::from_str(&encoded).map_err(invalid)?;
                serde_json::to_value(input).map_err(invalid)
            }
            HttpMethod::Post => {
                let mut object = if body.is_empty() {
                    Map::new()
                } else {
                    match serde_json::from_slice(body).map_err(invalid)? {
                        Value::Object(object) => object,
                        _ => {
                            return Err(Error::invalid_input(
                                "the request body is not a JSON object",
                            ));
                        }
                    }
                };
                for (name, value) in path {
                    if object
                        .insert(name.clone(), Value::String(value.clone()))
                        .is_some()
                    {
                        return Err(Error::invalid_input(format!("{name} is a path parameter")));
                    }
                }
                Ok(Value::Object(object))
            }
        }
    }

    fn run<'a>(&'a self, cx: &'a mut Cx, input: Value) -> BoxFuture<'a, Result<Outcome>> {
        Box::pin(async move {
            let input: O::Input = serde_json::from_value(input).map_err(invalid)?;
            if let Decision::Deny(reason) = O::authorize(cx, &input).await? {
                return Ok(Outcome::Denied(reason));
            }
            let output = O::execute(cx, input).await?;
            serde_json::to_value(output)
                .map(Outcome::Done)
                .map_err(internal)
        })
    }
}

/// What a call's context is built from: the database, the keyring, and the blob store.
pub(crate) struct Services<'a> {
    pub db: &'a Db,
    pub keys: &'a Keyring,
    pub blobs: Option<&'a BlobService>,
    pub limits: &'a WriteLimits,
}

/// The only way to run an operation. A call validates its input, opens a
/// transaction confined to the principal's organization, authorizes, executes,
/// writes the change-feed and audit rows, and commits (section 9.1).
#[derive(Default)]
pub struct Registry {
    entries: BTreeMap<&'static str, Box<dyn Entry>>,
}

impl Registry {
    /// Every operation Gremlet has.
    pub fn standard() -> Self {
        Self::default()
            .with::<crate::ops::OrganizationGet>()
            .with::<crate::ops::MemberList>()
            .with::<crate::ops::IssueCreate>()
            .with::<crate::ops::IssueGet>()
            .with::<crate::ops::IssueList>()
            .with::<crate::ops::IssueUpdate>()
            .with::<crate::ops::IssueAssign>()
            .with::<crate::ops::IssueMove>()
            .with::<crate::ops::IssueMarkRead>()
            .with::<crate::ops::IssueRelationAdd>()
            .with::<crate::ops::IssueRelationRemove>()
            .with::<crate::ops::LabelList>()
            .with::<crate::ops::CommentAdd>()
            .with::<crate::ops::CommentList>()
            .with::<crate::ops::CommentUpdate>()
            .with::<crate::ops::CommentCancel>()
            .with::<crate::ops::AttachmentAdd>()
            .with::<crate::ops::AttachmentList>()
            .with::<crate::ops::TranscriptList>()
            .with::<crate::ops::IssueSessionGet>()
            .with::<crate::ops::AttachmentRead>()
            .with::<crate::ops::WorkerPairingConfirm>()
            .with::<crate::ops::WorkerList>()
            .with::<crate::ops::WorkerRemove>()
            .with::<crate::ops::WorkerPoolSet>()
            .with::<crate::ops::WorkerPoolList>()
            .with::<crate::ops::EnrollmentTokenCreate>()
            .with::<crate::ops::EnrollmentTokenList>()
            .with::<crate::ops::EnrollmentTokenRevoke>()
            .with::<crate::ops::ProjectCreate>()
            .with::<crate::ops::ProjectGet>()
            .with::<crate::ops::ProjectList>()
            .with::<crate::ops::ProjectUpdate>()
            .with::<crate::ops::ProjectArchive>()
            .with::<crate::ops::ProjectRepositoryAdd>()
            .with::<crate::ops::ProjectRepositoryList>()
            .with::<crate::ops::ProjectRepositoryRemove>()
            .with::<crate::ops::TeamCreate>()
            .with::<crate::ops::TeamGet>()
            .with::<crate::ops::TeamList>()
            .with::<crate::ops::TeamUpdate>()
            .with::<crate::ops::TeamMove>()
            .with::<crate::ops::TeamArchive>()
            .with::<crate::ops::WorkspacePolicyGet>()
            .with::<crate::ops::WorkspacePolicySet>()
            .with::<crate::ops::WorkspacePolicyClear>()
            .with::<crate::ops::WorkspacePolicyResolve>()
            .with::<crate::ops::WorkerRepositoryList>()
            .with::<crate::ops::AgentAdd>()
            .with::<crate::ops::AgentGet>()
            .with::<crate::ops::AgentList>()
            .with::<crate::ops::AgentUpdate>()
            .with::<crate::ops::AgentArchive>()
            .with::<crate::ops::SecretSet>()
            .with::<crate::ops::SecretList>()
            .with::<crate::ops::SecretDelete>()
            .with::<crate::ops::TeamQueueGet>()
            .with::<crate::ops::RunGet>()
            .with::<crate::ops::RunList>()
            .with::<crate::ops::RunStop>()
            .with::<crate::ops::HoldPlace>()
            .with::<crate::ops::HoldRelease>()
            .with::<crate::ops::HoldList>()
            .with::<crate::ops::WaitList>()
            .with::<crate::ops::WaitTimer>()
            .with::<crate::ops::WaitCommand>()
            .with::<crate::ops::WaitCancel>()
            .with::<crate::ops::ReportRun>()
            .with::<crate::ops::OrganizationSettingsUpdate>()
            .with::<crate::ops::WorkerLoginList>()
            .with::<crate::ops::WorkerLoginNotice>()
            .with::<crate::ops::WorkerLoginAcknowledge>()
            .with::<crate::ops::WorkerLoginSignIn>()
            .with::<crate::ops::WorkerLoginSignOut>()
            .with::<crate::ops::OrganizationKeyList>()
            .with::<crate::ops::OrganizationKeySet>()
            .with::<crate::ops::OrganizationKeyDelete>()
            .with::<crate::ops::TeamWaitsList>()
            .with::<crate::ops::RuleList>()
            .with::<crate::ops::RuleGet>()
            .with::<crate::ops::RuleUpsert>()
            .with::<crate::ops::RuleArchive>()
            .with::<crate::ops::RuleRollback>()
            .with::<crate::ops::ContextEffective>()
    }

    /// Adds an operation. Panics on a duplicate name, which is a programming error.
    pub fn with<O: Operation>(mut self) -> Self {
        let previous = self
            .entries
            .insert(O::DEF.name, Box::new(Typed::<O>(PhantomData)));
        assert!(
            previous.is_none(),
            "operation {} is registered twice",
            O::DEF.name
        );
        self
    }

    pub fn definitions(&self) -> impl Iterator<Item = OperationDef> + '_ {
        self.entries.values().map(|entry| entry.def())
    }

    pub fn definition(&self, name: &str) -> Option<OperationDef> {
        self.entries.get(name).map(|entry| entry.def())
    }

    pub(crate) fn schemas(
        &self,
        name: &str,
        generator: &mut SchemaGenerator,
    ) -> Option<(Schema, Schema)> {
        let entry = self.entries.get(name)?;
        Some((
            entry.input_schema(generator),
            entry.output_schema(generator),
        ))
    }

    /// Builds an operation's input from an HTTP request: path parameters, then the
    /// query string for a GET or the JSON body for a POST.
    pub fn decode_http(
        &self,
        name: &str,
        path: &[(String, String)],
        query: &str,
        body: &[u8],
    ) -> Result<Value> {
        self.entry(name)?.decode_http(path, query, body)
    }

    pub(crate) async fn call(
        &self,
        services: Services<'_>,
        principal: Principal,
        via: Via,
        name: &str,
        input: Value,
        call_id: Option<&str>,
    ) -> Result<Value> {
        let entry = self.entry(name)?;
        let def = entry.def();
        let mut tenant = services
            .db
            .begin_tenant(principal.org_id().uuid())
            .await
            .map_err(internal)?;
        let mut claimed = None;
        if let Some(caller) = principal.team() {
            if let Err(error) = toolset::admit(&mut tenant, caller, &def).await {
                return refuse(tenant, &principal, via, &def, error).await;
            }
            if def.effect == Effect::Write {
                let call_id = call_id
                    .ok_or_else(|| Error::internal("a team's writing call carries its call id"))?;
                let run = caller.run_id.uuid();
                if let Some(output) = first_result(&mut tenant, run, call_id, &def).await? {
                    tenant.commit().await.map_err(internal)?;
                    return Ok(output);
                }
                if let Err(error) =
                    toolset::within_limits(&mut tenant, caller, &def, services.limits).await
                {
                    return refuse(tenant, &principal, via, &def, error).await;
                }
                match tenant
                    .claim_tool_write(run, call_id, caller.team_id.uuid(), def.name)
                    .await
                    .map_err(internal)?
                {
                    ToolWriteClaim::Claimed => claimed = Some((run, call_id)),
                    ToolWriteClaim::Done { operation, output } => {
                        tenant.commit().await.map_err(internal)?;
                        return replayed(&def, &operation, output);
                    }
                }
            }
        }
        let mut cx = Cx {
            principal,
            tenant,
            keys: services.keys.clone(),
            changes: Vec::new(),
            blobs: services.blobs.cloned(),
        };
        let outcome = entry.run(&mut cx, input).await?;
        let Cx {
            principal,
            mut tenant,
            changes,
            ..
        } = cx;
        let result = match outcome {
            Outcome::Denied(reason) => {
                let event = audit_event(&principal, via, &def, None, "denied", &reason);
                tenant.append_audit_event(&event).await.map_err(internal)?;
                Err(Error::forbidden(reason))
            }
            Outcome::Done(output) => {
                match (def.effect, changes.first()) {
                    (Effect::Read, None) => {}
                    (Effect::Read, Some(_)) => {
                        return Err(Error::internal(format!(
                            "read operation {} reported a change",
                            def.name
                        )));
                    }
                    (Effect::Write, None) => {
                        return Err(Error::internal(format!(
                            "write operation {} reported no change",
                            def.name
                        )));
                    }
                    (Effect::Write, Some(first)) => {
                        for change in &changes {
                            tenant
                                .append_change_event(&NewChangeEvent {
                                    entity_type: change.entity_type,
                                    entity_id: change.entity_id,
                                    operation: change.kind.as_str(),
                                    data: change.data.clone(),
                                    audience: &change.audience,
                                })
                                .await
                                .map_err(internal)?;
                        }
                        let summary =
                            attributed(&principal, format!("{} {}", def.name, first.label));
                        let event =
                            audit_event(&principal, via, &def, Some(first), "allowed", &summary);
                        tenant.append_audit_event(&event).await.map_err(internal)?;
                    }
                }
                if let Some((run, call_id)) = claimed {
                    tenant
                        .finish_tool_write(run, call_id, &output)
                        .await
                        .map_err(internal)?;
                }
                Ok(output)
            }
        };
        tenant.commit().await.map_err(internal)?;
        result
    }

    fn entry(&self, name: &str) -> Result<&dyn Entry> {
        self.entries
            .get(name)
            .map(Box::as_ref)
            .ok_or_else(|| Error::not_found(format!("there is no operation {name}")))
    }
}

/// The result a team's writing call returned the first time, when this call id was seen before.
async fn first_result(
    tenant: &mut gremlet_db::Tenant,
    run: Uuid,
    call_id: &str,
    def: &OperationDef,
) -> Result<Option<Value>> {
    match tenant.tool_write(run, call_id).await.map_err(internal)? {
        None => Ok(None),
        Some((operation, output)) => replayed(def, &operation, output).map(Some),
    }
}

/// An audit summary that names the agent of a team's call (section 9.3).
fn attributed(principal: &Principal, summary: String) -> String {
    match principal.team() {
        Some(caller) => format!("{summary} (by {} of the team)", caller.agent),
        None => summary,
    }
}

fn replayed(def: &OperationDef, operation: &str, output: Option<Value>) -> Result<Value> {
    if operation != def.name {
        return Err(Error::conflict(
            "this call id was used for another tool; call the tool again",
        ));
    }
    output.ok_or_else(|| Error::internal("a finished writing call has no result"))
}

/// Refuses a team's call before the operation runs: the refusal is audited, and the error says
/// what the agent can do.
async fn refuse(
    mut tenant: gremlet_db::Tenant,
    principal: &Principal,
    via: Via,
    def: &OperationDef,
    error: Error,
) -> Result<Value> {
    if !matches!(error.code, ErrorCode::Forbidden | ErrorCode::RateLimited) {
        return Err(error);
    }
    let summary = attributed(principal, error.message.clone());
    let event = audit_event(principal, via, def, None, "denied", &summary);
    tenant.append_audit_event(&event).await.map_err(internal)?;
    tenant.commit().await.map_err(internal)?;
    Err(error)
}

fn audit_event<'a>(
    principal: &Principal,
    via: Via,
    def: &OperationDef,
    resource: Option<&'a Change>,
    decision: &'a str,
    summary: &'a str,
) -> NewAuditEvent<'a> {
    let (principal_type, principal_id, on_behalf_of_member_id) = match principal {
        Principal::Member { member_id, .. } => ("member", member_id.uuid(), None),
        Principal::Team(caller) => ("team", caller.team_id.uuid(), Some(caller.member_id.uuid())),
    };
    NewAuditEvent {
        id: Uuid::now_v7(),
        occurred_at: OffsetDateTime::now_utc(),
        principal_type,
        principal_id,
        on_behalf_of_member_id,
        via: via.as_str(),
        operation: def.name,
        resource_type: resource.map(|change| change.entity_type),
        resource_id: resource.map(|change| change.entity_id),
        decision,
        summary,
    }
}
