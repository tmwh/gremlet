//! Row-level security at the database level (architecture section 8.1): every
//! table that holds organization data is covered by a policy, and a tenant
//! transaction can neither read nor write another organization's rows, whatever
//! the query says. The per-operation cross-tenant suite is in gremlet-ops.

use gremlet_db::testing::TestDatabase;
use std::time::SystemTime;

use gremlet_core::blob::BlobHash;
use gremlet_core::worker::{NewPairing, Registration, WorkerStore};
use gremlet_db::{
    Db, DevicePoll, DriveScope, GrantSubject, GrantTarget, NewAccountLimit, NewAcknowledgement,
    NewAgent, NewApiToken, NewApproval, NewAsk, NewAttachment, NewAuditEvent, NewBudget,
    NewChangeEvent, NewCheckpoint, NewCommand, NewComment, NewDeviceRequest, NewDriveVersion,
    NewEnrollmentToken, NewEvent, NewGatePolicy, NewGitCredentialGrant, NewGitHubInstallation,
    NewHarnessKey, NewHold, NewInvitation, NewIssue, NewLogin, NewManifest, NewModelPrice,
    NewOAuthToken, NewOrganizationKey, NewProject, NewProjectRepository, NewPullRequest,
    NewRelocation, NewRuleVersion, NewSecret, NewSignInTerminal, NewTeam, NewTemplate,
    NewTemplateChild, NewTemplateVersion, NewTrigger, NewUsage, NewWait, NewWorkspaceTerminal,
    PairingConfirmation, ReportedLogins, RuleOwner, SecretScope, WorkerPlacement,
};
use sqlx::{AssertSqlSafe, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

/// Tables that hold no organization data. Any other table needs `org_id` and the
/// tenant policy; adding a table here is a decision a reviewer should see.
const NOT_TENANT_DATA: &[&str] = &[
    "_sqlx_migrations",
    "app_user",
    // An MCP client's request for access, made before any organization is chosen; approving it
    // names the organization, and the tokens it gives are tenant data (section 9.4).
    "authorization_request",
    "client_session",
    // A CLI sign-in, created and polled before any organization is chosen; approving it names
    // the organization, and the tokens it gives are tenant data (section 10.1).
    "device_request",
    // Instance-level worker authentication, read before an organization is
    // known (architecture section 4.2). The worker table is tenant data.
    "github_app",
    // Read when a GitHub webhook arrives, before its organization is known: which
    // organization connected an installation, and the deliveries already handled (14.4).
    "github_installation_route",
    "github_setup_state",
    "github_webhook_delivery",
    "instance",
    "instance_secret",
    "instance_setup",
    // Read when an invitation link is opened, before its organization is known: which
    // organization an invitation's token hash belongs to (section 8.3).
    "invitation_route",
    // Which master key the database was set up with, checked at start (section 10.5).
    "master_key_check",
    // The MCP clients the instance knows: registered ones and metadata documents it read,
    // shared by every organization (section 9.4).
    "oauth_client",
    // When each organization next needs the orchestrator: a time per organization, written
    // only through orchestration_wake, which touches the caller's own row (section 5.3).
    "orchestration_due",
    // A password reset link: the password is the person's on the whole instance, so the link
    // is not one organization's; it names the organization and the member who made it.
    "password_reset",
    "worker_challenge",
    "worker_key",
    "worker_pairing",
    "worker_token",
];

/// The column that names a tenant table's organization.
fn tenant_column(table: &str) -> &'static str {
    if table == "organization" {
        "id"
    } else {
        "org_id"
    }
}

async fn tables(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT relname::text FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p') ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .expect("the catalog can be read")
}

/// Partitions of a partitioned table. Each has its own tenant policy, but the seed reaches
/// them only through their parent, which spreads rows across them by hash.
async fn partitions(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT relname::text FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relispartition ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .expect("the catalog can be read")
}

async fn tenant_tables(pool: &PgPool) -> Vec<String> {
    tables(pool)
        .await
        .into_iter()
        .filter(|table| !NOT_TENANT_DATA.contains(&table.as_str()))
        .collect()
}

struct Org {
    id: Uuid,
    member_id: Uuid,
}

async fn seed(db: &Db, slug: &str, prefix: &str) -> Org {
    let system = db.system();
    let org = Org {
        id: Uuid::now_v7(),
        member_id: Uuid::now_v7(),
    };
    let user_id = Uuid::now_v7();
    system
        .create_user(user_id, &format!("{slug}@example.com"), slug, None)
        .await
        .expect("user");
    system
        .create_session(
            Uuid::now_v7(),
            user_id,
            slug.as_bytes(),
            "web",
            OffsetDateTime::now_utc() + Duration::days(1),
        )
        .await
        .expect("session");
    system
        .create_organization(org.id, slug, slug, prefix)
        .await
        .expect("organization");
    system
        .add_member(org.member_id, org.id, user_id, "owner")
        .await
        .expect("member");

    let code = format!("{prefix}23456");
    let mut public_key = [0; 32];
    public_key[..prefix.len()].copy_from_slice(prefix.as_bytes());
    db.create_pairing(NewPairing {
        id: Uuid::now_v7(),
        code: code.clone(),
        poll_secret_hash: [1; 32],
        registration: Registration {
            public_key,
            hostname: format!("{slug}-host"),
            os: "linux".to_owned(),
            arch: "x86_64".to_owned(),
            worker_version: "0.0.0".to_owned(),
        },
        created_at: SystemTime::now(),
        expires_at: SystemTime::now() + std::time::Duration::from_secs(600),
    })
    .await
    .expect("pairing");

    let mut tenant = db.begin_tenant(org.id).await.expect("tenant");
    let worker_id = Uuid::now_v7();
    let confirmed = tenant
        .confirm_worker_pairing(
            &code,
            worker_id,
            &WorkerPlacement {
                owner_member_id: Some(org.member_id),
                name: None,
                pool: None,
                labels: &serde_json::json!({}),
                created_by_member_id: Some(org.member_id),
            },
        )
        .await
        .expect("worker");
    assert!(matches!(confirmed, PairingConfirmation::Confirmed(_)));
    let hash = BlobHash::digest(b"seed");
    tenant.index_blob(hash, 4, 0).await.expect("blob");
    tenant
        .record_blob_upload(hash, worker_id)
        .await
        .expect("upload receipt");
    tenant
        .create_enrollment_token(&NewEnrollmentToken {
            id: Uuid::now_v7(),
            token_hash: &[prefix.as_bytes()[0]; 32],
            description: "seed",
            pool: None,
            labels: &serde_json::json!({}),
            max_uses: 1,
            expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
            created_by_member_id: Some(org.member_id),
        })
        .await
        .expect("enrollment token");
    tenant
        .create_api_token(&NewApiToken {
            id: Uuid::now_v7(),
            member_id: org.member_id,
            token_hash: &[prefix.as_bytes()[0] + 1; 32],
            name: "seed",
            last4: "seed",
            audiences: &["api".to_owned()],
            scopes: &["read".to_owned()],
            expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
        })
        .await
        .expect("personal access token");
    let signed_in_at = OffsetDateTime::now_utc();
    tenant
        .create_oauth_token(&NewOAuthToken {
            id: Uuid::now_v7(),
            member_id: org.member_id,
            client_id: "gremlet-cli",
            family_id: Uuid::now_v7(),
            access_hash: &[prefix.as_bytes()[0] + 2; 32],
            refresh_hash: &[prefix.as_bytes()[0] + 3; 32],
            audiences: &["api".to_owned()],
            scopes: &["read".to_owned()],
            signed_in_at,
            access_expires_at: signed_in_at + Duration::hours(1),
            refresh_expires_at: signed_in_at + Duration::days(30),
            family_expires_at: signed_in_at + Duration::days(90),
        })
        .await
        .expect("OAuth token");
    let project = Uuid::now_v7();
    tenant
        .insert_project(&NewProject {
            id: project,
            key: &format!("{prefix}X"),
            name: "Seed",
            instructions: "",
            default_pool: None,
            visibility: "organization",
            settings: &serde_json::json!({}),
            created_by_member_id: Some(org.member_id),
        })
        .await
        .expect("project");
    let repository = Uuid::now_v7();
    tenant
        .insert_project_repository(&NewProjectRepository {
            id: repository,
            project_id: project,
            provider: "git",
            remote_url: "https://git.example.com/seed.git",
            github_repository_id: None,
            default_branch: "main",
        })
        .await
        .expect("project repository");
    tenant
        .record_repository_rule_sync(&gremlet_db::RepositoryRuleSyncRow {
            project_repository_id: repository,
            branch: Some("main".to_owned()),
            commit: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
            note: None,
            synced_at: time::OffsetDateTime::now_utc(),
            rejected: serde_json::json!([]),
        })
        .await
        .expect("repository rule sync");
    let team = Uuid::now_v7();
    tenant
        .insert_team(&NewTeam {
            id: team,
            project_id: project,
            parent_team_id: None,
            reports_to_member_id: Some(org.member_id),
            name: "Seed",
            slug: "seed",
            purpose: "",
            harness: "codex",
            harness_version_pin: None,
            disciplines: &[],
            instructions: "",
            repo_access: "none",
            origin: "standing",
            target_worker_id: None,
            target_pool: None,
            responsible_member_id: org.member_id,
            visibility: "organization",
            settings: &serde_json::json!({}),
        })
        .await
        .expect("team");
    tenant
        .replace_team_grants(team, &[("staffing".to_owned(), String::new())])
        .await
        .expect("team grant");
    tenant
        .add_access_grant(
            GrantTarget::Project(project),
            GrantSubject::Member(org.member_id),
            None,
        )
        .await
        .expect("access grant");
    tenant
        .create_invitation(&NewInvitation {
            id: Uuid::now_v7(),
            role: "member",
            email: Some(&format!("invitee@{slug}.example")),
            token_hash: &[prefix.as_bytes()[0]; 32],
            invited_by_member_id: org.member_id,
            lifetime_seconds: Duration::days(7).as_seconds_f64(),
        })
        .await
        .expect("invitation");
    let agent = Uuid::now_v7();
    tenant
        .insert_agent(&NewAgent {
            id: agent,
            team_id: team,
            kind: "lead",
            name: "Seed",
            handle: "lead",
            avatar_seed: "seed",
            role_description: "",
            instructions: "",
            model: None,
            effort: None,
            tools: None,
            repo_access: None,
        })
        .await
        .expect("agent");
    tenant
        .set_team_repository_access(team, project, &[(repository, "write")])
        .await
        .expect("team repository access");
    tenant
        .set_agent_repository_access(agent, team, project, &[(repository, "read")])
        .await
        .expect("agent repository access");
    tenant
        .insert_team_revision(team, 1, &serde_json::json!({}), Some(org.member_id))
        .await
        .expect("team revision");
    let mut versions = Vec::new();
    for slug in ["seed-child", "seed-parent"] {
        let template = Uuid::now_v7();
        assert!(
            tenant
                .insert_template(&NewTemplate {
                    id: template,
                    slug,
                    name: "Seed",
                    description: "",
                    source: "authored",
                    current_version: 1,
                    created_by_member_id: Some(org.member_id),
                })
                .await
                .expect("team template")
        );
        let version = Uuid::now_v7();
        tenant
            .insert_template_version(&NewTemplateVersion {
                id: version,
                template_id: template,
                version: 1,
                node: &serde_json::json!({ "name": "Seed" }),
                project: None,
                note: "",
                published_by_member_id: Some(org.member_id),
            })
            .await
            .expect("team template version");
        versions.push((template, version));
    }
    tenant
        .insert_template_child(&NewTemplateChild {
            id: Uuid::now_v7(),
            parent_version_id: versions[1].1,
            key: "child",
            position: 0,
            child_template_id: versions[0].0,
            child_version_id: versions[0].1,
            min_standing: 1,
            max_total: 2,
            project: "inherit",
        })
        .await
        .expect("team template child");
    tenant
        .set_team_template(team, versions[1].1, None)
        .await
        .expect("team template link");
    tenant
        .put_workspace_policy(&gremlet_db::NewWorkspacePolicy {
            id: Uuid::now_v7(),
            project_id: project,
            team_id: Some(team),
            worker_id: None,
            mode: Some("worktree"),
            fetch: Some("blobless"),
            fetch_depth: None,
            sparse_paths: &["apps/web".to_owned()],
            repositories: &serde_json::json!([]),
            max_workspaces: Some(2),
            disk_budget_bytes: None,
            after_issue: None,
            keep_warm: None,
            ignored_files: None,
            max_cold_wait_seconds: None,
            set_by_member_id: Some(org.member_id),
        })
        .await
        .expect("workspace policy");
    sqlx::query(
        "INSERT INTO worker_repository (org_id, worker_id, remote_url, fetch_shape, size_bytes) SELECT org_id, id, 'https://git.example.com/seed.git', 'blobless', 1 FROM worker",
    )
    .execute(tenant.connection())
    .await
    .expect("worker repository");
    sqlx::query(
        "INSERT INTO worker_harness (org_id, worker_id, harness, version) SELECT org_id, id, 'codex', '0.9.0' FROM worker",
    )
    .execute(tenant.connection())
    .await
    .expect("worker harness");
    tenant
        .set_worker_pool(Uuid::now_v7(), "linux", true, 600)
        .await
        .expect("worker pool");
    let new_issue = |id: Uuid, title: &'static str| NewIssue {
        id,
        project_id: project,
        title,
        description: "",
        status: "todo",
        closed: false,
        priority: "none",
        assignee_team_id: None,
        assignee_member_id: None,
        parent_issue_id: None,
        due_date: None,
        responsible_member_id: org.member_id,
        created_by_member_id: Some(org.member_id),
        created_by_agent_id: None,
        client_key: None,
    };
    let issue = tenant
        .insert_issue(&new_issue(Uuid::now_v7(), "Seed"))
        .await
        .expect("issue");
    let other = tenant
        .insert_issue(&new_issue(Uuid::now_v7(), "Other"))
        .await
        .expect("issue");
    tenant
        .set_issue_labels(issue.id, &["seed".to_owned()])
        .await
        .expect("label");
    tenant
        .insert_issue_relation(issue.id, other.id, "blocks")
        .await
        .expect("relation");
    let comment = tenant
        .insert_comment(&NewComment {
            id: Uuid::now_v7(),
            issue_id: issue.id,
            author_member_id: Some(org.member_id),
            author_agent_id: None,
            body: "Seed",
            delivery: "trigger",
            client_key: None,
            mentions: &[org.member_id],
        })
        .await
        .expect("comment");
    assert_eq!(comment.mentions, [org.member_id]);
    tenant
        .set_project_intake(project, Some(team), &[(vec!["seed".to_owned()], team)])
        .await
        .expect("routing rule");
    tenant
        .record_assignment(&gremlet_db::NewAssignment {
            issue_id: issue.id,
            team_id: Some(team),
            member_id: None,
            how: "rule",
            rule: Some((1, &["seed".to_owned()])),
            actor_member_id: None,
            actor_team_id: None,
            comment_id: Some(comment.id),
        })
        .await
        .expect("issue assignment");
    tenant
        .insert_attachment(&NewAttachment {
            id: Uuid::now_v7(),
            issue_id: issue.id,
            comment_id: Some(comment.id),
            blob_hash: hash,
            filename: "seed.txt",
            media_type: "text/plain",
            size: 4,
            uploaded_by_member_id: Some(org.member_id),
            uploaded_by_agent_id: None,
        })
        .await
        .expect("attachment");
    let drive = tenant
        .ensure_drive(
            Uuid::now_v7(),
            DriveScope {
                scope_type: "organization",
                project_id: None,
                team_id: None,
                member_id: None,
            },
        )
        .await
        .expect("drive");
    let created = tenant
        .create_drive_file(
            Uuid::now_v7(),
            drive.id,
            "notes/seed.md",
            &NewDriveVersion {
                id: Uuid::now_v7(),
                blob_hash: hash,
                size: 4,
                media_type: "text/markdown",
                written_by_member_id: org.member_id,
                written_by_team_id: None,
                written_by_agent: None,
                written_by_run_id: None,
                content_team_id: None,
                restored_from_version: None,
                replaced_version: None,
                started_from_version: None,
            },
        )
        .await
        .expect("drive file and its version");
    assert!(created);
    tenant
        .mark_issue_read(issue.id, org.member_id)
        .await
        .expect("read state");
    let session = tenant
        .session_for(issue.id, team, "claude_code")
        .await
        .expect("team session");
    let run = tenant
        .insert_run(Uuid::now_v7(), issue.id, team, org.member_id)
        .await
        .expect("run");
    let attempt = tenant
        .insert_attempt(run.id, 1, worker_id, session.id, "seed")
        .await
        .expect("run attempt");
    tenant
        .insert_rule(
            Uuid::now_v7(),
            "rule",
            RuleOwner {
                owner_type: "team",
                project_id: None,
                team_id: Some(team),
                member_id: None,
            },
            "seed",
            &NewRuleVersion {
                description: "A seed rule",
                selector: &serde_json::json!({}),
                load_mode: "always",
                enabled: true,
                body: "Seed.",
                restored_from_version: None,
                author_member_id: org.member_id,
                author_run_id: None,
            },
        )
        .await
        .expect("rule");
    let bundle_hash = [0x5e; 32];
    tenant
        .put_context_bundle(&bundle_hash, team, &serde_json::json!({}), 2)
        .await
        .expect("context bundle");
    tenant
        .set_attempt_context(run.id, 1, &bundle_hash)
        .await
        .expect("attempt context");
    tenant
        .record_drive_upload(run.id, attempt.attempt, BlobHash::digest(b"seed"))
        .await
        .expect("drive upload");
    sqlx::query(
        "INSERT INTO drive_upload_released (org_id, hash) SELECT org_id, hash FROM drive_upload",
    )
    .execute(tenant.connection())
    .await
    .expect("released drive upload");
    let lead = tenant
        .session_agent(session.id, "lead", None, run.id)
        .await
        .expect("session agent");
    tenant
        .insert_worker_command(&NewCommand {
            id: Uuid::now_v7(),
            worker_id,
            kind: "assign",
            run: Some((run.id, attempt.attempt)),
            comment_id: None,
            payload: &serde_json::json!({}),
        })
        .await
        .expect("worker command");
    tenant
        .append_events(
            issue.id,
            run.id,
            &[NewEvent {
                attempt: Some((attempt.attempt, 1)),
                session_agent_id: Some(lead),
                kind: "message".to_owned(),
                item_id: "seed".to_owned(),
                payload: serde_json::json!({ "text": "seed" }),
                occurred_at: OffsetDateTime::now_utc(),
                backfilled: false,
            }],
        )
        .await
        .expect("transcript event");
    tenant
        .insert_signal(
            run.id,
            attempt.attempt,
            "seed",
            "command_exit",
            &serde_json::json!({}),
            OffsetDateTime::now_utc(),
        )
        .await
        .expect("run signal");
    tenant
        .insert_tool_call(
            run.id,
            attempt.attempt,
            "seed",
            "lead",
            "issue_get",
            &serde_json::json!({}),
        )
        .await
        .expect("tool call");
    assert_eq!(
        tenant
            .claim_tool_write(run.id, "seed", team, "issue.create")
            .await
            .expect("tool write"),
        gremlet_db::ToolWriteClaim::Claimed
    );
    tenant
        .insert_permission_request(
            run.id,
            attempt.attempt,
            "seed",
            "lead",
            "shell",
            &serde_json::json!({}),
        )
        .await
        .expect("permission request");
    assert!(
        tenant
            .insert_organization_key(&NewOrganizationKey {
                version: 1,
                wrapped_key: &[1; 48],
                nonce: &[2; 24],
                master_key_id: &[3; 32],
            })
            .await
            .expect("organization key")
    );
    tenant
        .insert_secret(&NewSecret {
            id: Uuid::now_v7(),
            scope: SecretScope::Issue(issue.id),
            name: "SEED",
            ciphertext: &[4; 32],
            nonce: &[5; 24],
            key_version: 1,
            created_by_member_id: Some(org.member_id),
        })
        .await
        .expect("secret");
    let worker_id: Uuid = sqlx::query_scalar("SELECT id FROM worker LIMIT 1")
        .fetch_one(tenant.connection())
        .await
        .expect("a worker");
    let key_secret = Uuid::now_v7();
    tenant
        .insert_secret(&NewSecret {
            id: key_secret,
            scope: SecretScope::Organization,
            name: "GREMLET_HARNESS_KEY_SEED",
            ciphertext: &[4; 32],
            nonce: &[5; 24],
            key_version: 1,
            created_by_member_id: Some(org.member_id),
        })
        .await
        .expect("harness key secret");
    tenant
        .insert_harness_key(&NewHarnessKey {
            id: Uuid::now_v7(),
            harness: "claude_code",
            provider: "anthropic",
            secret_id: key_secret,
            created_by_member_id: org.member_id,
        })
        .await
        .expect("organization harness key");
    let account = tenant
        .insert_login(&NewLogin {
            id: Uuid::now_v7(),
            worker_id,
            harness: "claude_code",
            provider: "anthropic",
            created_by_member_id: org.member_id,
        })
        .await
        .expect("login");
    tenant
        .insert_acknowledgement(&NewAcknowledgement {
            account_id: account.id,
            member_id: org.member_id,
            harness: "claude_code",
            provider: "anthropic",
            notice_kind: "terms",
            notice_version: 1,
            text_hash: &[6; 32],
        })
        .await
        .expect("acknowledgement");
    for provider in ["xai-oauth", "openai-codex"] {
        let login = tenant
            .insert_login(&NewLogin {
                id: Uuid::now_v7(),
                worker_id,
                harness: "oh_my_pi",
                provider,
                created_by_member_id: org.member_id,
            })
            .await
            .expect("oh-my-pi login");
        assert_eq!(
            login.chosen,
            provider == "xai-oauth",
            "the first login is chosen"
        );
    }
    let codex_login = tenant
        .harness_logins("oh_my_pi", &[worker_id])
        .await
        .expect("oh-my-pi logins")
        .into_iter()
        .find(|login| login.provider == "openai-codex")
        .expect("the openai-codex login");
    assert_eq!(
        tenant.choose_login(codex_login.id).await.expect("choose"),
        Some(true)
    );
    assert_eq!(
        tenant
            .choose_login(codex_login.id)
            .await
            .expect("choose again"),
        Some(false),
        "choosing the chosen login again changes nothing"
    );
    assert_eq!(
        tenant
            .choose_login(Uuid::now_v7())
            .await
            .expect("choose a removed login"),
        None
    );
    let mut reported = ReportedLogins::default();
    reported.push("claude_code", "anthropic", "signed_in");
    for provider in ["xai-oauth", "openai-codex", "anthropic"] {
        reported.push("oh_my_pi", provider, "signed_in");
    }
    reported.otherwise("oh_my_pi", "signed_out");
    tenant
        .replace_account_presence(worker_id, &reported, OffsetDateTime::now_utc())
        .await
        .expect("login state");
    tenant
        .record_account_limit(&NewAccountLimit {
            account_id: account.id,
            window: "turn",
            used_fraction: None,
            resets_at: None,
            limited_until: Some(OffsetDateTime::now_utc() + Duration::minutes(1)),
            source: "limit_error",
        })
        .await
        .expect("account limit");
    tenant
        .insert_sign_in_terminal(&NewSignInTerminal {
            id: Uuid::now_v7(),
            account_id: account.id,
            worker_id,
            member_id: org.member_id,
            ticket_hash: &account.id.as_bytes().repeat(2),
            expires_at: OffsetDateTime::now_utc() + Duration::minutes(1),
        })
        .await
        .expect("sign-in terminal");
    let holder = tenant
        .take_checkout_lease(worker_id, project, issue.id, run.id)
        .await
        .expect("checkout lease");
    assert_eq!(holder, None, "the lease is free");
    tenant
        .insert_manifest(&NewManifest {
            session_id: session.id,
            version: 1,
            run_id: run.id,
            attempt: 1,
            worker_id,
            harness_version: "",
            harness_session_id: "seed",
            recorded_root: "",
            manifest: &[1],
            chunks: &[hash],
            size: 4,
        })
        .await
        .expect("session manifest");
    let workspace = tenant
        .hold_workspace(issue.id, worker_id)
        .await
        .expect("workspace");
    tenant
        .insert_workspace_terminal(&NewWorkspaceTerminal {
            id: Uuid::now_v7(),
            issue_id: issue.id,
            workspace_id: workspace.id,
            worker_id,
            member_id: org.member_id,
            ticket_hash: &workspace.id.as_bytes().repeat(2),
            expires_at: OffsetDateTime::now_utc() + Duration::minutes(1),
        })
        .await
        .expect("workspace terminal");
    tenant
        .insert_checkpoint(&NewCheckpoint {
            id: Uuid::now_v7(),
            workspace_id: workspace.id,
            kind: "auto",
            worker_id,
            run_id: None,
            attempt: None,
            base_ref: "",
            tree_id: "seed",
            bundle_hash: hash,
            chunks: &[hash],
            size: 4,
            skipped: &[],
            base_id: None,
            git_operation: None,
        })
        .await
        .expect("workspace checkpoint");
    tenant
        .replace_workspace_change(
            &gremlet_db::NewWorkspaceChange {
                id: Uuid::now_v7(),
                issue_id: run.issue_id,
                run_id: run.id,
                attempt: 1,
                worker_id,
                repositories: &serde_json::json!([]),
            },
            &[gremlet_db::NewChangeDiff {
                repository_id: "",
                scope: "uncommitted",
                path: "seed.txt",
                diff: "+seed\n",
            }],
        )
        .await
        .expect("workspace change");
    let deliverable = tenant
        .insert_deliverable(&gremlet_db::NewDeliverable {
            id: Uuid::now_v7(),
            issue_id: run.issue_id,
            run_id: Some(run.id),
            submitted_by_agent_id: None,
            submitted_by_member_id: Some(org.member_id),
            kind: "document",
            title: "Seed",
            note: None,
            repository_id: Some(repository),
            branch: None,
            path: Some("README.md"),
            url: None,
            action_at: None,
            pull_request_id: None,
        })
        .await
        .expect("deliverable");
    tenant
        .insert_deliverable_review(&gremlet_db::NewDeliverableReview {
            id: Uuid::now_v7(),
            deliverable_id: deliverable.id,
            reviewer_member_id: org.member_id,
            decision: "request_changes",
            body: Some("Seed"),
            comment_id: Some(comment.id),
        })
        .await
        .expect("deliverable review");
    tenant
        .insert_trigger(&NewTrigger {
            id: Uuid::now_v7(),
            issue_id: other.id,
            kind: "assignment",
            payload: serde_json::json!({}),
            actor_member_id: Some(org.member_id),
            comment_id: None,
            wait_id: None,
            dedupe_key: "seed",
        })
        .await
        .expect("trigger");
    tenant
        .insert_wait(&NewWait {
            id: Uuid::now_v7(),
            issue_id: issue.id,
            created_by_run_id: Some(run.id),
            kind: "issue",
            waited_issue_id: Some(other.id),
            reference: None,
            note: None,
            due_at: None,
            expires_at: OffsetDateTime::now_utc() + Duration::days(7),
        })
        .await
        .expect("wait");
    tenant
        .insert_hold(&NewHold {
            id: Uuid::now_v7(),
            scope_type: "team",
            scope_id: team,
            reason: "paused",
            note: None,
            set_by_member_id: Some(org.member_id),
            set_by_team_id: None,
        })
        .await
        .expect("hold");
    let relocation = Uuid::now_v7();
    tenant
        .insert_relocation(&NewRelocation {
            id: relocation,
            team_id: team,
            issue_id: Some(issue.id),
            target_worker_id: Some(worker_id),
            target_pool: None,
            requested_by_member_id: org.member_id,
            state: "cutting",
        })
        .await
        .expect("relocation");
    tenant
        .insert_relocation_issue(relocation, issue.id, Some(worker_id), None)
        .await
        .expect("relocation issue");
    tenant.append_audit_event(&NewAuditEvent {
        id: Uuid::now_v7(),
        occurred_at: OffsetDateTime::now_utc(),
        principal_type: "member",
        principal_id: org.member_id,
        on_behalf_of_member_id: None,
        via: "api",
        operation: "issue.create",
        resource_type: Some("issue"),
        resource_id: Some(issue.id),
        decision: "allowed",
        summary: "seed",
    });
    tenant
        .append_change_event(&NewChangeEvent {
            entity_type: "issue",
            entity_id: issue.id,
            operation: "created",
            data: serde_json::json!({}),
            audience: "organization",
        })
        .await
        .expect("change event");
    tenant
        .insert_ask(&NewAsk {
            id: Uuid::now_v7(),
            issue_id: issue.id,
            run_id: Some(run.id),
            team_id: team,
            kind: "question",
            prompt: "Seed?",
            options: serde_json::json!([]),
            secret_name: None,
            command: None,
        })
        .await
        .expect("ask");
    tenant
        .insert_approval(&NewApproval {
            id: Uuid::now_v7(),
            issue_id: issue.id,
            run_id: Some(run.id),
            requested_by_team_id: team,
            requested_by_agent_id: None,
            requested_by_agent: "lead",
            gate: Some("hire"),
            operation: "team.create",
            arguments: &serde_json::json!({}),
            arguments_hash: &"0".repeat(64),
            definition_hash: &"0".repeat(64),
            summary: "seed",
            expires_at: OffsetDateTime::now_utc() + Duration::days(1),
            base: None,
            approver_member_id: None,
        })
        .await
        .expect("approval");
    tenant
        .set_gate_policy(&NewGatePolicy {
            id: Uuid::now_v7(),
            scope: "organization",
            project_id: None,
            team_id: None,
            gate: "deploy",
            mode: "on",
            member_id: org.member_id,
        })
        .await
        .expect("gate policy");
    tenant
        .set_model_price(&NewModelPrice {
            id: Uuid::now_v7(),
            provider: "anthropic",
            model: "claude-seed",
            effective_from: time::OffsetDateTime::UNIX_EPOCH,
            input_per_mtok: 3.0,
            cached_input_per_mtok: 0.3,
            output_per_mtok: 15.0,
            set_by_member_id: Some(org.member_id),
        })
        .await
        .expect("model price");
    tenant
        .insert_usage(&NewUsage {
            id: Uuid::now_v7(),
            run_id: run.id,
            attempt: 1,
            seq: 1,
            session_agent_id: Some(lead),
            model: Some("claude-seed"),
            input_tokens: 10,
            cached_input_tokens: 0,
            output_tokens: 5,
            duration_ms: 0,
            cost_reported: None,
            occurred_at: time::OffsetDateTime::now_utc(),
        })
        .await
        .expect("usage")
        .expect("a new usage row");
    let budget = tenant
        .set_budget(&NewBudget {
            id: Uuid::now_v7(),
            scope_type: "team",
            scope_id: team,
            metric: "tokens",
            period: "total",
            limit_value: 100.0,
            thresholds: &[50, 80, 100],
            set_by_member_id: Some(org.member_id),
            carved_from_budget_id: None,
        })
        .await
        .expect("budget");
    tenant
        .charge_budget(budget.id, time::OffsetDateTime::UNIX_EPOCH, 15.0)
        .await
        .expect("budget usage");
    let installation = Uuid::now_v7();
    tenant
        .claim_github_installation(&NewGitHubInstallation {
            id: installation,
            installation_id: i64::from(prefix.as_bytes()[0]),
            account_login: slug,
            account_type: "Organization",
            repository_selection: "all",
            connected_by_member_id: org.member_id,
            suspended: false,
        })
        .await
        .expect("GitHub installation");
    tenant
        .insert_git_credential_grant(&NewGitCredentialGrant {
            run_id: run.id,
            attempt: 1,
            repository_id: repository,
            installation_id: installation,
            permission: "write",
            expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
        })
        .await
        .expect("git credential grant");
    tenant
        .claim_pull_request(&NewPullRequest {
            id: Uuid::now_v7(),
            issue_id: issue.id,
            repository_id: repository,
            installation_id: installation,
            github_repository: &format!("{slug}/app"),
            number: 1,
            url: &format!("https://github.example.test/{slug}/app/pull/1"),
            title: "Fix the login redirect",
            head_ref: "fix-login",
            head_sha: &"a".repeat(40),
            base_ref: "main",
            state: "open",
            draft: false,
            mergeable_state: "clean",
            merged_at: None,
            adopted: false,
            created_by_run_id: Some(run.id),
            next_poll_at: Some(OffsetDateTime::now_utc()),
        })
        .await
        .expect("pull request");
    tenant
        .set_hiring_policy(&gremlet_db::NewHiringPolicy {
            id: Uuid::now_v7(),
            scope_type: "team",
            scope_id: team,
            mode: Some("propose"),
            accepts_hires: None,
            max_on_demand_teams: Some(2),
            max_depth: None,
            max_hires_per_period: None,
            hires_period: None,
            max_budget_per_hire: None,
            approver_member_id: None,
            idle_dismiss_after_seconds: None,
            updated_by_member_id: Some(org.member_id),
        })
        .await
        .expect("hiring policy");
    tenant
        .draft_hire(&gremlet_db::NewHireRequest {
            id: Uuid::now_v7(),
            managing_team_id: team,
            child_key: "development",
            issue_id: None,
            budgets: &serde_json::json!([]),
            dedupe_key: &format!("seed-{slug}"),
            requested_by_member_id: Some(org.member_id),
            requested_by_agent: None,
        })
        .await
        .expect("hire request");
    tenant
        .upsert_push_subscription(&gremlet_db::NewPushSubscription {
            id: Uuid::now_v7(),
            member_id: org.member_id,
            endpoint: &format!("https://push.example.net/{slug}"),
            p256dh: &[4; 65],
            auth: &[1; 16],
            device: Some(slug),
        })
        .await
        .expect("push subscription");
    tenant
        .insert_notification(&gremlet_db::NewNotification {
            id: Uuid::now_v7(),
            member_id: org.member_id,
            kind: "mention",
            issue_id: Some(run.issue_id),
            reference: "seed",
            title: "Seed",
            excerpt: None,
            action_required: false,
            push_defaults: &["mention".to_owned()],
            team_id: None,
            parts: &serde_json::json!({ "kind": "mention", "comment": "Seed" }),
        })
        .await
        .expect("notification")
        .expect("a new notification");
    tenant.commit().await.expect("commit");
    org
}

async fn count(db: &Db, as_org: Uuid, sql: &str) -> i64 {
    let mut tenant = db.begin_tenant(as_org).await.expect("tenant");
    sqlx::query_scalar::<_, i64>(AssertSqlSafe(sql.to_owned()))
        .fetch_one(tenant.connection())
        .await
        .expect("count")
}

/// A device request names no organization until a person approves it. Then only that
/// organization sees it, besides the CLI's poll outside any organization.
#[tokio::test]
async fn an_approved_device_request_is_seen_only_in_its_organization() {
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let db = &test.db;
    let a = seed(db, "alpha", "ALP").await;
    let b = seed(db, "bravo", "BRV").await;
    let mut ids = Vec::new();
    for n in 0..2 {
        let id = Uuid::now_v7();
        let created = db
            .create_device_request(
                &NewDeviceRequest {
                    id,
                    device_code_hash: &[n; 32],
                    user_code_hash: &[n + 10; 32],
                    client_id: "gremlet-cli",
                    scopes: &["read".to_owned()],
                    requested_from: "198.51.100.1",
                    interval_s: 5,
                    expires_at: OffsetDateTime::now_utc() + Duration::minutes(10),
                },
                20,
            )
            .await
            .expect("device request");
        assert!(created);
        ids.push(id);
    }
    let user_id: Uuid = sqlx::query_scalar("SELECT user_id FROM member WHERE id = $1")
        .bind(a.member_id)
        .fetch_one(db.pool())
        .await
        .expect("the member's person");
    let mut tenant = db.begin_tenant(a.id).await.expect("tenant");
    let approved = tenant
        .approve_device_request(ids[0], user_id, a.member_id, &["read".to_owned()])
        .await
        .expect("approve");
    assert!(approved);
    tenant.commit().await.expect("commit");

    let all = "SELECT count(*) FROM device_request";
    assert_eq!(
        count(db, a.id, all).await,
        2,
        "alpha sees its approval and the pending one"
    );
    assert_eq!(
        count(db, b.id, all).await,
        1,
        "bravo sees only the pending one"
    );
    assert_eq!(
        db.poll_device_request(&[0; 32]).await.expect("poll"),
        DevicePoll::Approved { org_id: a.id },
        "the poll outside any organization learns where the token is given"
    );

    let mut tenant = db.begin_tenant(a.id).await.expect("tenant");
    assert!(tenant.deny_device_request(ids[1]).await.expect("deny"));
    tenant.commit().await.expect("commit");
    assert_eq!(
        count(
            db,
            b.id,
            "SELECT count(*) FROM device_request WHERE state = 'denied'"
        )
        .await,
        1,
        "a denial names no organization, so every organization sees it until the sweep"
    );
    assert_eq!(
        count(
            db,
            b.id,
            "SELECT count(*) FROM device_request WHERE user_id IS NOT NULL"
        )
        .await,
        0,
        "so it names no person either"
    );
    test.drop().await;
}

#[tokio::test]
async fn an_approved_authorization_request_is_seen_only_in_its_organization() {
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let db = &test.db;
    let a = seed(db, "alpha", "ALP").await;
    let b = seed(db, "bravo", "BRV").await;
    let mut ids = Vec::new();
    for _ in 0..2 {
        let id = Uuid::now_v7();
        let created = db
            .create_authorization_request(
                &gremlet_db::NewAuthorizationRequest {
                    id,
                    client_id: "mcp_client",
                    redirect_uri: "https://client.example/callback",
                    code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
                    client_state: None,
                    resource: "https://gremlet.example/mcp",
                    scopes: &["read".to_owned()],
                    requested_from: "198.51.100.1",
                    expires_at: OffsetDateTime::now_utc() + Duration::minutes(10),
                },
                20,
            )
            .await
            .expect("authorization request");
        assert!(created);
        ids.push(id);
    }
    let mut tenant = db.begin_tenant(a.id).await.expect("tenant");
    let approved = tenant
        .approve_authorization_request(
            ids[0],
            a.member_id,
            &["read".to_owned()],
            &[7; 32],
            OffsetDateTime::now_utc() + Duration::minutes(1),
        )
        .await
        .expect("approve");
    assert!(approved);
    tenant.commit().await.expect("commit");

    let all = "SELECT count(*) FROM authorization_request";
    assert_eq!(
        count(db, a.id, all).await,
        2,
        "alpha sees its approval and the pending one"
    );
    assert_eq!(
        count(db, b.id, all).await,
        1,
        "bravo sees only the pending one"
    );
    let code = db
        .authorization_code(&[7; 32])
        .await
        .expect("code")
        .expect("the code is found outside any organization");
    assert_eq!(code.org_id, Some(a.id));
    let mut tenant = db.begin_tenant(b.id).await.expect("tenant");
    assert_eq!(
        tenant
            .consume_authorization_code(ids[0], Uuid::now_v7())
            .await
            .expect("consume"),
        None,
        "another organization cannot exchange it"
    );
    tenant.commit().await.expect("commit");
    test.drop().await;
}

#[tokio::test]
async fn every_tenant_table_has_a_forced_tenant_policy() {
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let pool = test.db.pool();
    for table in tenant_tables(pool).await {
        let column = tenant_column(&table);
        let has_column: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2 AND is_nullable = 'NO')",
        )
        .bind(&table)
        .bind(column)
        .fetch_one(pool)
        .await
        .expect("catalog");
        assert!(
            has_column,
            "{table} has a non-null {column}, or is listed in NOT_TENANT_DATA"
        );

        let (enabled, forced): (bool, bool) = sqlx::query_as(
            "SELECT relrowsecurity, relforcerowsecurity FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relname = $1",
        )
        .bind(&table)
        .fetch_one(pool)
        .await
        .expect("catalog");
        assert!(
            enabled && forced,
            "{table} has row-level security enabled and forced"
        );

        let policy: Option<String> = sqlx::query_scalar(
            "SELECT qual FROM pg_policies WHERE schemaname = 'public' AND tablename = $1 AND policyname = 'tenant' AND cmd = 'ALL' AND with_check IS NULL",
        )
        .bind(&table)
        .fetch_optional(pool)
        .await
        .expect("catalog");
        assert_eq!(
            policy.as_deref(),
            Some(format!("({column} = current_org_id())").as_str()),
            "{table} has the tenant policy on {column}"
        );
    }

    let bypass: bool = sqlx::query_scalar(
        "SELECT rolbypassrls OR rolsuper FROM pg_roles WHERE rolname = 'gremlet_app'",
    )
    .fetch_one(pool)
    .await
    .expect("catalog");
    assert!(!bypass, "gremlet_app cannot bypass row-level security");
    test.drop().await;
}

#[tokio::test]
async fn a_tenant_sees_and_changes_only_its_own_rows() {
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let db = &test.db;
    let a = seed(db, "alpha", "ALP").await;
    let b = seed(db, "bravo", "BRV").await;

    let partitions = partitions(db.pool()).await;
    for table in tenant_tables(db.pool())
        .await
        .into_iter()
        .filter(|table| !partitions.contains(table))
    {
        let column = tenant_column(&table);
        let own_rows = format!("SELECT count(*) FROM {table} WHERE {column} = current_org_id()");
        assert!(
            count(db, b.id, &own_rows).await > 0,
            "the seed wrote {table} rows for bravo"
        );
        assert!(
            count(db, a.id, &own_rows).await > 0,
            "the seed wrote {table} rows for alpha"
        );

        let everything = format!("SELECT count(*) FROM {table}");
        let others = format!("SELECT count(*) FROM {table} WHERE {column} = '{}'", b.id);
        assert_eq!(
            count(db, a.id, &others).await,
            0,
            "alpha reads no bravo rows from {table}"
        );
        assert_eq!(
            count(db, a.id, &everything).await,
            count(db, a.id, &own_rows).await,
            "an unfiltered query on {table} returns only alpha's rows"
        );

        let mut no_tenant = db.pool().begin().await.expect("transaction");
        sqlx::query("SELECT set_config('role', 'gremlet_app', true)")
            .execute(&mut *no_tenant)
            .await
            .expect("role");
        let visible: i64 = sqlx::query_scalar(AssertSqlSafe(everything.clone()))
            .fetch_one(&mut *no_tenant)
            .await
            .expect("count");
        assert_eq!(visible, 0, "without a tenant, {table} shows no rows");
    }

    let mut tenant = db.begin_tenant(a.id).await.expect("tenant");
    let foreign_insert = sqlx::query(
        "INSERT INTO issue (id, org_id, number, title, responsible_member_id) VALUES ($1, $2, 999, 'x', $3)",
    )
    .bind(Uuid::now_v7())
    .bind(b.id)
    .bind(b.member_id)
    .execute(tenant.connection())
    .await;
    assert!(
        foreign_insert.is_err(),
        "alpha cannot insert a row for bravo"
    );
    drop(tenant);

    let mut tenant = db.begin_tenant(a.id).await.expect("tenant");
    let updated = sqlx::query("UPDATE issue SET title = 'taken' WHERE org_id = $1")
        .bind(b.id)
        .execute(tenant.connection())
        .await
        .expect("update");
    assert_eq!(
        updated.rows_affected(),
        0,
        "alpha cannot update bravo's issues"
    );
    let changed_org = sqlx::query("UPDATE issue SET org_id = $1")
        .bind(b.id)
        .execute(tenant.connection())
        .await;
    assert!(changed_org.is_err(), "alpha cannot move an issue to bravo");
    drop(tenant);

    let mut tenant = db.begin_tenant(a.id).await.expect("tenant");
    let audit_delete = sqlx::query("DELETE FROM audit_event")
        .execute(tenant.connection())
        .await;
    assert!(
        audit_delete.is_err(),
        "the audit log is append-only for the application role"
    );
    drop(tenant);

    let member = db
        .begin_tenant(a.id)
        .await
        .expect("tenant")
        .member_by_user(Uuid::now_v7())
        .await
        .expect("query");
    assert!(member.is_none());
    test.drop().await;
}

/// The terminals migration widens the table of sign-in terminals, which holds rows on a running
/// instance: its down keeps every sign-in terminal and drops only the workspace terminals, and
/// its up keeps them again.
#[tokio::test]
async fn the_terminals_migration_keeps_sign_in_terminals_down_and_up() {
    const TERMINALS: i64 = 20261201270000;
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let db = &test.db;
    let org = seed(db, "alpha", "ALP").await;
    let mut tenant = db.begin_tenant(org.id).await.expect("tenant");
    let sign_in: Uuid = sqlx::query_scalar("SELECT id FROM terminal WHERE kind = 'sign_in'")
        .fetch_one(tenant.connection())
        .await
        .expect("the seed's sign-in terminal");
    drop(tenant);
    assert_eq!(
        count(
            db,
            org.id,
            "SELECT count(*) FROM terminal WHERE kind = 'workspace'"
        )
        .await,
        1
    );

    let before = gremlet_db::MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration() && m.version < TERMINALS)
        .map(|m| m.version)
        .max()
        .expect("a migration before it");
    gremlet_db::MIGRATOR
        .undo(db.pool(), before)
        .await
        .expect("the terminals migration reverts with rows in its table");
    assert_eq!(
        count(
            db,
            org.id,
            &format!("SELECT count(*) FROM sign_in_terminal WHERE id = '{sign_in}'")
        )
        .await,
        1,
        "the down keeps the sign-in terminal"
    );
    assert_eq!(
        count(db, org.id, "SELECT count(*) FROM sign_in_terminal").await,
        1,
        "the down drops the workspace terminal"
    );

    gremlet_db::MIGRATOR
        .run(db.pool())
        .await
        .expect("the migrations apply again");
    assert_eq!(
        count(
            db,
            org.id,
            &format!("SELECT count(*) FROM terminal WHERE id = '{sign_in}' AND kind = 'sign_in'")
        )
        .await,
        1,
        "the up keeps the sign-in terminal as one"
    );
    test.drop().await;
}

/// The provider logins migration keeps a worker's oh-my-pi login: the openai login a member
/// acknowledged comes out as oh-my-pi's own openai-codex, acknowledged and chosen, with what the
/// worker reported about it; its down keeps only the chosen login of each harness and names it
/// openai again. Every reason a run could wait with before stays one, and the new one goes back
/// to account_missing on the down.
#[tokio::test]
async fn the_provider_logins_migration_keeps_the_acknowledged_login_chosen() {
    const PROVIDER_LOGINS: i64 = 20261201290000;
    const REASONS: [&str; 16] = [
        "no_worker",
        "worker_offline",
        "account_missing",
        "account_limited",
        "capacity",
        "disk_pressure",
        "workspace_limit",
        "checkout_busy",
        "checkout_dirty",
        "checkout_unfinished",
        "harness_missing",
        "host_runtime_shared",
        "container_runtime_missing",
        "container_login_unsupported",
        "provider_key_missing",
        "provider_login_only",
    ];
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let db = &test.db;
    let org = seed(db, "alpha", "ALP").await;
    let mut tenant = db.begin_tenant(org.id).await.expect("tenant");
    let run: Uuid = sqlx::query_scalar("SELECT id FROM run LIMIT 1")
        .fetch_one(tenant.connection())
        .await
        .expect("the seed's run");
    sqlx::query("UPDATE run SET blocked_reason = 'login_provider_mismatch' WHERE id = $1")
        .bind(run)
        .execute(tenant.connection())
        .await
        .expect("a run waits for its login's provider");
    tenant.commit().await.expect("commit");

    let before = gremlet_db::MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration() && m.version < PROVIDER_LOGINS)
        .map(|m| m.version)
        .max()
        .expect("a migration before it");
    gremlet_db::MIGRATOR
        .undo(db.pool(), before)
        .await
        .expect("the provider logins migration reverts with rows in its tables");
    let mut tenant = db.begin_tenant(org.id).await.expect("tenant");
    let (login, provider): (Uuid, String) =
        sqlx::query_as("SELECT id, provider FROM harness_account WHERE harness = 'oh_my_pi'")
            .fetch_one(tenant.connection())
            .await
            .expect("one oh-my-pi login, the chosen one");
    assert_eq!(provider, "openai", "the down names it as before");
    let reason: String = sqlx::query_scalar("SELECT blocked_reason FROM run WHERE id = $1")
        .bind(run)
        .fetch_one(tenant.connection())
        .await
        .expect("the run");
    assert_eq!(reason, "account_missing");
    sqlx::query(
        "INSERT INTO account_acknowledgement (org_id, account_id, member_id, harness, provider, \
         notice_kind, notice_version, text_hash) \
         VALUES ($1, $2, $3, 'oh_my_pi', 'openai', 'risk', 1, $4)",
    )
    .bind(org.id)
    .bind(login)
    .bind(org.member_id)
    .bind([7u8; 32].as_slice())
    .execute(tenant.connection())
    .await
    .expect("the owner acknowledges the openai login");
    let state: String = sqlx::query_scalar(
        "SELECT state FROM worker_login_state WHERE harness = 'oh_my_pi' AND id = $1",
    )
    .bind(login)
    .fetch_one(tenant.connection())
    .await
    .expect("what the worker reported about it");
    assert_eq!(state, "signed_in");
    tenant.commit().await.expect("commit");

    gremlet_db::MIGRATOR
        .run(db.pool())
        .await
        .expect("the migrations apply again");
    let mut tenant = db.begin_tenant(org.id).await.expect("tenant");
    let logins = tenant
        .harness_logins("oh_my_pi", &[])
        .await
        .expect("logins");
    assert!(logins.is_empty(), "no worker is named");
    let row = tenant.login(login).await.expect("login").expect("it stays");
    assert_eq!(
        (row.provider.as_str(), row.chosen, row.state.as_str()),
        ("openai-codex", true, "signed_in")
    );
    let acknowledged: Vec<(String, i32)> = tenant
        .account_acknowledgements(&[login])
        .await
        .expect("acknowledgements")
        .into_iter()
        .map(|ack| (ack.provider, ack.notice_version))
        .collect();
    assert_eq!(acknowledged, [("openai-codex".to_owned(), 1)]);
    for reason in REASONS.into_iter().chain(["login_provider_mismatch"]) {
        sqlx::query("UPDATE run SET blocked_reason = $2 WHERE id = $1")
            .bind(run)
            .bind(reason)
            .execute(tenant.connection())
            .await
            .unwrap_or_else(|error| panic!("{reason} stays a reason: {error}"));
    }
    drop(tenant);
    test.drop().await;
}
