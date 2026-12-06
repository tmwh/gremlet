use std::collections::BTreeMap;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use gremlet_core::id::{
    AgentId, ApprovalId, IssueId, MemberId, OrganizationId, RunId, TeamId, UserId,
};
use gremlet_core::model::{ApprovalState, Gate, Role, Via};
use gremlet_core::principal::{Principal, TeamCaller};
use gremlet_core::{Error, ErrorCode, Result};
use gremlet_db::{Db, NewAuditEvent, NewChangeEvent, ToolWriteClaim};
use schemars::{Schema, SchemaGenerator};
use serde_json::{Map, Value};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::blobs::BlobService;
use crate::github::GitHubService;
use crate::guardrails;
use crate::keys::Keyring;
use crate::operation::{
    Change, ChangeKind, Cx, Decision, Effect, HttpMethod, Operation, OperationDef,
};
use crate::platform::internal;
use crate::terminals::TerminalSettings;
use crate::toolset::{self, WriteLimits};
use gremlet_db::{Grants, Sight, Tenant};

/// `?` for a call that holds its transaction: rolls the transaction back before the error
/// returns.
macro_rules! or_abandon {
    ($tenant:expr, $result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => return abandon($tenant, error).await,
        }
    };
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

enum Outcome {
    Done(Value),
    Denied(String),
}

trait Entry: Send + Sync {
    fn def(&self) -> OperationDef;
    fn authorize<'a>(&'a self, cx: &'a mut Cx, input: Value) -> BoxFuture<'a, Result<Decision>>;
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

    fn authorize<'a>(&'a self, cx: &'a mut Cx, input: Value) -> BoxFuture<'a, Result<Decision>> {
        Box::pin(async move {
            let input: O::Input = serde_json::from_value(input).map_err(invalid)?;
            O::authorize(cx, &input).await
        })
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
#[derive(Clone, Copy)]
pub(crate) struct Services<'a> {
    pub db: &'a Db,
    pub keys: &'a Keyring,
    pub blobs: Option<&'a BlobService>,
    pub limits: &'a WriteLimits,
    pub terminals: TerminalSettings,
    pub pairing_lookups: &'a std::sync::Arc<crate::ops::PairingLookups>,
    pub device_lookups: &'a std::sync::Arc<crate::credentials::Throttle>,
    pub github: Option<&'a GitHubService>,
    pub push: &'a crate::notifications::PushService,
    pub drive_quota: Option<i64>,
}

/// The only way to run an operation. A call validates its input, opens a
/// transaction confined to the principal's organization, authorizes, executes,
/// writes the change-feed and audit rows, and commits (section 9.1).
#[derive(Default)]
pub struct Registry {
    entries: BTreeMap<&'static str, Box<dyn Entry>>,
    retried: AtomicU64,
}

/// What the caller's own grants open, for the sight its reads take: a member's, and empty for a
/// team's run, which reads its team's sight and never the grants of the member it acts for.
async fn caller_grants(principal: &Principal, tenant: &mut Tenant) -> Result<Grants> {
    match principal {
        Principal::Member { member_id, .. } => {
            tenant.grants_of(member_id.uuid()).await.map_err(internal)
        }
        Principal::Team(_) => Ok(Grants::default()),
    }
}

impl Registry {
    /// Every operation Gremlet has.
    pub fn standard() -> Self {
        Self::default()
            .with::<crate::ops::OrganizationGet>()
            .with::<crate::ops::MemberList>()
            .with::<crate::ops::MemberUpdate>()
            .with::<crate::ops::InvitationCreate>()
            .with::<crate::ops::InvitationList>()
            .with::<crate::ops::InvitationRevoke>()
            .with::<crate::ops::AccessGrantList>()
            .with::<crate::ops::AccessGrantAdd>()
            .with::<crate::ops::AccessGrantRemove>()
            .with::<crate::ops::IssueCreate>()
            .with::<crate::ops::IssueGet>()
            .with::<crate::ops::IssueChangesGet>()
            .with::<crate::ops::IssueChangeDiff>()
            .with::<crate::ops::IssueChangeDocument>()
            .with::<crate::ops::DeliverableSubmit>()
            .with::<crate::ops::DeliverableList>()
            .with::<crate::ops::DeliverableGet>()
            .with::<crate::ops::DeliverableReviewDecide>()
            .with::<crate::ops::DeliverableWithdraw>()
            .with::<crate::ops::IssueList>()
            .with::<crate::ops::IssueUpdate>()
            .with::<crate::ops::IssueAssign>()
            .with::<crate::ops::IssueMove>()
            .with::<crate::ops::IssueSendBack>()
            .with::<crate::ops::IssueAssignments>()
            .with::<crate::ops::IssueMarkRead>()
            .with::<crate::ops::NotificationList>()
            .with::<crate::ops::NotificationCountGet>()
            .with::<crate::ops::NotificationMarkRead>()
            .with::<crate::ops::NotificationMarkAllRead>()
            .with::<crate::ops::NotificationRulesGet>()
            .with::<crate::ops::NotificationRulesUpdate>()
            .with::<crate::ops::PushPublicKeyGet>()
            .with::<crate::ops::PushSubscriptionCreate>()
            .with::<crate::ops::PushSubscriptionList>()
            .with::<crate::ops::PushSubscriptionDelete>()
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
            .with::<crate::ops::LeftoverList>()
            .with::<crate::ops::LeftoverTake>()
            .with::<crate::ops::LeftoverDiscard>()
            .with::<crate::ops::AttachmentRead>()
            .with::<crate::ops::DriveList>()
            .with::<crate::ops::DriveRead>()
            .with::<crate::ops::DriveWrite>()
            .with::<crate::ops::DriveDelete>()
            .with::<crate::ops::DriveHistoryGet>()
            .with::<crate::ops::DriveRestore>()
            .with::<crate::ops::DriveUsageGet>()
            .with::<crate::ops::WorkerPairingConfirm>()
            .with::<crate::ops::WorkerPairingLookup>()
            .with::<crate::ops::WorkerList>()
            .with::<crate::ops::WorkerRemove>()
            .with::<crate::ops::WorkerPoolSet>()
            .with::<crate::ops::WorkerPoolList>()
            .with::<crate::ops::EnrollmentTokenCreate>()
            .with::<crate::ops::EnrollmentTokenList>()
            .with::<crate::ops::EnrollmentTokenRevoke>()
            .with::<crate::ops::ApiTokenCreate>()
            .with::<crate::ops::ApiTokenList>()
            .with::<crate::ops::ApiTokenRevoke>()
            .with::<crate::ops::ApiTokenScopesList>()
            .with::<crate::ops::MemberRevokeCredentials>()
            .with::<crate::ops::MemberDeactivate>()
            .with::<crate::ops::MemberReactivate>()
            .with::<crate::ops::MemberResponsibilitiesGet>()
            .with::<crate::ops::MemberPasswordReset>()
            .with::<crate::ops::DeviceRequestLookup>()
            .with::<crate::ops::DeviceRequestApprove>()
            .with::<crate::ops::DeviceRequestDeny>()
            .with::<crate::ops::OAuthRequestGet>()
            .with::<crate::ops::OAuthRequestApprove>()
            .with::<crate::ops::OAuthRequestDeny>()
            .with::<crate::ops::OAuthAuthorizationList>()
            .with::<crate::ops::OAuthAuthorizationRevoke>()
            .with::<crate::ops::ProjectCreate>()
            .with::<crate::ops::ProjectGet>()
            .with::<crate::ops::ProjectList>()
            .with::<crate::ops::ProjectUpdate>()
            .with::<crate::ops::ProjectIntakeGet>()
            .with::<crate::ops::ProjectIntakeSet>()
            .with::<crate::ops::ProjectNativeInstructionsSet>()
            .with::<crate::ops::ProjectArchive>()
            .with::<crate::ops::ProjectRepositoryAdd>()
            .with::<crate::ops::ProjectRepositoryList>()
            .with::<crate::ops::ProjectRepositoryRemove>()
            .with::<crate::ops::TeamCreate>()
            .with::<crate::ops::TeamGet>()
            .with::<crate::ops::TeamCredentialGet>()
            .with::<crate::ops::TeamList>()
            .with::<crate::ops::TeamUpdate>()
            .with::<crate::ops::TeamMove>()
            .with::<crate::ops::TeamArchive>()
            .with::<crate::ops::TemplateList>()
            .with::<crate::ops::TemplateGet>()
            .with::<crate::ops::TemplateCreate>()
            .with::<crate::ops::TemplatePublish>()
            .with::<crate::ops::TemplateSaveTeam>()
            .with::<crate::ops::TemplateArchive>()
            .with::<crate::ops::TemplateRestore>()
            .with::<crate::ops::TemplateInstantiatePreview>()
            .with::<crate::ops::TemplateInstantiate>()
            .with::<crate::ops::TemplateExport>()
            .with::<crate::ops::TemplateImportPreview>()
            .with::<crate::ops::TemplateImportApply>()
            .with::<crate::ops::TeamDismiss>()
            .with::<crate::ops::TeamKeep>()
            .with::<crate::ops::HiringPolicyList>()
            .with::<crate::ops::HiringPolicySet>()
            .with::<crate::ops::HiringPolicyEffective>()
            .with::<crate::ops::HireDraft>()
            .with::<crate::ops::HireUpdate>()
            .with::<crate::ops::HireWithdraw>()
            .with::<crate::ops::HireSubmit>()
            .with::<crate::ops::HireExecute>()
            .with::<crate::ops::HireGet>()
            .with::<crate::ops::HireList>()
            .with::<crate::ops::WorkspacePolicyGet>()
            .with::<crate::ops::WorkspacePolicySet>()
            .with::<crate::ops::WorkspacePolicyClear>()
            .with::<crate::ops::WorkspacePolicyResolve>()
            .with::<crate::ops::WorkerRepositoryList>()
            .with::<crate::ops::WorkerRepositoryPrefetch>()
            .with::<crate::ops::RelocationPreflight>()
            .with::<crate::ops::RelocationStart>()
            .with::<crate::ops::RelocationGet>()
            .with::<crate::ops::RelocationList>()
            .with::<crate::ops::RelocationCancel>()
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
            .with::<crate::ops::RunForceEnd>()
            .with::<crate::ops::RecoveryList>()
            .with::<crate::ops::HoldPlace>()
            .with::<crate::ops::HoldRelease>()
            .with::<crate::ops::HoldList>()
            .with::<crate::ops::WaitList>()
            .with::<crate::ops::WaitTimer>()
            .with::<crate::ops::WaitCommand>()
            .with::<crate::ops::WaitCancel>()
            .with::<crate::ops::PullRequestCreate>()
            .with::<crate::ops::PullRequestGet>()
            .with::<crate::ops::PullRequestUpdate>()
            .with::<crate::ops::PullRequestChecksGet>()
            .with::<crate::ops::PullRequestCheckLog>()
            .with::<crate::ops::PullRequestCommentList>()
            .with::<crate::ops::PullRequestCommentCreate>()
            .with::<crate::ops::PullRequestThreadResolve>()
            .with::<crate::ops::PullRequestMerge>()
            .with::<crate::ops::ReportRun>()
            .with::<crate::ops::OrganizationSettingsUpdate>()
            .with::<crate::ops::WorkerLoginList>()
            .with::<crate::ops::WorkerLoginNotice>()
            .with::<crate::ops::WorkerLoginAcknowledge>()
            .with::<crate::ops::WorkerLoginSignIn>()
            .with::<crate::ops::WorkerLoginSignOut>()
            .with::<crate::ops::WorkerLoginChoose>()
            .with::<crate::ops::WorkspaceTerminalOpen>()
            .with::<crate::ops::WorkspaceTerminalList>()
            .with::<crate::ops::WorkspaceTerminalAttach>()
            .with::<crate::ops::WorkspaceTerminalClose>()
            .with::<crate::ops::HarnessList>()
            .with::<crate::ops::ModelCatalogue>()
            .with::<crate::ops::OrganizationKeyList>()
            .with::<crate::ops::OrganizationKeySet>()
            .with::<crate::ops::OrganizationKeyDelete>()
            .with::<crate::ops::BudgetSet>()
            .with::<crate::ops::BudgetList>()
            .with::<crate::ops::BudgetArchive>()
            .with::<crate::ops::ModelPriceList>()
            .with::<crate::ops::ModelPriceSet>()
            .with::<crate::ops::UsageSummaryGet>()
            .with::<crate::ops::GitHubAppGet>()
            .with::<crate::ops::GitHubAppCreate>()
            .with::<crate::ops::GitHubInstallationConnect>()
            .with::<crate::ops::GitHubInstallationList>()
            .with::<crate::ops::GitHubInstallationRepositories>()
            .with::<crate::ops::TeamWaitsList>()
            .with::<crate::ops::RuleList>()
            .with::<crate::ops::RuleGet>()
            .with::<crate::ops::RuleUpsert>()
            .with::<crate::ops::RuleArchive>()
            .with::<crate::ops::RuleRollback>()
            .with::<crate::ops::MemoryList>()
            .with::<crate::ops::MemoryGet>()
            .with::<crate::ops::MemoryWrite>()
            .with::<crate::ops::MemoryDelete>()
            .with::<crate::ops::MemoryRestore>()
            .with::<crate::ops::ContextEffective>()
            .with::<crate::ops::AskQuestion>()
            .with::<crate::ops::AskSecret>()
            .with::<crate::ops::AskManualStep>()
            .with::<crate::ops::AskApproval>()
            .with::<crate::ops::AskWithdraw>()
            .with::<crate::ops::AskList>()
            .with::<crate::ops::AskGet>()
            .with::<crate::ops::AskAnswer>()
            .with::<crate::ops::ApprovalList>()
            .with::<crate::ops::ApprovalGet>()
            .with::<crate::ops::ApprovalDecide>()
            .with::<crate::ops::GatePolicyList>()
            .with::<crate::ops::GatePolicySet>()
    }

    /// How many transactions were run again because they ran into another one.
    pub fn transactions_retried(&self) -> u64 {
        self.retried.load(Ordering::Relaxed)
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

    /// Runs an operation in one transaction. A transaction that ran into another one (a
    /// deadlock or a serialization failure) did nothing, and is run again from the start, at
    /// most [`ATTEMPTS`] times in all, and the caller gets `try_again` when the last attempt
    /// fails the same way. An operation that reached outside the database before it failed
    /// (GitHub, the pairing lookups) is not run again: the caller gets `outcome_unknown`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn call(
        &self,
        services: Services<'_>,
        principal: Principal,
        via: Via,
        name: &str,
        input: Value,
        call_id: Option<&str>,
        session: bool,
    ) -> Result<Value> {
        let mut attempt = 1;
        loop {
            let outside = Arc::new(AtomicBool::new(false));
            let result = self
                .call_once(
                    services,
                    principal.clone(),
                    via,
                    name,
                    input.clone(),
                    call_id,
                    session,
                    &outside,
                )
                .await;
            match result {
                Err(error) if error.is_transient() => {
                    if outside.load(Ordering::Relaxed) {
                        return Err(Error::outcome_unknown(REACHED_OUTSIDE));
                    }
                    if attempt == ATTEMPTS {
                        return Err(collided());
                    }
                    attempt += 1;
                    self.retried.fetch_add(1, Ordering::Relaxed);
                    pause(attempt).await;
                }
                Err(error)
                    if error.code == ErrorCode::Internal && outside.load(Ordering::Relaxed) =>
                {
                    return Err(Error::outcome_unknown(REACHED_OUTSIDE));
                }
                result => return result,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn call_once(
        &self,
        services: Services<'_>,
        principal: Principal,
        via: Via,
        name: &str,
        input: Value,
        call_id: Option<&str>,
        session: bool,
        outside: &Arc<AtomicBool>,
    ) -> Result<Value> {
        let entry = self.entry(name)?;
        let def = entry.def();
        let mut tenant = services
            .db
            .begin_tenant(principal.org_id().uuid())
            .await
            .map_err(internal)?;
        let mut claimed = None;
        let mut requested = None;
        if let Some(caller) = principal.team() {
            if let Err(error) = toolset::admit(&mut tenant, caller, &def).await {
                return refuse(tenant, &principal, via, &def, error).await;
            }
            if def.name == guardrails::ASK_APPROVAL {
                let (inner, inner_input, summary) =
                    or_abandon!(tenant, self.requested_call(&input));
                if let Err(error) = toolset::admit(&mut tenant, caller, &inner).await {
                    return refuse(tenant, &principal, via, &def, error).await;
                }
                requested = Some((inner, inner_input, summary));
            }
            if def.effect == Effect::Write {
                let call_id = or_abandon!(
                    tenant,
                    call_id.ok_or_else(|| Error::internal(
                        "a team's writing call carries its call id"
                    ))
                );
                let run = caller.run_id.uuid();
                if let Some(output) =
                    or_abandon!(tenant, first_result(&mut tenant, run, call_id, &def).await)
                {
                    tenant.commit().await.map_err(internal)?;
                    return Ok(output);
                }
                if let Err(error) = toolset::within_limits(
                    &mut tenant,
                    run,
                    caller.team_id.uuid(),
                    def.name,
                    services.limits,
                )
                .await
                {
                    return refuse(tenant, &principal, via, &def, error).await;
                }
                let claim = tenant
                    .claim_tool_write(run, call_id, caller.team_id.uuid(), def.name)
                    .await
                    .map_err(internal);
                match or_abandon!(tenant, claim) {
                    ToolWriteClaim::Claimed => claimed = Some((run, call_id)),
                    ToolWriteClaim::Done { operation, output } => {
                        tenant.commit().await.map_err(internal)?;
                        return replayed(&def, &operation, output);
                    }
                }
            }
        }
        let grants = caller_grants(&principal, &mut tenant).await?;
        let mut cx = Cx {
            principal,
            grants,
            tenant,
            keys: services.keys.clone(),
            changes: Vec::new(),
            blobs: services.blobs.cloned(),
            terminals: services.terminals,
            pairing_lookups: services.pairing_lookups.clone(),
            device_lookups: services.device_lookups.clone(),
            github: services.github.cloned(),
            push: services.push.clone(),
            drive_quota: services.drive_quota,
            outside: outside.clone(),
            session,
        };
        let outcome = match cx.principal.team().cloned() {
            Some(caller) if def.effect == Effect::Write => {
                let (target, input, summary) = requested.unwrap_or((def, input, None));
                self.guard(&mut cx, &caller, target, input, summary).await
            }
            _ => entry.run(&mut cx, input).await,
        };
        let Cx {
            principal,
            mut tenant,
            changes,
            ..
        } = cx;
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                let _ = tenant.rollback().await;
                return Err(error);
            }
        };
        let result = match outcome {
            Outcome::Denied(reason) => {
                let event = audit_event(&principal, via, &def, None, "denied", &reason);
                tenant.append_audit_event(&event);
                Err(Error::forbidden(reason))
            }
            Outcome::Done(output) => {
                match (def.effect, changes.first()) {
                    (Effect::Read, None) => {}
                    (Effect::Read, Some(_)) => {
                        let error = Error::internal(format!(
                            "read operation {} reported a change",
                            def.name
                        ));
                        return abandon(tenant, error).await;
                    }
                    (Effect::Write, None) => {
                        let error = Error::internal(format!(
                            "write operation {} reported no change",
                            def.name
                        ));
                        return abandon(tenant, error).await;
                    }
                    (Effect::Write, Some(first)) => {
                        let summary =
                            attributed(&principal, format!("{} {}", def.name, first.label));
                        let recorded =
                            record(&mut tenant, &principal, via, &def, &changes, &summary).await;
                        or_abandon!(tenant, recorded);
                    }
                }
                if let Some((run, call_id)) = claimed {
                    let finished = tenant
                        .finish_tool_write(run, call_id, &output)
                        .await
                        .map_err(internal);
                    or_abandon!(tenant, finished);
                }
                Ok(output)
            }
        };
        tenant.commit().await.map_err(internal)?;
        result
    }

    /// The call an ask.approval names: its operation, its input, and the team's summary.
    fn requested_call(&self, input: &Value) -> Result<(OperationDef, Value, Option<String>)> {
        let tool = input
            .get("tool")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let def = self
            .definitions()
            .find(|def| def.exposure.mcp_injected && def.tool_name() == tool)
            .ok_or_else(|| Error::not_found(format!("there is no tool {tool} for this team")))?;
        if def.effect != Effect::Write || def.name == guardrails::ASK_APPROVAL {
            return Err(Error::invalid_input(format!(
                "{tool} needs no approval: call it directly"
            )));
        }
        let summary = input
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let call = input.get("input").cloned().unwrap_or(Value::Null);
        Ok((def, call, Some(summary)))
    }

    /// A team's writing call: refused when it would raise the team's own permissions, stored
    /// for approval when the team asked for that or a gate stops it, and run otherwise.
    async fn guard(
        &self,
        cx: &mut Cx,
        caller: &TeamCaller,
        def: OperationDef,
        input: Value,
        summary: Option<String>,
    ) -> Result<Outcome> {
        let entry = self.entry(def.name)?;
        if let Some(reason) = guardrails::escalation(cx.tenant(), caller, def.name, &input).await? {
            return Ok(Outcome::Denied(reason));
        }
        if summary.is_none()
            && let Some(reason) = guardrails::change_only_a_person_makes(caller, def.name, &input)
        {
            return Ok(Outcome::Denied(reason));
        }
        let gate = guardrails::gate_of(def.name, &input);
        let gated = match gate {
            Some(gate) => guardrails::gate_on(cx.tenant(), caller.team_id.uuid(), gate).await?,
            None => false,
        };
        if summary.is_none() && !gated {
            return entry.run(cx, input).await;
        }
        if let Decision::Deny(reason) = entry.authorize(cx, input.clone()).await? {
            return Ok(Outcome::Denied(reason));
        }
        let base = match gate {
            Some(Gate::ContextChange) => crate::ops::rule_base(cx, def.name, &input).await?,
            _ => None,
        };
        let output = guardrails::request_approval(
            cx,
            caller,
            guardrails::CallRequest {
                def,
                input,
                summary,
                gate: gate.filter(|_| gated),
                definition_hash: self.definition_hash(&def),
                base,
                approver: None,
            },
        )
        .await?;
        Ok(Outcome::Done(output))
    }

    /// The hash of what an operation is to a model: its name, its text, and its input schema.
    pub(crate) fn definition_hash(&self, def: &OperationDef) -> String {
        let mut generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
        let input = self
            .schemas(def.name, &mut generator)
            .map(|(input, _)| serde_json::to_value(input).unwrap_or_default())
            .unwrap_or_default();
        let definitions = serde_json::to_value(generator.definitions()).unwrap_or_default();
        guardrails::digest(&guardrails::canonical(&serde_json::json!({
            "name": def.name,
            "summary": def.summary,
            "description": def.description,
            "input": input,
            "definitions": definitions,
        })))
    }

    /// Runs an approved call once, unchanged, as the team that made it, and records how it
    /// ended on the approval. Does nothing for an approval that is not approved and waiting.
    /// A transaction that ran into another one is run again like an operation's; when it
    /// still cannot finish, the approval stays approved and the sweep runs it after its grace.
    /// A call that fails while it runs, or after it reached outside the database and its result
    /// could not be recorded, is rolled back to a savepoint taken after the approval was
    /// locked and recorded as failed in that same transaction, so no other runner waiting on
    /// the lock finds it still approved. One that reached outside the database first is
    /// recorded with what to check, so neither the sweep nor a retry runs it a second time.
    pub(crate) async fn execute_approval(
        &self,
        services: Services<'_>,
        org: OrganizationId,
        id: ApprovalId,
    ) -> Result<()> {
        let mut attempt = 1;
        loop {
            let outside = Arc::new(AtomicBool::new(false));
            match self
                .execute_approval_once(services, org, id, &outside, None)
                .await
            {
                Err(_) if outside.load(Ordering::Relaxed) => {
                    return self.fail_approval(services, org, id, &outside).await;
                }
                Err(error) if error.is_transient() => {
                    if attempt == ATTEMPTS {
                        tracing::warn!(%org, %id, "an approved call is left for the sweep");
                        return Ok(());
                    }
                    attempt += 1;
                    self.retried.fetch_add(1, Ordering::Relaxed);
                    pause(attempt).await;
                }
                result => return result,
            }
        }
    }

    /// Records an approved call that reached outside the database as failed, with what to
    /// check, when the transaction it ran in could not commit: one row in a new
    /// transaction, run again when it runs into another. When that still fails, the approval
    /// stays approved and the sweep runs it again after its grace.
    async fn fail_approval(
        &self,
        services: Services<'_>,
        org: OrganizationId,
        id: ApprovalId,
        outside: &Arc<AtomicBool>,
    ) -> Result<()> {
        let mut attempt = 1;
        loop {
            match self
                .execute_approval_once(services, org, id, outside, Some(REACHED_OUTSIDE))
                .await
            {
                Err(error) if error.is_transient() && attempt < ATTEMPTS => {
                    attempt += 1;
                    self.retried.fetch_add(1, Ordering::Relaxed);
                    pause(attempt).await;
                }
                result => return result,
            }
        }
    }

    async fn execute_approval_once(
        &self,
        services: Services<'_>,
        org: OrganizationId,
        id: ApprovalId,
        outside: &Arc<AtomicBool>,
        failed: Option<&str>,
    ) -> Result<()> {
        let mut tenant = services
            .db
            .begin_tenant(org.uuid())
            .await
            .map_err(internal)?;
        let locked = tenant.lock_approval(id.uuid()).await.map_err(internal);
        let Some(row) = or_abandon!(tenant, locked) else {
            let _ = tenant.rollback().await;
            return Ok(());
        };
        if row.state != ApprovalState::Approved.as_str()
            || row.gate.as_deref() == Some(Gate::HarnessPermission.as_str())
        {
            let _ = tenant.rollback().await;
            return Ok(());
        }
        let attempt = match failed {
            Some(reason) => Attempt::Refused(tenant, reason.to_owned()),
            None => {
                self.attempt_approved(tenant, &services, org, &row, outside)
                    .await?
            }
        };
        let (mut tenant, reason) = match attempt {
            Attempt::Ran {
                mut tenant,
                savepoint,
                principal,
                def,
                output,
                changes,
            } => {
                let finished = async {
                    if let Some(first) = changes.first() {
                        let approver = row
                            .decided_by_member_id
                            .map(|member| MemberId::from_uuid(member).to_string())
                            .unwrap_or_default();
                        let summary = attributed(
                            &principal,
                            format!("{} {}, approved by {approver}", def.name, first.label),
                        );
                        record(
                            &mut tenant,
                            &principal,
                            Via::McpInjected,
                            &def,
                            &changes,
                            &summary,
                        )
                        .await?;
                    }
                    if !tenant
                        .finish_approval(row.id, ApprovalState::Executed.as_str(), &output)
                        .await
                        .map_err(internal)?
                    {
                        return Ok(false);
                    }
                    announce_finished(&mut tenant, row.id, &output).await?;
                    Ok(true)
                }
                .await;
                match finished {
                    Ok(true) => return tenant.commit().await.map_err(internal),
                    Ok(false) => {
                        let _ = tenant.rollback().await;
                        return Ok(());
                    }
                    Err(_) if outside.load(Ordering::Relaxed) => {
                        let rolled = tenant.roll_back_to(savepoint).await.map_err(internal);
                        or_abandon!(tenant, rolled);
                        (tenant, REACHED_OUTSIDE.to_owned())
                    }
                    Err(error) => {
                        let _ = tenant.rollback().await;
                        return Err(error);
                    }
                }
            }
            Attempt::Refused(tenant, reason) => (tenant, reason),
        };
        let result = serde_json::json!({ "error": reason });
        let finished = tenant
            .finish_approval(row.id, ApprovalState::Failed.as_str(), &result)
            .await
            .map_err(internal);
        if !or_abandon!(tenant, finished) {
            let _ = tenant.rollback().await;
            return Ok(());
        }
        tenant.commit().await.map_err(internal)?;
        let mut attempt = 1;
        loop {
            let mut tenant = services
                .db
                .begin_tenant(org.uuid())
                .await
                .map_err(internal)?;
            match announce_finished(&mut tenant, row.id, &result).await {
                Ok(()) => return tenant.commit().await.map_err(internal),
                Err(error) if error.is_transient() && attempt < ATTEMPTS => {
                    attempt += 1;
                    self.retried.fetch_add(1, Ordering::Relaxed);
                    pause(attempt).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// The stored call, run in the transaction as the team that made it.
    async fn attempt_approved(
        &self,
        mut tenant: gremlet_db::Tenant,
        services: &Services<'_>,
        org: OrganizationId,
        row: &gremlet_db::ApprovalRow,
        outside: &Arc<AtomicBool>,
    ) -> Result<Attempt> {
        let Some(def) = self.definition(&row.operation) else {
            return Ok(Attempt::Refused(
                tenant,
                format!("{} no longer exists", row.operation),
            ));
        };
        if self.definition_hash(&def) != row.definition_hash {
            return Ok(Attempt::Refused(
                tenant,
                format!(
                    "{} changed after the call was approved, so it did not run; ask again",
                    row.operation
                ),
            ));
        }
        if guardrails::digest(&guardrails::canonical(&row.arguments)) != row.arguments_hash {
            return Ok(Attempt::Refused(
                tenant,
                "the stored arguments do not match their hash".to_owned(),
            ));
        }
        let (Some(run_id), Some(agent_id), Some(member_id)) = (
            row.run_id,
            row.requested_by_agent_id,
            row.decided_by_member_id,
        ) else {
            return Ok(Attempt::Refused(
                tenant,
                "the approval does not name its run, agent, and decider".to_owned(),
            ));
        };
        let member = tenant.member_by_id(member_id).await.map_err(internal);
        let Some(decider) = or_abandon!(tenant, member) else {
            return Ok(Attempt::Refused(
                tenant,
                "the member who approved is no longer in the organization".to_owned(),
            ));
        };
        if guardrails::grants_permissions(def.name, &row.arguments)
            && !matches!(decider.role.parse::<Role>(), Ok(Role::Owner | Role::Admin))
        {
            return Ok(Attempt::Refused(
                tenant,
                "only an owner or admin can approve a change to a team's grants, repository \
                 access, member, harness, worker target, or reporting line: the person who \
                 approved is neither, so nothing changed"
                    .to_owned(),
            ));
        }
        let run = tenant
            .get_run(run_id)
            .await
            .map_err(internal)
            .and_then(|run| run.ok_or_else(|| internal("an approval's run is gone")));
        let run = or_abandon!(tenant, run);
        let bounds = crate::toolset::team_bounds(&mut tenant, row.requested_by_team_id).await;
        let (groups, projects, teams) = or_abandon!(tenant, bounds);
        let caller = TeamCaller {
            org_id: org,
            team_id: TeamId::from_uuid(row.requested_by_team_id),
            agent_id: AgentId::from_uuid(agent_id),
            agent: row.requested_by_agent.clone(),
            lead: true,
            extra_tools: Vec::new(),
            run_id: RunId::from_uuid(run_id),
            attempt: u32::try_from(run.current_attempt).unwrap_or_default(),
            issue_id: IssueId::from_uuid(row.issue_id),
            member_id: MemberId::from_uuid(member_id),
            groups,
            projects,
            teams,
        };
        let escalation =
            guardrails::escalation(&mut tenant, &caller, def.name, &row.arguments).await;
        if let Some(reason) = or_abandon!(tenant, escalation) {
            return Ok(Attempt::Refused(tenant, reason));
        }
        let entry = or_abandon!(tenant, self.entry(def.name));
        let savepoint = tenant.savepoint().await.map_err(internal);
        let savepoint = or_abandon!(tenant, savepoint);
        let grants = Grants::default();
        let mut cx = Cx {
            principal: Principal::Team(Box::new(caller)),
            grants,
            tenant,
            keys: services.keys.clone(),
            changes: Vec::new(),
            blobs: services.blobs.cloned(),
            terminals: services.terminals,
            pairing_lookups: services.pairing_lookups.clone(),
            device_lookups: services.device_lookups.clone(),
            github: services.github.cloned(),
            push: services.push.clone(),
            drive_quota: services.drive_quota,
            outside: outside.clone(),
            session: false,
        };
        let reason = match entry.run(&mut cx, row.arguments.clone()).await {
            Ok(Outcome::Done(output)) => {
                return Ok(Attempt::Ran {
                    tenant: cx.tenant,
                    savepoint,
                    principal: cx.principal,
                    def,
                    output,
                    changes: cx.changes,
                });
            }
            Ok(Outcome::Denied(reason)) => reason,
            Err(error) if error.code == ErrorCode::Internal && outside.load(Ordering::Relaxed) => {
                REACHED_OUTSIDE.to_owned()
            }
            Err(error) if error.code == ErrorCode::Internal => {
                return abandon(cx.tenant, error).await;
            }
            Err(error) => error.message,
        };
        let mut tenant = cx.tenant;
        let rolled = tenant.roll_back_to(savepoint).await.map_err(internal);
        or_abandon!(tenant, rolled);
        Ok(Attempt::Refused(tenant, reason))
    }

    /// Dismisses an idle team hired on demand (section 9.11) when its managing team's idle time
    /// has passed: as the platform, on behalf of the managing team's responsible member, and
    /// audited like team.dismiss. True when it dismissed the team.
    pub(crate) async fn dismiss_idle_team(
        &self,
        services: Services<'_>,
        org: OrganizationId,
        idle: &gremlet_db::IdleTeamRow,
    ) -> Result<bool> {
        let mut tenant = services
            .db
            .begin_tenant(org.uuid())
            .await
            .map_err(internal)?;
        let Some(parent) = idle.parent_team_id else {
            return Ok(false);
        };
        let Some(managing) = tenant
            .get_team(parent, &Sight::all())
            .await
            .map_err(internal)?
        else {
            return Ok(false);
        };
        let Some(member) = tenant
            .member_by_id(managing.responsible_member_id)
            .await
            .map_err(internal)?
        else {
            return Ok(false);
        };
        let grants = or_abandon!(tenant, tenant.grants_of(member.id).await.map_err(internal));
        let mut cx = Cx {
            principal: Principal::Member {
                org_id: org,
                member_id: MemberId::from_uuid(member.id),
                user_id: UserId::from_uuid(member.user_id),
                role: member.role.parse().map_err(internal)?,
            },
            grants,
            tenant,
            keys: services.keys.clone(),
            changes: Vec::new(),
            blobs: services.blobs.cloned(),
            terminals: services.terminals,
            pairing_lookups: services.pairing_lookups.clone(),
            device_lookups: services.device_lookups.clone(),
            github: services.github.cloned(),
            push: services.push.clone(),
            drive_quota: services.drive_quota,
            outside: Arc::default(),
            session: false,
        };
        let dismissed = crate::ops::dismiss_if_idle(&mut cx, idle).await;
        let Some(summary) = or_abandon!(cx.tenant, dismissed) else {
            let _ = cx.tenant.rollback().await;
            return Ok(false);
        };
        let Cx {
            mut tenant,
            principal,
            changes,
            ..
        } = cx;
        let recorded = record(
            &mut tenant,
            &principal,
            Via::System,
            &crate::ops::TeamDismiss::DEF,
            &changes,
            &summary,
        )
        .await;
        or_abandon!(tenant, recorded);
        tenant.commit().await.map_err(internal)?;
        Ok(true)
    }

    fn entry(&self, name: &str) -> Result<&dyn Entry> {
        self.entries
            .get(name)
            .map(Box::as_ref)
            .ok_or_else(|| Error::not_found(format!("there is no operation {name}")))
    }
}

/// Wakes what waited on a finished approval and publishes its change.
async fn announce_finished(
    tenant: &mut gremlet_db::Tenant,
    id: Uuid,
    result: &Value,
) -> Result<()> {
    let row = tenant
        .get_approval(id)
        .await
        .map_err(internal)?
        .ok_or_else(|| internal("an approval being run is gone"))?;
    guardrails::settle(tenant, &row, serde_json::json!({ "result": result })).await?;
    let change = crate::ops::approval_change(row, ChangeKind::Updated)?;
    crate::orchestration::publish(tenant, &[change]).await
}

/// How many times a transaction that ran into another one is run in all.
const ATTEMPTS: u32 = 3;

/// Why a change that reached outside the database and then failed is not run again.
const REACHED_OUTSIDE: &str = "this change reached a service outside the platform (GitHub, or \
    the pairing lookup) before it failed, so that service may already have taken it; check \
    there before sending it again";

/// What the caller gets when an operation could not finish beside the changes it ran into.
fn collided() -> Error {
    Error::try_again(
        "another change ran at the same moment and nothing was done; send the same request again",
    )
}

/// Waits before attempt `attempt`: a little longer each time, with jitter, so two
/// transactions that ran into each other do not meet again.
async fn pause(attempt: u32) {
    let mut jitter = [0u8; 1];
    getrandom::fill(&mut jitter).expect("the operating system provides randomness");
    let millis = u64::from(attempt) * 20 + u64::from(jitter[0] % 30);
    tokio::time::sleep(std::time::Duration::from_millis(millis)).await;
}

/// How running an approved call went.
enum Attempt {
    /// It ran; its changes are not recorded yet, and the savepoint taken before it is still
    /// there to go back to if recording them fails.
    Ran {
        tenant: gremlet_db::Tenant,
        savepoint: gremlet_db::Savepoint,
        principal: Principal,
        def: OperationDef,
        output: Value,
        changes: Vec<Change>,
    },
    /// It was refused before it ran, or failed while it ran and what it did is rolled back to
    /// the savepoint taken before it; the transaction still holds the approval's lock.
    Refused(gremlet_db::Tenant, String),
}

/// Writes a call's change-feed rows and its audit row.
async fn record(
    tenant: &mut gremlet_db::Tenant,
    principal: &Principal,
    via: Via,
    def: &OperationDef,
    changes: &[Change],
    summary: &str,
) -> Result<()> {
    for change in changes {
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
    let event = audit_event(principal, via, def, changes.first(), "allowed", summary);
    tenant.append_audit_event(&event);
    Ok(())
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
        return abandon(tenant, error).await;
    }
    let summary = attributed(principal, error.message.clone());
    let event = audit_event(principal, via, def, None, "denied", &summary);
    tenant.append_audit_event(&event);
    tenant.commit().await.map_err(internal)?;
    Err(error)
}

/// Ends a call's transaction that failed, so its row locks are gone before the error goes back
/// to the caller, or before [`Registry::call`] runs the operation again.
async fn abandon<T>(tenant: gremlet_db::Tenant, error: Error) -> Result<T> {
    if let Err(rollback) = tenant.rollback().await {
        tracing::warn!(%rollback, "cannot roll back a call's transaction; its connection is dropped");
    }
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
