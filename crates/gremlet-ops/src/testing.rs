//! Platforms and organizations for tests, here and in the role crates.

use std::sync::Arc;

use gremlet_core::id::{
    EnrollmentTokenId, GitHubInstallationId, MemberId, OAuthAuthorizationId, OrganizationId,
    UserId, WorkerId,
};
use gremlet_core::model::Role;
use gremlet_core::model::WorkerAvailability;
use gremlet_core::principal::Principal;
use gremlet_core::worker::{
    Connection, Enrollment, NewPairing, Registration, WorkerCredential, WorkerStore,
};
use gremlet_db::testing::TestDatabase;
use time::{Duration, OffsetDateTime};

use gremlet_store::MasterKey;

use crate::{
    BlobStore, ChannelError, Keyring, Placement, PlacementRequest, Platform, Registry,
    RunAssignment, RunCancel, RunChannel, WorkerChooser, new_session_token,
};

/// The organization operation examples name where the caller's own goes, such as the one
/// device_request.approve's example approves in; suites that run every example put the
/// calling organization's id in its place.
pub const EXAMPLE_ORGANIZATION: &str = "org_019ad6a0c3e47b2a9f1d5e8c4b7a6d30";

/// The master key test platforms seal under. Tests only: it is public.
pub fn master_key() -> MasterKey {
    MasterKey::from_bytes(&[0x5a; gremlet_store::KEY_BYTES])
}

pub struct TestPlatform {
    pub platform: Arc<Platform>,
    database: TestDatabase,
    _blobs: tempfile::TempDir,
    fake_github: Option<gremlet_integrations::testing::FakeGitHub>,
}

/// The installation github_installation.repositories' example names.
const EXAMPLE_INSTALLATION: &str = "ghin_019ad6a0c3e47b2a9f1d5e8c4b7a6d30";

/// An organization with one owner, signed in.
pub struct TestOrganization {
    pub id: OrganizationId,
    pub principal: Principal,
    /// The owner's session token.
    pub token: String,
}

impl TestPlatform {
    /// A platform on its own migrated database, with every operation, or `None`
    /// when there is no Postgres to use (see [`TestDatabase`]).
    pub async fn new() -> Option<Self> {
        Self::with_registry(Registry::standard()).await
    }

    pub async fn with_registry(registry: Registry) -> Option<Self> {
        Self::build(registry, None).await
    }

    /// A platform that serves the instance's GitHub App against `settings`, such as a fake
    /// GitHub's.
    pub async fn with_github(settings: crate::github::GitHubSettings) -> Option<Self> {
        Self::build(Registry::standard(), Some(settings)).await
    }

    /// A platform that pushes with `settings`, such as a short timeout.
    pub async fn with_push(settings: crate::notifications::PushSettings) -> Option<Self> {
        let database = TestDatabase::migrated().await?;
        let blobs = tempfile::tempdir().expect("a scratch directory for content");
        let objects = BlobStore::local(blobs.path()).expect("a local content store");
        let platform = Platform::new(
            database.db.clone(),
            Registry::standard(),
            Keyring::new(master_key()),
        )
        .with_blob_store(objects)
        .with_push(settings)
        .with_loopback_client_documents();
        let platform = Arc::new(platform);
        platform.serve_toolset();
        Some(Self {
            platform,
            database,
            _blobs: blobs,
            fake_github: None,
        })
    }

    /// A platform that serves the instance's GitHub App against a fake GitHub of its own, at
    /// the public address `https://gremlet.example.test/`.
    pub async fn with_fake_github() -> Option<Self> {
        Self::with_fake_github_on(std::net::Ipv4Addr::LOCALHOST.into()).await
    }

    /// [`TestPlatform::with_fake_github`] with the fake listening on `ip`.
    pub async fn with_fake_github_on(ip: std::net::IpAddr) -> Option<Self> {
        let fake = gremlet_integrations::testing::FakeGitHub::start_on(ip).await;
        let settings = crate::github::GitHubSettings {
            urls: fake.urls(),
            public_url: Some(
                url::Url::parse("https://gremlet.example.test/").expect("a public address"),
            ),
        };
        let mut test = Self::with_github(settings).await?;
        test.fake_github = Some(fake);
        Some(test)
    }

    /// The fake GitHub of [`TestPlatform::with_fake_github`].
    pub fn fake_github(&self) -> &gremlet_integrations::testing::FakeGitHub {
        self.fake_github
            .as_ref()
            .expect("a platform made with with_fake_github")
    }

    /// On a platform made with [`TestPlatform::with_fake_github`]: an installation no
    /// organization connected yet, on `account` (an `Organization` or a `User`), that `users`
    /// can see; for an organization, `owner` owns it.
    pub fn unclaimed_installation(
        &self,
        id: i64,
        account: &str,
        account_type: &str,
        users: &[&str],
        owner: &str,
    ) {
        let fake = self.fake_github();
        fake.add_installation(gremlet_integrations::testing::FakeInstallation {
            id,
            account: account.to_owned(),
            account_type: account_type.to_owned(),
            repositories: vec!["app".to_owned()],
            users: users.iter().map(|user| (*user).to_owned()).collect(),
            suspended: false,
        });
        if account_type == "Organization" {
            fake.add_org_admin(account, owner);
        }
    }

    /// On a platform made with [`TestPlatform::with_fake_github`]: the instance's App, created
    /// through the manifest flow by `org`'s owner, who becomes an administrator of the instance,
    /// and an installation connected to `org` on the account `acme` with the id
    /// github_installation.repositories' example names, and one to `other` on `bravo-gh`.
    pub async fn github_fixtures(&self, org: &TestOrganization, other: Option<&TestOrganization>) {
        use gremlet_integrations::testing::FakeInstallation;

        let fake = self.fake_github();
        let github = self.platform.github().expect("a platform with GitHub");
        let Principal::Member {
            member_id, user_id, ..
        } = org.principal.clone()
        else {
            unreachable!("an organization's owner is a member")
        };
        self.database.make_instance_admin(user_id.uuid()).await;
        let state = github
            .issue_state(
                crate::github::Flow::Manifest,
                org.id.uuid(),
                member_id.uuid(),
                user_id.uuid(),
            )
            .await
            .expect("a manifest state");
        fake.manifest_code("fixturemanifest");
        github
            .app_created(&state, "fixturemanifest")
            .await
            .expect("the App is created");
        let example: GitHubInstallationId = EXAMPLE_INSTALLATION.parse().expect("an id");
        let mut installations = vec![(org, example, 7, "acme")];
        if let Some(other) = other {
            installations.push((other, GitHubInstallationId::new(), 8, "bravo-gh"));
        }
        for (owner, id, installation_id, account) in installations {
            fake.add_installation(FakeInstallation {
                id: installation_id,
                account: account.to_owned(),
                account_type: "Organization".to_owned(),
                repositories: vec!["app".to_owned()],
                users: vec!["octo".to_owned()],
                suspended: false,
            });
            fake.add_org_admin(account, "octo");
            let mut tenant = self
                .database
                .db
                .begin_tenant(owner.id.uuid())
                .await
                .expect("tenant");
            tenant
                .claim_github_installation(&gremlet_db::NewGitHubInstallation {
                    id: id.uuid(),
                    installation_id,
                    account_login: account,
                    account_type: "Organization",
                    repository_selection: "selected",
                    connected_by_member_id: owner.principal.member_id().uuid(),
                    suspended: false,
                })
                .await
                .expect("an installation is connected");
            tenant.commit().await.expect("commit");
        }
    }

    /// The pull request #101 that pull_request.get's and pull_request.checks' examples read: on
    /// the fake GitHub in `acme/app` with a passing check on its head, owned by the example
    /// issue in a second repository of the example project, so the example repository can still
    /// be detached. Called after the structure and GitHub fixtures.
    pub async fn pull_request_fixture(&self, org: &TestOrganization) {
        use gremlet_integrations::testing::FakeCheck;

        let fake = self.fake_github();
        let number = fake.open_pull("acme", "app", "fix-login", "Fix the login redirect");
        assert_eq!(number, 101, "the examples name pull request #101");
        let head_sha = format!("{number:040x}");
        fake.set_check(
            &head_sha,
            FakeCheck {
                name: "build".to_owned(),
                status: "completed".to_owned(),
                conclusion: Some("success".to_owned()),
                job_id: Some(1),
            },
            None,
        );
        let installation: GitHubInstallationId = EXAMPLE_INSTALLATION.parse().expect("an id");
        let mut tenant = self
            .database
            .db
            .begin_tenant(org.id.uuid())
            .await
            .expect("tenant");
        let repository = uuid_v7();
        tenant
            .insert_project_repository(&gremlet_db::NewProjectRepository {
                id: repository,
                project_id: "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
                    .parse::<gremlet_core::id::ProjectId>()
                    .expect("a project id")
                    .uuid(),
                provider: "github",
                remote_url: "https://github.com/acme/app.git",
                github_repository_id: None,
                default_branch: "main",
            })
            .await
            .expect("a repository is stored");
        tenant
            .claim_pull_request(&gremlet_db::NewPullRequest {
                id: uuid_v7(),
                issue_id: "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
                    .parse::<gremlet_core::id::IssueId>()
                    .expect("an issue id")
                    .uuid(),
                repository_id: repository,
                installation_id: installation.uuid(),
                github_repository: "acme/app",
                number: 101,
                url: "https://github.com/acme/app/pull/101",
                title: "Fix the login redirect",
                head_ref: "fix-login",
                head_sha: &head_sha,
                base_ref: "main",
                state: "open",
                draft: false,
                mergeable_state: "clean",
                merged_at: None,
                adopted: true,
                created_by_run_id: None,
                next_poll_at: None,
            })
            .await
            .expect("a pull request is stored");
        tenant.commit().await.expect("commit");
    }

    async fn build(
        registry: Registry,
        github: Option<crate::github::GitHubSettings>,
    ) -> Option<Self> {
        let database = TestDatabase::migrated().await?;
        let blobs = tempfile::tempdir().expect("a scratch directory for content");
        let objects = BlobStore::local(blobs.path()).expect("a local content store");
        let mut platform = Platform::new(database.db.clone(), registry, Keyring::new(master_key()))
            .with_blob_store(objects)
            .with_loopback_client_documents();
        if let Some(settings) = github {
            platform = platform
                .with_github(settings)
                .expect("the GitHub client starts");
        }
        let platform = Arc::new(platform);
        platform.serve_toolset();
        Some(Self {
            platform,
            database,
            _blobs: blobs,
            fake_github: None,
        })
    }

    pub async fn organization(&self, slug: &str, issue_prefix: &str) -> TestOrganization {
        let system = self.platform.db().system();
        let id = OrganizationId::new();
        let user_id = UserId::new();
        let member_id = MemberId::new();
        let session = new_session_token();
        system
            .create_user(user_id.uuid(), &format!("owner@{slug}.example"), slug, None)
            .await
            .expect("a user is created");
        system
            .create_session(
                uuid_v7(),
                user_id.uuid(),
                &session.hash,
                "cli",
                OffsetDateTime::now_utc() + Duration::days(1),
            )
            .await
            .expect("a session is created");
        system
            .create_organization(id.uuid(), slug, slug, issue_prefix)
            .await
            .expect("an organization is created");
        system
            .add_member(
                member_id.uuid(),
                id.uuid(),
                user_id.uuid(),
                Role::Owner.as_str(),
            )
            .await
            .expect("a member is added");
        TestOrganization {
            id,
            principal: Principal::Member {
                org_id: id,
                member_id,
                user_id,
                role: Role::Owner,
            },
            token: session.token,
        }
    }

    /// A machine waiting for a member to confirm `code` (eight characters, no
    /// separator), as the gateway stores it. The public key is derived from the
    /// code, so each code is a different machine.
    pub async fn open_worker_pairing(&self, code: &str, hostname: &str) {
        let mut public_key = [7; 32];
        public_key[..code.len()].copy_from_slice(code.as_bytes());
        let now = std::time::SystemTime::now();
        self.platform
            .db()
            .create_pairing(NewPairing {
                id: uuid_v7(),
                code: code.to_owned(),
                poll_secret_hash: [1; 32],
                registration: Registration {
                    public_key,
                    hostname: hostname.to_owned(),
                    os: "linux".to_owned(),
                    arch: "x86_64".to_owned(),
                    worker_version: "0.0.0".to_owned(),
                },
                created_at: now,
                expires_at: now + std::time::Duration::from_secs(600),
            })
            .await
            .expect("a pairing is stored");
    }

    /// An enrollment token of `org` with the id `id` (`enr_…`), such as the one
    /// in enrollment_token.revoke's example. Its token is never shown.
    pub async fn enrollment_token_fixture(&self, org: OrganizationId, id: &str) {
        let id: EnrollmentTokenId = id.parse().expect("an enrollment token id");
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .create_enrollment_token(&gremlet_db::NewEnrollmentToken {
                id: id.uuid(),
                token_hash: id.uuid().as_bytes().repeat(2).as_slice(),
                description: "fixture",
                pool: None,
                labels: &serde_json::json!({}),
                max_uses: 1,
                expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
                created_by_member_id: None,
            })
            .await
            .expect("an enrollment token is stored");
        tenant.commit().await.expect("commit");
    }

    /// A personal access token of `org`'s owner with this id, which api_token.revoke's example
    /// names.
    pub async fn api_token_fixture(&self, org: &TestOrganization, id: &str) {
        let id: gremlet_core::id::ApiTokenId = id.parse().expect("a personal access token id");
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .create_api_token(&gremlet_db::NewApiToken {
                id: id.uuid(),
                member_id: org.principal.member_id().uuid(),
                token_hash: id.uuid().as_bytes().repeat(2).as_slice(),
                name: "fixture",
                last4: "abcd",
                audiences: &["api".to_owned()],
                scopes: &["read".to_owned()],
                expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
            })
            .await
            .expect("a personal access token is stored");
        tenant.commit().await.expect("commit");
    }

    /// Pending CLI sign-ins with the user codes in the device request operations' examples.
    pub async fn device_request_fixtures(&self) {
        for (n, user_code) in ["ABCD-EFGH", "HJKM-NPQR", "STUV-WXYZ"].iter().enumerate() {
            let user_code_hash = crate::oauth::user_code_hash(user_code).expect("a user code");
            let device_code_hash = crate::auth::token_hash(&format!("fixture-device-code-{n}"));
            let created = self
                .platform
                .db()
                .create_device_request(
                    &gremlet_db::NewDeviceRequest {
                        id: uuid::Uuid::now_v7(),
                        device_code_hash: &device_code_hash,
                        user_code_hash: &user_code_hash,
                        client_id: crate::oauth::CLI_CLIENT_ID,
                        scopes: &["read".to_owned(), "issues".to_owned()],
                        requested_from: "198.51.100.200",
                        interval_s: 5,
                        expires_at: OffsetDateTime::now_utc() + Duration::minutes(10),
                    },
                    10,
                )
                .await
                .expect("a device request is stored");
            assert!(created);
        }
    }

    /// The MCP client's requests for access that the oauth_request operations' examples name,
    /// from a registered client.
    pub async fn authorization_request_fixtures(&self) {
        let redirect_uris = ["https://client.example/callback".to_owned()];
        let registered = self
            .platform
            .db()
            .register_client(
                &gremlet_db::NewRegisteredClient {
                    id: uuid::Uuid::now_v7(),
                    client_id: "mcp_fixture",
                    name: "Fixture client",
                    redirect_uris: &redirect_uris,
                    registered_from: "198.51.100.201",
                },
                10,
            )
            .await
            .expect("a client is registered");
        assert!(registered);
        for id in [
            "oar_019ad6a0c3e47b2a9f1d5e8c4b7a6d31",
            "oar_019ad6a0c3e47b2a9f1d5e8c4b7a6d32",
            "oar_019ad6a0c3e47b2a9f1d5e8c4b7a6d33",
        ] {
            let id: gremlet_core::id::AuthorizationRequestId =
                id.parse().expect("an authorization request id");
            let created = self
                .platform
                .db()
                .create_authorization_request(
                    &gremlet_db::NewAuthorizationRequest {
                        id: id.uuid(),
                        client_id: "mcp_fixture",
                        redirect_uri: &redirect_uris[0],
                        code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
                        client_state: Some("fixture-state"),
                        resource: "http://localhost/mcp",
                        scopes: &["read".to_owned(), "issues".to_owned()],
                        requested_from: "198.51.100.201",
                        expires_at: OffsetDateTime::now_utc() + Duration::minutes(10),
                    },
                    10,
                )
                .await
                .expect("an authorization request is stored");
            assert!(created);
        }
    }

    /// A CLI sign-in of the organization's first member, with this authorization id.
    pub async fn oauth_authorization_fixture(&self, org: &TestOrganization, id: &str) {
        let id: OAuthAuthorizationId = id.parse().expect("an OAuth authorization id");
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        let now = OffsetDateTime::now_utc();
        tenant
            .create_oauth_token(&gremlet_db::NewOAuthToken {
                id: uuid::Uuid::now_v7(),
                member_id: org.principal.member_id().uuid(),
                client_id: crate::oauth::CLI_CLIENT_ID,
                family_id: id.uuid(),
                access_hash: &crate::auth::token_hash(&format!("fixture-access-{id}")),
                refresh_hash: &crate::auth::token_hash(&format!("fixture-refresh-{id}")),
                audiences: &["api".to_owned()],
                scopes: &["read".to_owned()],
                signed_in_at: now,
                access_expires_at: now + Duration::hours(1),
                refresh_expires_at: now + Duration::days(30),
                family_expires_at: now + Duration::days(90),
            })
            .await
            .expect("an OAuth token is stored");
        tenant.commit().await.expect("commit");
    }

    /// The template that template.publish, template.archive, and template.restore's examples
    /// name, and the member template.instantiate's example names, so its preview, and so its
    /// hash, is the same in every run.
    pub async fn template_fixtures(&self, org: &TestOrganization) {
        self.platform
            .call(
                org.principal.clone(),
                gremlet_core::model::Via::Api,
                "template.create",
                serde_json::json!({ "slug": "research", "name": "Research", "version": { "node": {
                    "name": "Research", "harness": "codex", "repo_access": "read", "grants": [],
                    "lead": { "name": "Sage", "model": "gpt-6-luna", "effort": "low" } } } }),
            )
            .await
            .expect("a template is created");
        let member: MemberId = "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
            .parse()
            .expect("a member id");
        let user_id = UserId::new();
        let system = self.platform.db().system();
        system
            .create_user(
                user_id.uuid(),
                "templates@fixture.example",
                "templates",
                None,
            )
            .await
            .expect("a user is created");
        system
            .add_member(
                member.uuid(),
                org.id.uuid(),
                user_id.uuid(),
                Role::Admin.as_str(),
            )
            .await
            .expect("a member is added");
    }

    /// invitation.revoke's example revokes.
    pub async fn access_fixtures(&self, org: &TestOrganization) {
        use gremlet_core::id::InvitationId;
        let member: MemberId = "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"
            .parse()
            .expect("a member id");
        let user_id = UserId::new();
        let system = self.platform.db().system();
        system
            .create_user(user_id.uuid(), "access@fixture.example", "access", None)
            .await
            .expect("a user is created");
        system
            .add_member(
                member.uuid(),
                org.id.uuid(),
                user_id.uuid(),
                Role::Member.as_str(),
            )
            .await
            .expect("a member is added");
        let invitation: InvitationId = "inv_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"
            .parse()
            .expect("an invitation id");
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .create_invitation(&gremlet_db::NewInvitation {
                id: invitation.uuid(),
                role: Role::Member.as_str(),
                email: None,
                token_hash: &new_session_token().hash,
                invited_by_member_id: org.principal.member_id().uuid(),
                lifetime_seconds: Duration::days(7).as_seconds_f64(),
            })
            .await
            .expect("an invitation is created");
        tenant.commit().await.expect("commit");
    }

    /// The member member.password_reset's example names. Its own, because that example runs
    /// after member.deactivate's, which deactivates the templates fixture member.
    pub async fn people_fixtures(&self, org: &TestOrganization) {
        let member: MemberId = "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"
            .parse()
            .expect("a member id");
        let user_id = UserId::new();
        let system = self.platform.db().system();
        system
            .create_user(user_id.uuid(), "people@fixture.example", "people", None)
            .await
            .expect("a user is created");
        system
            .add_member(
                member.uuid(),
                org.id.uuid(),
                user_id.uuid(),
                Role::Member.as_str(),
            )
            .await
            .expect("a member is added");
    }

    /// The projects, teams, and agents named in the examples of the structure operations,
    /// in the organization: projects prj_..6d30 (with the repository rep_..6d30) and
    /// prj_..6d31, teams team_..6d30 to team_..6d32 (all in the first project, reporting to the
    /// organization's owner), teams team_..6d33 and team_..6d34 hired on demand below the first,
    /// the draft hire requests hire_..6d30 to hire_..6d32 of the first team, the lead agt_..6d30 of the first team, and its subagent agt_..6d31;
    /// issues iss_..6d30 to iss_..6d32 in the first project, the first blocking the second, and
    /// two pending comments cmt_..6d30 and cmt_..6d31 on the first; team_..6d31 is the first
    /// project's intake team, so issue.send_back's example has somewhere to send.
    pub async fn structure_fixtures(&self, org: &TestOrganization) {
        use gremlet_core::id::{AgentId, ProjectId, ProjectRepositoryId, TeamId};
        use gremlet_db::{NewAgent, NewProject, NewProjectRepository, NewTeam, NewWorkspacePolicy};
        let member_id = org.principal.member_id();
        let id = |suffix: &str| format!("019ad6a0c3e47b2a9f1d5e8c4b7a6d{suffix}");
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        for (suffix, key) in [("30", "FIX"), ("31", "FIXB")] {
            let project: ProjectId = format!("prj_{}", id(suffix)).parse().expect("a project id");
            tenant
                .insert_project(&NewProject {
                    id: project.uuid(),
                    key,
                    name: "Fixture",
                    instructions: "",
                    default_pool: None,
                    visibility: "organization",
                    settings: &serde_json::json!({}),
                    created_by_member_id: Some(member_id.uuid()),
                })
                .await
                .expect("a project is stored");
        }
        let project: ProjectId = format!("prj_{}", id("30")).parse().expect("a project id");
        let repository: ProjectRepositoryId = format!("rep_{}", id("30"))
            .parse()
            .expect("a repository id");
        tenant
            .insert_project_repository(&NewProjectRepository {
                id: repository.uuid(),
                project_id: project.uuid(),
                provider: "git",
                remote_url: "https://git.example.com/fixture.git",
                github_repository_id: None,
                default_branch: "main",
            })
            .await
            .expect("a repository is stored");
        for suffix in ["30", "31", "32", "35"] {
            let team: TeamId = format!("team_{}", id(suffix)).parse().expect("a team id");
            tenant
                .insert_team(&NewTeam {
                    id: team.uuid(),
                    project_id: project.uuid(),
                    parent_team_id: None,
                    reports_to_member_id: Some(member_id.uuid()),
                    name: "Fixture",
                    slug: &format!("fixture-{suffix}"),
                    purpose: "",
                    harness: "codex",
                    harness_version_pin: None,
                    disciplines: &[],
                    instructions: "",
                    repo_access: "write",
                    origin: "standing",
                    target_worker_id: None,
                    target_pool: None,
                    responsible_member_id: member_id.uuid(),
                    visibility: "organization",
                    settings: &serde_json::json!({}),
                })
                .await
                .expect("a team is stored");
        }
        // The override workspace_policy.clear's example removes.
        let cleared: TeamId = format!("team_{}", id("31")).parse().expect("a team id");
        tenant
            .put_workspace_policy(&NewWorkspacePolicy {
                id: uuid_v7(),
                project_id: project.uuid(),
                team_id: Some(cleared.uuid()),
                worker_id: None,
                mode: None,
                fetch: None,
                fetch_depth: None,
                sparse_paths: &["docs".to_owned()],
                repositories: &serde_json::json!([]),
                max_workspaces: Some(1),
                disk_budget_bytes: None,
                after_issue: None,
                keep_warm: None,
                ignored_files: None,
                max_cold_wait_seconds: None,
                set_by_member_id: Some(member_id.uuid()),
            })
            .await
            .expect("a workspace policy is stored");
        let team: TeamId = format!("team_{}", id("30")).parse().expect("a team id");
        for (suffix, kind, handle) in [("30", "lead", "lead"), ("31", "subagent", "helper")] {
            let agent: AgentId = format!("agt_{}", id(suffix)).parse().expect("an agent id");
            tenant
                .insert_agent(&NewAgent {
                    id: agent.uuid(),
                    team_id: team.uuid(),
                    kind,
                    name: "Fixture",
                    handle,
                    avatar_seed: "fixture",
                    role_description: "",
                    instructions: "",
                    model: None,
                    effort: None,
                    tools: None,
                    repo_access: None,
                })
                .await
                .expect("an agent is stored");
        }
        let issue_project: ProjectId = format!("prj_{}", id("30")).parse().expect("a project id");
        for suffix in ["30", "31", "32", "35"] {
            let issue: gremlet_core::id::IssueId =
                format!("iss_{}", id(suffix)).parse().expect("an issue id");
            tenant
                .insert_issue(&gremlet_db::NewIssue {
                    id: issue.uuid(),
                    project_id: issue_project.uuid(),
                    title: "Fixture",
                    description: "",
                    status: "todo",
                    closed: false,
                    priority: "none",
                    assignee_team_id: None,
                    assignee_member_id: None,
                    parent_issue_id: None,
                    due_date: None,
                    responsible_member_id: member_id.uuid(),
                    created_by_member_id: Some(member_id.uuid()),
                    created_by_agent_id: None,
                    client_key: None,
                })
                .await
                .expect("an issue is stored");
        }
        let first_issue: gremlet_core::id::IssueId =
            format!("iss_{}", id("30")).parse().expect("an issue id");
        let second_issue: gremlet_core::id::IssueId =
            format!("iss_{}", id("31")).parse().expect("an issue id");
        tenant
            .insert_issue_relation(first_issue.uuid(), second_issue.uuid(), "blocks")
            .await
            .expect("a relation is stored");
        let intake: TeamId = format!("team_{}", id("31")).parse().expect("a team id");
        tenant
            .set_project_intake(issue_project.uuid(), Some(intake.uuid()), &[])
            .await
            .expect("an intake team is set");
        for suffix in ["30", "31"] {
            let comment: gremlet_core::id::CommentId =
                format!("cmt_{}", id(suffix)).parse().expect("a comment id");
            tenant
                .insert_comment(&gremlet_db::NewComment {
                    id: comment.uuid(),
                    issue_id: first_issue.uuid(),
                    author_member_id: Some(member_id.uuid()),
                    author_agent_id: None,
                    body: "Fixture",
                    delivery: "queue",
                    client_key: None,
                    mentions: &[],
                })
                .await
                .expect("a comment is stored");
        }
        let content: &[u8] = b"Retry limit: 3";
        let hash = gremlet_core::blob::BlobHash::digest(content);
        self.platform
            .blobs()
            .expect("a content store")
            .put(org.id, hash, content.to_vec().into())
            .await
            .expect("fixture content is stored");
        let attachment: gremlet_core::id::AttachmentId = format!("att_{}", id("30"))
            .parse()
            .expect("an attachment id");
        tenant
            .insert_attachment(&gremlet_db::NewAttachment {
                id: attachment.uuid(),
                issue_id: first_issue.uuid(),
                comment_id: None,
                blob_hash: hash,
                filename: "retry.txt",
                media_type: "text/plain",
                size: i64::try_from(content.len()).expect("a small size"),
                uploaded_by_member_id: Some(member_id.uuid()),
                uploaded_by_agent_id: None,
            })
            .await
            .expect("an attachment is stored");
        // The runs, the hold, and the wait in the orchestration operations' examples: an ended
        // run on the first issue, a queued one on the second for run.stop, one on an issue and a
        // team of its own for run.force_end, a paused team for hold.release, and a timer on the
        // first issue.
        let first_team: TeamId = format!("team_{}", id("30")).parse().expect("a team id");
        let second_team: TeamId = format!("team_{}", id("31")).parse().expect("a team id");
        let third_team: TeamId = format!("team_{}", id("32")).parse().expect("a team id");
        let forced_issue: gremlet_core::id::IssueId =
            format!("iss_{}", id("35")).parse().expect("an issue id");
        let forced_team: TeamId = format!("team_{}", id("35")).parse().expect("a team id");
        for (suffix, issue, team) in [
            ("30", first_issue, first_team),
            ("31", second_issue, second_team),
            ("35", forced_issue, forced_team),
        ] {
            let run: gremlet_core::id::RunId =
                format!("run_{}", id(suffix)).parse().expect("a run id");
            tenant
                .insert_run(run.uuid(), issue.uuid(), team.uuid(), member_id.uuid())
                .await
                .expect("a run is stored");
            if suffix == "30" {
                tenant
                    .end_run(run.uuid(), "finished", None, Some("Fixture"))
                    .await
                    .expect("a run ends");
            }
        }
        let hold: gremlet_core::id::HoldId =
            format!("hold_{}", id("30")).parse().expect("a hold id");
        tenant
            .insert_hold(&gremlet_db::NewHold {
                id: hold.uuid(),
                scope_type: "team",
                scope_id: third_team.uuid(),
                reason: "paused",
                note: None,
                set_by_member_id: Some(member_id.uuid()),
                set_by_team_id: None,
            })
            .await
            .expect("a hold is stored");
        tenant
            .insert_wait(&gremlet_db::NewWait {
                id: format!("wait_{}", id("30"))
                    .parse::<gremlet_core::id::WaitId>()
                    .expect("a wait id")
                    .uuid(),
                issue_id: first_issue.uuid(),
                created_by_run_id: None,
                kind: "timer",
                waited_issue_id: None,
                reference: None,
                note: Some("Fixture"),
                due_at: Some(OffsetDateTime::now_utc() + Duration::days(1)),
                expires_at: OffsetDateTime::now_utc() + Duration::days(7),
            })
            .await
            .expect("a wait is stored");
        let budget: gremlet_core::id::BudgetId =
            format!("bud_{}", id("30")).parse().expect("a budget id");
        tenant
            .set_budget(&gremlet_db::NewBudget {
                id: budget.uuid(),
                scope_type: "project",
                scope_id: project.uuid(),
                metric: "tokens",
                period: "month",
                limit_value: 1_000_000.0,
                thresholds: &[50, 80, 100],
                set_by_member_id: Some(member_id.uuid()),
                carved_from_budget_id: None,
            })
            .await
            .expect("a budget is stored");
        let manager: TeamId = format!("team_{}", id("30")).parse().expect("a team id");
        for suffix in ["33", "34"] {
            let team: TeamId = format!("team_{}", id(suffix)).parse().expect("a team id");
            tenant
                .insert_team(&NewTeam {
                    id: team.uuid(),
                    project_id: project.uuid(),
                    parent_team_id: Some(manager.uuid()),
                    reports_to_member_id: None,
                    name: "Hired fixture",
                    slug: &format!("hired-{suffix}"),
                    purpose: "",
                    harness: "codex",
                    harness_version_pin: None,
                    disciplines: &[],
                    instructions: "",
                    repo_access: "write",
                    origin: "on_demand",
                    target_worker_id: None,
                    target_pool: None,
                    responsible_member_id: member_id.uuid(),
                    visibility: "organization",
                    settings: &serde_json::json!({}),
                })
                .await
                .expect("a hired team is stored");
        }
        for suffix in ["30", "31", "32"] {
            let hire: gremlet_core::id::HireRequestId = format!("hire_{}", id(suffix))
                .parse()
                .expect("a hire request id");
            tenant
                .draft_hire(&gremlet_db::NewHireRequest {
                    id: hire.uuid(),
                    managing_team_id: manager.uuid(),
                    child_key: "development",
                    issue_id: None,
                    budgets: &serde_json::json!([]),
                    dedupe_key: &format!("fixture-{suffix}"),
                    requested_by_member_id: Some(member_id.uuid()),
                    requested_by_agent: None,
                })
                .await
                .expect("a hire request is stored");
        }
        tenant.commit().await.expect("commit");
    }

    /// The secret named in secret.delete's example, DEPLOY_TOKEN on project prj_..6d30 of
    /// [Self::structure_fixtures], set through the registry like any secret.
    pub async fn secret_fixtures(&self, org: &TestOrganization) {
        self.platform
            .call(
                org.principal.clone(),
                gremlet_core::model::Via::Api,
                "secret.set",
                serde_json::json!({ "name": "DEPLOY_TOKEN", "value": "fixture-value",
                    "project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30" }),
            )
            .await
            .expect("a secret is set");
    }

    /// The ask and approval in the ask and approval operations' examples: ask_..6d30, an open
    /// question, and apr_..6d30, a pending harness prompt, on issue iss_..6d32 of team
    /// team_..6d30 of [Self::structure_fixtures], with `org`'s owner responsible.
    pub async fn guardrail_fixtures(&self, org: &TestOrganization) {
        self.ask_and_approval(
            org,
            "ask_019ad6a0c3e47b2a9f1d5e8c4b7a6d30",
            "apr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30",
            "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d32",
            "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30",
            "Which database should the service use?",
        )
        .await;
    }

    /// The notification and the push subscription in the notification operations' examples:
    /// ntf_..6d30 and psub_..6d30 of `org`'s owner, on the issue of [Self::guardrail_fixtures].
    pub async fn notification_fixtures(&self, org: &TestOrganization) {
        self.notification_fixture(
            org,
            "ntf_019ad6a0c3e47b2a9f1d5e8c4b7a6d30",
            "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d32",
            "Answer: Which database should the service use?",
        )
        .await;
        self.push_subscription_fixture(
            org,
            "psub_019ad6a0c3e47b2a9f1d5e8c4b7a6d30",
            "https://push.example.net/push/fixture",
        )
        .await;
    }

    /// An unread notification of `org`'s owner on an issue.
    pub async fn notification_fixture(
        &self,
        org: &TestOrganization,
        id: &str,
        issue: &str,
        title: &str,
    ) {
        use gremlet_core::id::{CommentId, IssueId, NotificationId};
        let id: NotificationId = id.parse().expect("a notification id");
        let parts = serde_json::json!({ "kind": "mention", "comment": title });
        let issue: IssueId = issue.parse().expect("an issue id");
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .insert_notification(&gremlet_db::NewNotification {
                id: id.uuid(),
                member_id: org.principal.member_id().uuid(),
                kind: "mention",
                issue_id: Some(issue.uuid()),
                reference: &format!("comment:{}", CommentId::new()),
                title,
                excerpt: Some(title),
                action_required: false,
                push_defaults: &[],
                team_id: None,
                parts: &parts,
            })
            .await
            .expect("a notification is stored")
            .expect("the notification is new");
        tenant
            .commit()
            .await
            .expect("the notification is committed");
    }

    /// A push subscription of `org`'s owner, with keys nobody holds.
    pub async fn push_subscription_fixture(
        &self,
        org: &TestOrganization,
        id: &str,
        endpoint: &str,
    ) {
        use gremlet_core::id::PushSubscriptionId;
        let id: PushSubscriptionId = id.parse().expect("a push subscription id");
        let mut p256dh = [7; 65];
        p256dh[0] = 4;
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .upsert_push_subscription(&gremlet_db::NewPushSubscription {
                id: id.uuid(),
                member_id: org.principal.member_id().uuid(),
                endpoint,
                p256dh: &p256dh,
                auth: &[9; 16],
                device: Some("Fixture"),
            })
            .await
            .expect("a push subscription is stored");
        tenant
            .commit()
            .await
            .expect("the subscription is committed");
    }

    /// An open question and a pending harness prompt on an issue of a team.
    pub async fn ask_and_approval(
        &self,
        org: &TestOrganization,
        ask: &str,
        approval: &str,
        issue: &str,
        team: &str,
        prompt: &str,
    ) {
        use gremlet_core::id::{ApprovalId, AskId, IssueId, TeamId};
        let ask: AskId = ask.parse().expect("an ask id");
        let approval: ApprovalId = approval.parse().expect("an approval id");
        let issue: IssueId = issue.parse().expect("an issue id");
        let team: TeamId = team.parse().expect("a team id");
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .insert_ask(&gremlet_db::NewAsk {
                id: ask.uuid(),
                issue_id: issue.uuid(),
                run_id: None,
                team_id: team.uuid(),
                kind: "question",
                prompt,
                options: serde_json::json!([
                    { "label": "Postgres", "effect": "Postgres and its migrations" },
                    { "label": "SQLite", "effect": "A single file" },
                ]),
                secret_name: None,
                command: None,
            })
            .await
            .expect("an ask is stored");
        let arguments = serde_json::json!({ "command": prompt });
        tenant
            .insert_approval(&gremlet_db::NewApproval {
                id: approval.uuid(),
                issue_id: issue.uuid(),
                run_id: None,
                requested_by_team_id: team.uuid(),
                requested_by_agent_id: None,
                requested_by_agent: "lead",
                gate: Some("harness_permission"),
                operation: "Bash",
                arguments: &arguments,
                arguments_hash: &"0".repeat(64),
                definition_hash: &"0".repeat(64),
                summary: prompt,
                expires_at: OffsetDateTime::now_utc() + Duration::days(1),
                base: None,
                approver_member_id: None,
            })
            .await
            .expect("an approval is stored");
        tenant
            .commit()
            .await
            .expect("the ask and approval are committed");
    }

    /// The rules in the rule operations' examples: rule_..6d30, an organization rule, and
    /// rule_..6d31, a rule of team team_..6d30 of [Self::structure_fixtures].
    pub async fn context_fixtures(&self, org: &TestOrganization) {
        use gremlet_core::id::{RuleId, TeamId};
        use gremlet_db::{NewRuleVersion, RuleOwner};
        let member_id = org.principal.member_id();
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        let team: TeamId = "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
            .parse()
            .expect("a team id");
        let selector = serde_json::json!({});
        for (suffix, key, team_id) in [("30", "fixture", None), ("31", "fixture-team", Some(team))]
        {
            let id: RuleId = format!("rule_019ad6a0c3e47b2a9f1d5e8c4b7a6d{suffix}")
                .parse()
                .expect("a rule id");
            let owner = RuleOwner {
                owner_type: if team_id.is_some() {
                    "team"
                } else {
                    "organization"
                },
                project_id: None,
                team_id: team_id.map(TeamId::uuid),
                member_id: None,
            };
            tenant
                .insert_rule(
                    id.uuid(),
                    "rule",
                    owner,
                    key,
                    &NewRuleVersion {
                        description: "A fixture rule",
                        selector: &selector,
                        load_mode: "always",
                        enabled: true,
                        body: "Follow the fixture.",
                        restored_from_version: None,
                        author_member_id: member_id.uuid(),
                        author_run_id: None,
                    },
                )
                .await
                .expect("a rule is stored");
        }
        let lead = serde_json::json!({ "roles": ["lead"] });
        tenant
            .insert_rule(
                "rule_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"
                    .parse::<RuleId>()
                    .expect("a rule id")
                    .uuid(),
                "memory",
                RuleOwner {
                    owner_type: "team",
                    project_id: None,
                    team_id: Some(team.uuid()),
                    member_id: None,
                },
                "decisions",
                &NewRuleVersion {
                    description: "Decisions the team made and why",
                    selector: &lead,
                    load_mode: "index",
                    enabled: true,
                    body: "Keep the fixture.",
                    restored_from_version: None,
                    author_member_id: member_id.uuid(),
                    author_run_id: None,
                },
            )
            .await
            .expect("a memory entry is stored");
        tenant.commit().await.expect("commit");
    }

    /// Another platform on the same database with its own connections, as a second replica
    /// would be.
    pub async fn replica(&self) -> Platform {
        Platform::connect(&self.database.url(), 8, Keyring::new(master_key()))
            .await
            .expect("a second platform connects")
    }

    /// The database's URL, for a platform in another process.
    pub fn database_url(&self) -> String {
        self.database.url()
    }

    /// A worker of `org` that is online, as a gateway records its connection, so runs can be
    /// placed on it. Each call enrolls another machine.
    pub async fn online_worker(&self, org: &TestOrganization) -> WorkerCredential {
        let db = self.platform.db();
        let token_hash: [u8; 32] = rand_bytes();
        let mut tenant = db
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .create_enrollment_token(&gremlet_db::NewEnrollmentToken {
                id: uuid_v7(),
                token_hash: &token_hash,
                description: "online worker",
                pool: None,
                labels: &serde_json::json!({}),
                max_uses: 1,
                expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
                created_by_member_id: None,
            })
            .await
            .expect("an enrollment token is stored");
        tenant.commit().await.expect("commit");
        let worker_id = WorkerId::new();
        let enrolled = db
            .enroll(
                org.id,
                token_hash,
                worker_id,
                Registration {
                    public_key: rand_bytes(),
                    hostname: "online-host".to_owned(),
                    os: "linux".to_owned(),
                    arch: "x86_64".to_owned(),
                    worker_version: "0.0.0".to_owned(),
                },
                std::time::SystemTime::now(),
            )
            .await
            .expect("a worker enrolls");
        assert!(matches!(enrolled, Enrollment::Enrolled(_)));
        let credential = db
            .credential(worker_id)
            .await
            .expect("a credential")
            .expect("the worker exists");
        db.connected(
            &credential,
            Connection {
                connection_id: uuid_v7(),
                gateway_replica: "test".to_owned(),
                at: std::time::SystemTime::now(),
                worker_version: "0.0.0".to_owned(),
                availability: WorkerAvailability::Accepting,
                features: Vec::new(),
                protocol_minor: 1,
            },
        )
        .await
        .expect("the worker connects");
        credential
    }

    /// The worker in worker.remove's example, wkr_..6d32: the organization's, enrolled and
    /// never connected.
    pub async fn worker_remove_fixture(&self, org: &TestOrganization) {
        self.worker_fixture(
            org,
            "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d32",
            0xb5,
            "removal-host",
        )
        .await;
    }

    /// A worker of the organization with this id, enrolled and never connected. `seed` makes
    /// its enrollment token and key.
    async fn worker_fixture(&self, org: &TestOrganization, id: &str, seed: u8, hostname: &str) {
        let db = self.platform.db();
        let token_hash = [seed; 32];
        let mut tenant = db
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .create_enrollment_token(&gremlet_db::NewEnrollmentToken {
                id: uuid_v7(),
                token_hash: &token_hash,
                description: hostname,
                pool: None,
                labels: &serde_json::json!({}),
                max_uses: 1,
                expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
                created_by_member_id: None,
            })
            .await
            .expect("an enrollment token is stored");
        tenant.commit().await.expect("commit");
        let enrolled = db
            .enroll(
                org.id,
                token_hash,
                id.parse().expect("a worker id"),
                Registration {
                    public_key: [seed.wrapping_add(1); 32],
                    hostname: hostname.to_owned(),
                    os: "linux".to_owned(),
                    arch: "x86_64".to_owned(),
                    worker_version: "0.0.0".to_owned(),
                },
                std::time::SystemTime::now(),
            )
            .await
            .expect("a worker enrolls");
        assert!(matches!(enrolled, Enrollment::Enrolled(_)));
    }

    /// The worker, logins, and key named in the login and key operations' examples: the
    /// organization's shared worker wkr_..6d30, enrolled and never connected, with a Claude Code
    /// and a Codex login and two oh-my-pi logins (xai-oauth, the chosen one, and openai-codex)
    /// whose notices its owner acknowledged, and the organization's Claude Code key.
    pub async fn account_fixtures(&self, org: &TestOrganization) {
        let db = self.platform.db();
        let member_id = org.principal.member_id();
        let worker_id: WorkerId = "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
            .parse()
            .expect("a worker id");
        self.worker_fixture(org, &worker_id.to_string(), 0xa5, "accounts-host")
            .await;
        let mut tenant = db
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        for (harness, provider) in [
            (gremlet_core::model::Harness::ClaudeCode, None),
            (gremlet_core::model::Harness::Codex, None),
            (gremlet_core::model::Harness::OhMyPi, Some("xai-oauth")),
            (gremlet_core::model::Harness::OhMyPi, Some("openai-codex")),
        ] {
            let provider = crate::accounts::provider_for(harness, provider).expect("a provider");
            let login = tenant
                .insert_login(&gremlet_db::NewLogin {
                    id: uuid_v7(),
                    worker_id: worker_id.uuid(),
                    harness: harness.as_str(),
                    provider: &provider,
                    created_by_member_id: member_id.uuid(),
                })
                .await
                .expect("a login is stored");
            let notice = crate::accounts::notice(harness, &provider, true);
            tenant
                .insert_acknowledgement(&gremlet_db::NewAcknowledgement {
                    account_id: login.id,
                    member_id: member_id.uuid(),
                    harness: harness.as_str(),
                    provider: &provider,
                    notice_kind: notice.kind.as_str(),
                    notice_version: notice.version,
                    text_hash: &notice.text_hash(),
                })
                .await
                .expect("an acknowledgement is stored");
        }
        let keys = self
            .platform
            .keys()
            .keys(&mut tenant)
            .await
            .expect("a data key");
        let secret_id = uuid_v7();
        let name = "GREMLET_ORGANIZATION_KEY_FIXTURE";
        let sealed = crate::secrets::seal(
            &keys,
            secret_id,
            gremlet_db::SecretScope::Organization,
            name,
            &crate::secrets::SecretValue::new("sk-fixture".to_owned()).expect("a value"),
        )
        .expect("a sealed key");
        tenant
            .insert_secret(&gremlet_db::NewSecret {
                id: secret_id,
                scope: gremlet_db::SecretScope::Organization,
                name,
                ciphertext: &sealed.ciphertext,
                nonce: &sealed.nonce,
                key_version: sealed.key_version,
                created_by_member_id: Some(member_id.uuid()),
            })
            .await
            .expect("a key secret is stored");
        tenant
            .insert_harness_key(&gremlet_db::NewHarnessKey {
                id: uuid_v7(),
                harness: "claude_code",
                provider: "anthropic",
                secret_id,
                created_by_member_id: member_id.uuid(),
            })
            .await
            .expect("an organization key is stored");
        tenant.commit().await.expect("commit");
    }

    /// The workspace terminal the workspace terminal operations' examples name: the login
    /// fixtures' shared worker wkr_..6d30, connected, opening terminals and fetching repositories
    /// ahead of a move (the example of `worker_repository.prefetch`), holds the workspace of
    /// the structure fixtures' issue iss_..6d30, and term_..6d30 is a terminal of the
    /// organization's member in it.
    pub async fn terminal_fixtures(&self, org: &TestOrganization) {
        let db = self.platform.db();
        let worker_id: WorkerId = "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
            .parse()
            .expect("a worker id");
        let credential = db
            .credential(worker_id)
            .await
            .expect("a credential")
            .expect("the login fixtures' worker exists");
        db.connected(
            &credential,
            Connection {
                connection_id: uuid_v7(),
                gateway_replica: "test".to_owned(),
                at: std::time::SystemTime::now(),
                worker_version: "0.0.0".to_owned(),
                availability: WorkerAvailability::Accepting,
                features: vec![
                    crate::ops::TERMINAL_FEATURE.to_owned(),
                    crate::ops::PREFETCH_FEATURE.to_owned(),
                ],
                protocol_minor: 1,
            },
        )
        .await
        .expect("the worker connects");
        self.workspace_terminal(
            org,
            "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
                .parse()
                .expect("an issue id"),
            worker_id,
            "term_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
                .parse()
                .expect("a terminal id"),
        )
        .await;
    }

    /// The team, worker, and move the relocation operations' examples name: team_..6d36 and
    /// team_..6d37 of the structure fixtures' project, both on Codex with no open issue; the
    /// organization member's personal worker wkr_..6d36, connected and offering Codex, with no
    /// Codex login, where the organization has no Codex key (so a move there waits for a
    /// credential); and rel_..6d30, team_..6d37's move there, waiting for one. Call after the
    /// structure and login fixtures.
    pub async fn relocation_fixtures(&self, org: &TestOrganization) {
        use gremlet_core::id::{RelocationId, TeamId};
        use gremlet_core::worker::{Capabilities, HarnessInstallation};
        let db = self.platform.db();
        let member_id = org.principal.member_id();
        let worker_id: WorkerId = "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d36"
            .parse()
            .expect("a worker id");
        self.worker_fixture(org, &worker_id.to_string(), 0xb6, "relocation-host")
            .await;
        let credential = db
            .credential(worker_id)
            .await
            .expect("a credential")
            .expect("the worker exists");
        let connection_id = uuid_v7();
        db.connected(
            &credential,
            Connection {
                connection_id,
                gateway_replica: "test".to_owned(),
                at: std::time::SystemTime::now(),
                worker_version: "0.0.0".to_owned(),
                availability: WorkerAvailability::Accepting,
                features: vec![crate::ops::PREFETCH_FEATURE.to_owned()],
                protocol_minor: 1,
            },
        )
        .await
        .expect("the worker connects");
        db.set_capabilities(
            &credential,
            connection_id,
            Capabilities {
                harnesses: vec![HarnessInstallation {
                    harness: gremlet_core::model::Harness::Codex,
                    version: "0.9.0".to_owned(),
                }],
                max_attempts: Some(2),
            },
            std::time::SystemTime::now(),
        )
        .await
        .expect("the worker offers Codex");
        self.database
            .make_personal(worker_id.uuid(), member_id.uuid())
            .await;
        let mut tenant = db
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        let project: gremlet_core::id::ProjectId = "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
            .parse()
            .expect("a project id");
        for suffix in ["36", "37"] {
            let team: TeamId = format!("team_019ad6a0c3e47b2a9f1d5e8c4b7a6d{suffix}")
                .parse()
                .expect("a team id");
            tenant
                .insert_team(&gremlet_db::NewTeam {
                    id: team.uuid(),
                    project_id: project.uuid(),
                    parent_team_id: None,
                    reports_to_member_id: Some(member_id.uuid()),
                    name: "Movers",
                    slug: &format!("movers-{suffix}"),
                    purpose: "",
                    harness: "codex",
                    harness_version_pin: None,
                    disciplines: &[],
                    instructions: "",
                    repo_access: "write",
                    origin: "standing",
                    target_worker_id: None,
                    target_pool: None,
                    responsible_member_id: member_id.uuid(),
                    visibility: "organization",
                    settings: &serde_json::json!({}),
                })
                .await
                .expect("a team is stored");
        }
        let relocation: RelocationId = "rel_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
            .parse()
            .expect("a move id");
        let team: TeamId = "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d37"
            .parse()
            .expect("a team id");
        tenant
            .insert_relocation(&gremlet_db::NewRelocation {
                id: relocation.uuid(),
                team_id: team.uuid(),
                issue_id: None,
                target_worker_id: Some(worker_id.uuid()),
                target_pool: None,
                requested_by_member_id: member_id.uuid(),
                state: "waiting_credential",
            })
            .await
            .expect("a move is stored");
        tenant.commit().await.expect("commit");
    }

    /// A checkpoint of the workspace of `issue` that `worker` took, the workspace's newest; with
    /// `git_operation`, taken while a checkout was in the middle of that operation.
    pub async fn checkpoint_fixture(
        &self,
        org: &TestOrganization,
        issue: gremlet_core::id::IssueId,
        worker: WorkerId,
        git_operation: Option<&str>,
    ) -> gremlet_core::id::CheckpointId {
        let id = gremlet_core::id::CheckpointId::new();
        self.store_checkpoint(org, issue, worker, id, "auto", None, git_operation)
            .await
    }

    /// A leftover checkpoint of the workspace of `issue` that `worker` stored for `attempt`
    /// of `run` after it was fenced, kept beside the workspace's checkpoints.
    pub async fn leftover_fixture(
        &self,
        org: &TestOrganization,
        issue: gremlet_core::id::IssueId,
        worker: WorkerId,
        attempt: (gremlet_core::id::RunId, i32),
    ) -> gremlet_core::id::CheckpointId {
        let id = gremlet_core::id::CheckpointId::new();
        self.store_checkpoint(org, issue, worker, id, "leftover", Some(attempt), None)
            .await
    }

    /// The leftovers the leftover operations' examples name, in the workspace of the terminal
    /// fixtures' issue iss_..6d30 that wkr_..6d30 stored: ckp_..6d31 to take and ckp_..6d32 to
    /// discard. Call after the terminal fixtures.
    pub async fn leftover_fixtures(&self, org: &TestOrganization) {
        let issue = "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
            .parse()
            .expect("an issue id");
        let worker = "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
            .parse()
            .expect("a worker id");
        for id in [
            "ckp_019ad6a0c3e47b2a9f1d5e8c4b7a6d31",
            "ckp_019ad6a0c3e47b2a9f1d5e8c4b7a6d32",
        ] {
            let id = id.parse().expect("a checkpoint id");
            self.store_checkpoint(org, issue, worker, id, "leftover", None, None)
                .await;
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn store_checkpoint(
        &self,
        org: &TestOrganization,
        issue: gremlet_core::id::IssueId,
        worker: WorkerId,
        id: gremlet_core::id::CheckpointId,
        kind: &str,
        attempt: Option<(gremlet_core::id::RunId, i32)>,
        git_operation: Option<&str>,
    ) -> gremlet_core::id::CheckpointId {
        let hash = gremlet_core::blob::BlobHash::digest(id.to_string().as_bytes());
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        let workspace = tenant
            .lock_workspace(issue.uuid())
            .await
            .expect("the issue's workspace")
            .expect("the issue has a workspace");
        tenant
            .insert_checkpoint(&gremlet_db::NewCheckpoint {
                id: id.uuid(),
                workspace_id: workspace.id,
                kind,
                worker_id: worker.uuid(),
                run_id: attempt.map(|(run, _)| run.uuid()),
                attempt: attempt.map(|(_, number)| number),
                base_ref: "",
                tree_id: "tree",
                bundle_hash: hash,
                chunks: &[hash],
                size: 4,
                skipped: &[],
                base_id: workspace.last_checkpoint_id,
                git_operation,
            })
            .await
            .expect("a checkpoint is stored");
        tenant.commit().await.expect("commit");
        id
    }

    /// A terminal of the organization's member, not attached yet, in the workspace of `issue`,
    /// which `worker` holds from now on.
    pub async fn workspace_terminal(
        &self,
        org: &TestOrganization,
        issue: gremlet_core::id::IssueId,
        worker: WorkerId,
        terminal: gremlet_core::id::TerminalId,
    ) {
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        let workspace = tenant
            .hold_workspace(issue.uuid(), worker.uuid())
            .await
            .expect("the issue's workspace is held");
        tenant
            .insert_workspace_terminal(&gremlet_db::NewWorkspaceTerminal {
                id: terminal.uuid(),
                issue_id: issue.uuid(),
                workspace_id: workspace.id,
                worker_id: worker.uuid(),
                member_id: org.principal.member_id().uuid(),
                ticket_hash: &rand_bytes(),
                expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
            })
            .await
            .expect("a workspace terminal is stored");
        tenant.commit().await.expect("commit");
    }

    /// The change report the issue change operations' examples read: on the structure
    /// fixtures' first issue, by its team, on the login fixtures' worker, of the project's
    /// repository. Needs [Self::structure_fixtures] and [Self::account_fixtures].
    pub async fn change_fixtures(&self, org: &TestOrganization) {
        let example = |prefix: &str| format!("{prefix}_019ad6a0c3e47b2a9f1d5e8c4b7a6d30");
        self.change_report(
            org,
            example("iss").parse().expect("an issue id"),
            example("team").parse().expect("a team id"),
            example("wkr").parse().expect("a worker id"),
            example("rep").parse().expect("a repository id"),
            "example-change",
        )
        .await;
        let issue: gremlet_core::id::IssueId = example("iss").parse().expect("an issue id");
        for (id, title) in [
            ("dlv_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "Release notes"),
            ("dlv_019ad6a0c3e47b2a9f1d5e8c4b7a6d31", "Migration guide"),
        ] {
            self.deliverable_fixture(org, Some(id), issue, title).await;
        }
    }

    /// The files the Drive operations' examples name, in the organization's Drive:
    /// notes/plan.md, and notes/old.md for drive.delete's example to delete.
    pub async fn drive_fixtures(&self, org: &TestOrganization) {
        for path in ["notes/plan.md", "notes/old.md"] {
            self.platform
                .call(
                    org.principal.clone(),
                    gremlet_core::model::Via::Api,
                    "drive.write",
                    serde_json::json!({ "scope": "organization", "path": path,
                        "text": "A fixture file." }),
                )
                .await
                .expect("a Drive file is written");
        }
    }

    /// A link submitted for review on `issue` by the organization's member, titled `title`;
    /// with `id`, under that id. deliverable.get, review, and withdraw's examples name two.
    pub async fn deliverable_fixture(
        &self,
        org: &TestOrganization,
        id: Option<&str>,
        issue: gremlet_core::id::IssueId,
        title: &str,
    ) -> gremlet_core::id::DeliverableId {
        let id: gremlet_core::id::DeliverableId = id
            .map_or_else(gremlet_core::id::DeliverableId::new, |id| {
                id.parse().expect("a deliverable id")
            });
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        let url = format!("https://example.com/{}", title.replace(' ', "-"));
        tenant
            .insert_deliverable(&gremlet_db::NewDeliverable {
                id: id.uuid(),
                issue_id: issue.uuid(),
                run_id: None,
                submitted_by_agent_id: None,
                submitted_by_member_id: Some(org.principal.member_id().uuid()),
                kind: "link",
                title,
                note: None,
                repository_id: None,
                branch: None,
                path: None,
                url: Some(&url),
                action_at: None,
                pull_request_id: None,
            })
            .await
            .expect("a deliverable is stored");
        tenant.commit().await.expect("commit");
        id
    }

    /// An ended run of `team` on `issue`, on `worker`, whose changes report lists README.md
    /// of `repository` with a stored diff and docs/plan.md with its two texts; `marker` is in
    /// the branch, the diff and the texts. Called with the issue, team, worker and repository of
    /// the examples, it is what issue.changes, issue.change_diff and issue.change_document read.
    pub async fn change_report(
        &self,
        org: &TestOrganization,
        issue: gremlet_core::id::IssueId,
        team: gremlet_core::id::TeamId,
        worker: WorkerId,
        repository: gremlet_core::id::ProjectRepositoryId,
        marker: &str,
    ) {
        use crate::ops::{DiffState, DocumentTexts, FileChange, FileStatus, RepositoryChanges};
        let mut document = Vec::new();
        for text in [
            format!("# Plan\n\n{marker}\n"),
            format!("# Plan\n\n{marker}, revised\n"),
        ] {
            let hash = gremlet_core::blob::BlobHash::digest(text.as_bytes());
            self.platform
                .blobs()
                .expect("a content store")
                .put(org.id, hash, text.into_bytes().into())
                .await
                .expect("a document's text is stored");
            document.push(Some(hash.to_string()));
        }
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.id.uuid())
            .await
            .expect("a tenant transaction");
        let run = uuid_v7();
        tenant
            .insert_run(
                run,
                issue.uuid(),
                team.uuid(),
                org.principal.member_id().uuid(),
            )
            .await
            .expect("a run is stored");
        let session = tenant
            .session_for(issue.uuid(), team.uuid(), "codex")
            .await
            .expect("a session is stored");
        tenant
            .insert_attempt(run, 1, worker.uuid(), session.id, &issue.to_string())
            .await
            .expect("an attempt is stored");
        let diff = format!("diff --git a/README.md b/README.md\n+{marker}\n");
        let repositories = serde_json::to_value([RepositoryChanges {
            repository_id: Some(repository),
            remote_url: String::new(),
            path: "app".to_owned(),
            branch: Some(format!("gremlet/{marker}")),
            base_ref: "main".to_owned(),
            base_sha: None,
            head_sha: None,
            pushed_sha: None,
            commits: Vec::new(),
            commits_truncated: false,
            committed: vec![
                FileChange {
                    path: "README.md".to_owned(),
                    old_path: None,
                    status: FileStatus::Modified,
                    additions: Some(1),
                    deletions: Some(0),
                    binary: false,
                    diff: DiffState::Stored,
                    diff_bytes: Some(diff.len() as u64),
                    text: None,
                    document: None,
                    before_text: None,
                    after_text: None,
                },
                FileChange {
                    path: "docs/plan.md".to_owned(),
                    old_path: None,
                    status: FileStatus::Modified,
                    additions: Some(1),
                    deletions: Some(1),
                    binary: false,
                    diff: DiffState::NotStored,
                    diff_bytes: None,
                    text: None,
                    document: Some(DocumentTexts {
                        before: document[0].take(),
                        after: document[1].take(),
                    }),
                    before_text: None,
                    after_text: None,
                },
            ],
            uncommitted: Vec::new(),
            files_truncated: false,
        }])
        .expect("a report is JSON");
        let repository = repository.to_string();
        tenant
            .replace_workspace_change(
                &gremlet_db::NewWorkspaceChange {
                    id: uuid_v7(),
                    issue_id: issue.uuid(),
                    run_id: run,
                    attempt: 1,
                    worker_id: worker.uuid(),
                    repositories: &repositories,
                },
                &[gremlet_db::NewChangeDiff {
                    repository_id: &repository,
                    scope: "committed",
                    path: "README.md",
                    diff: &diff,
                }],
            )
            .await
            .expect("a report is stored");
        tenant
            .end_run(run, "finished", None, Some("Fixture"))
            .await
            .expect("the run ends");
        tenant.commit().await.expect("commit");
    }

    /// A worker enrolled into `pool` and connected; returns it and its connection, on which
    /// tests record what it reports. It is shared, so it announces that it runs attempts in
    /// containers, as a shared worker must to take any (section 7.2).
    pub async fn enrolled_worker(
        &self,
        org: OrganizationId,
        hostname: &str,
        pool: Option<&str>,
    ) -> (gremlet_core::id::WorkerId, uuid::Uuid) {
        let db = self.platform.db();
        let mut token_hash = [0u8; 32];
        token_hash[..16].copy_from_slice(uuid_v7().as_bytes());
        let mut tenant = db
            .begin_tenant(org.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .create_enrollment_token(&gremlet_db::NewEnrollmentToken {
                id: uuid_v7(),
                token_hash: &token_hash,
                description: hostname,
                pool,
                labels: &serde_json::json!({}),
                max_uses: 1,
                expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
                created_by_member_id: None,
            })
            .await
            .expect("an enrollment token is stored");
        tenant.commit().await.expect("commit");
        let worker_id = gremlet_core::id::WorkerId::new();
        let mut public_key = [0u8; 32];
        public_key[..16].copy_from_slice(worker_id.uuid().as_bytes());
        let enrolled = db
            .enroll(
                org,
                token_hash,
                worker_id,
                Registration {
                    public_key,
                    hostname: hostname.to_owned(),
                    os: "linux".to_owned(),
                    arch: "x86_64".to_owned(),
                    worker_version: "0.0.0".to_owned(),
                },
                std::time::SystemTime::now(),
            )
            .await
            .expect("a worker enrolls");
        assert!(matches!(enrolled, Enrollment::Enrolled(_)));
        let credential = db
            .credential(worker_id)
            .await
            .expect("a credential")
            .expect("a registered worker");
        let connection_id = uuid_v7();
        db.connected(
            &credential,
            gremlet_core::worker::Connection {
                connection_id,
                gateway_replica: "test".to_owned(),
                at: std::time::SystemTime::now(),
                worker_version: "0.0.0".to_owned(),
                availability: gremlet_core::model::WorkerAvailability::Accepting,
                features: vec![crate::scheduler::RUNTIME_CONTAINER.to_owned()],
                protocol_minor: 1,
            },
        )
        .await
        .expect("connected");
        (worker_id, connection_id)
    }

    pub fn database(&self) -> &gremlet_db::Db {
        &self.database.db
    }

    pub async fn drop(self) {
        self.database.drop().await;
    }
}

/// A run channel that records what the orchestrator sends, for tests. With `refuse` set, every
/// assignment fails as if the worker were not connected.
#[derive(Default)]
pub struct RecordingChannel {
    pub assignments: std::sync::Mutex<Vec<RunAssignment>>,
    pub cancels: std::sync::Mutex<Vec<RunCancel>>,
    pub refuse: std::sync::atomic::AtomicBool,
}

impl RecordingChannel {
    pub fn assignments(&self) -> Vec<RunAssignment> {
        self.assignments.lock().expect("the lock").clone()
    }

    pub fn cancels(&self) -> Vec<RunCancel> {
        self.cancels.lock().expect("the lock").clone()
    }
}

#[async_trait::async_trait]
impl RunChannel for RecordingChannel {
    async fn assign(&self, assignment: RunAssignment) -> Result<(), ChannelError> {
        if self.refuse.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(ChannelError::NotConnected);
        }
        self.assignments.lock().expect("the lock").push(assignment);
        Ok(())
    }

    async fn cancel(&self, cancel: RunCancel) -> Result<(), ChannelError> {
        self.cancels.lock().expect("the lock").push(cancel);
        Ok(())
    }
}

/// A scheduler that places every run on one worker, for tests.
pub struct OneWorker(pub gremlet_core::id::WorkerId);

#[async_trait::async_trait]
impl WorkerChooser for OneWorker {
    async fn choose(&self, _: &Platform, _: &PlacementRequest) -> gremlet_core::Result<Placement> {
        Ok(Placement::Worker(self.0))
    }
}

fn rand_bytes() -> [u8; 32] {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    bytes
}

fn uuid_v7() -> uuid::Uuid {
    uuid::Uuid::now_v7()
}
