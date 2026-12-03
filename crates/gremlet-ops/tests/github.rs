//! The git broker against a fake GitHub (GIT-1, architecture section 14.2): a run attempt asks for
//! a credential for one repository of its project and gets a short-lived installation token
//! for that repository alone, with the permission its team's repository access gives, minted
//! once per attempt and refused to a stale attempt, another worker, another repository, and
//! another organization's installation. Test names carry the story and acceptance test of
//! docs/m1-specification.md section 4 whose platform side they check. The project reads no
//! repository rules, so every token the fake mints is a git credential.

#![allow(clippy::unwrap_used)]

use gremlet_core::id::RunId;
use gremlet_core::model::{RunBlockedReason, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::WorkerCredential;
use gremlet_ops::RunReport;
use gremlet_ops::runs::{AssignCommand, Command, GitCredentialAnswer, GitCredentialRequest};
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform};
use serde_json::{Value, json};

struct World {
    test: TestPlatform,
    org: TestOrganization,
    other: TestOrganization,
    worker: WorkerCredential,
    project: String,
    url: String,
}

async fn world() -> Option<World> {
    let test = TestPlatform::with_fake_github().await?;
    let org = test.organization("acme", "ACME").await;
    let other = test.organization("bravo", "BRV").await;
    test.github_fixtures(&org, Some(&other)).await;
    test.fake_github().create_repository("acme", "app");
    let url = test.fake_github().clone_url("acme", "app");
    let worker = test.online_worker(&org).await;
    let w = World {
        project: String::new(),
        url,
        test,
        org,
        other,
        worker,
    };
    let project = w
        .ok(
            "project.create",
            json!({ "name": "App", "key": "APP", "repository": {
                "provider": "github", "remote_url": w.url, "default_branch": "main" },
                "settings": { "repository_rules": "off" } }),
        )
        .await;
    w.ok(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    Some(World {
        project: project["id"].as_str().unwrap().to_owned(),
        ..w
    })
}

impl World {
    async fn ok(&self, name: &str, input: Value) -> Value {
        self.test
            .platform
            .call(self.org.principal.clone(), Via::Api, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn orchestrate(&self) {
        self.test
            .platform
            .orchestrate(
                self.org.id,
                &OneWorker(self.worker.worker_id),
                self.test.platform.runs(),
            )
            .await
            .unwrap();
    }

    /// A team with this repository access, an issue for it, and the run that starts on it.
    async fn run(&self, name: &str, access: &str) -> RunId {
        self.run_in(name, access, json!([])).await
    }

    /// A team with this access and these repository levels, an issue for it, and its run.
    async fn run_with(&self, name: &str, access: &str, repositories: Value) -> RunId {
        let team = self
            .ok(
                "team.create",
                json!({ "project_id": self.project, "name": name, "harness": "codex",
                    "repo_access": access, "repositories": repositories,
                    "lead": { "name": "Pip" } }),
            )
            .await;
        let issue = self
            .ok(
                "issue.create",
                json!({ "title": format!("Work for {name}"), "project_id": self.project,
                    "assignee_team_id": team["id"] }),
            )
            .await;
        self.orchestrate().await;
        let runs = self.ok("run.list", json!({ "issue": issue["id"] })).await;
        runs["items"][0]["id"].as_str().unwrap().parse().unwrap()
    }

    /// The same, for a team of these disciplines.
    async fn run_in(&self, name: &str, access: &str, disciplines: Value) -> RunId {
        let team = self
            .ok(
                "team.create",
                json!({ "project_id": self.project, "name": name, "harness": "codex",
                    "repo_access": access, "disciplines": disciplines, "lead": { "name": "Pip" } }),
            )
            .await;
        let issue = self
            .ok(
                "issue.create",
                json!({ "title": format!("Work for {name}"), "project_id": self.project,
                    "assignee_team_id": team["id"] }),
            )
            .await;
        self.orchestrate().await;
        let runs = self.ok("run.list", json!({ "issue": issue["id"] })).await;
        runs["items"][0]["id"].as_str().unwrap().parse().unwrap()
    }

    async fn ask(
        &self,
        worker: &WorkerCredential,
        run: RunId,
        attempt: u32,
        url: &str,
    ) -> GitCredentialAnswer {
        self.ask_with(worker, run, attempt, url, false).await
    }

    async fn ask_with(
        &self,
        worker: &WorkerCredential,
        run: RunId,
        attempt: u32,
        url: &str,
        read_only: bool,
    ) -> GitCredentialAnswer {
        self.test
            .platform
            .runs()
            .git_credential(
                worker,
                &GitCredentialRequest {
                    run_id: run.to_string(),
                    attempt,
                    url: url.to_owned(),
                    read_only,
                },
            )
            .await
            .unwrap()
    }

    /// The assignment the worker was sent for `run`.
    async fn assignment(&self, run: RunId) -> AssignCommand {
        self.test
            .platform
            .runs()
            .outbox(&self.worker)
            .await
            .unwrap()
            .into_iter()
            .find_map(|outgoing| match outgoing.command {
                Command::Assign(assign) if assign.run_id == run.to_string() => Some(*assign),
                _ => None,
            })
            .expect("the run's assignment")
    }

    async fn end(&self, run: RunId, attempt: u32) {
        self.test
            .platform
            .report_run(
                self.org.id,
                run,
                attempt,
                RunReport::Ended {
                    failure: None,
                    note: None,
                },
            )
            .await
            .unwrap();
    }

    async fn grants(&self, org: &TestOrganization) -> Vec<(i32, String)> {
        let mut tenant = self
            .test
            .database()
            .begin_tenant(org.id.uuid())
            .await
            .unwrap();
        let rows = sqlx::query_as(
            "SELECT attempt, permission FROM git_credential_grant ORDER BY created_at",
        )
        .fetch_all(tenant.connection())
        .await
        .unwrap();
        tenant.commit().await.unwrap();
        rows
    }
}

fn user_of(org: &TestOrganization) -> uuid::Uuid {
    match &org.principal {
        Principal::Member { user_id, .. } => user_id.uuid(),
        Principal::Team(_) => unreachable!("an organization's owner is a member"),
    }
}

/// The state in the link to GitHub that `org`'s owner gets from `github_installation.connect`.
async fn connect_state(test: &TestPlatform, org: &TestOrganization) -> String {
    let link = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "github_installation.connect",
            json!({}),
        )
        .await
        .unwrap();
    url::Url::parse(link["install_url"].as_str().unwrap())
        .unwrap()
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1
        .into_owned()
}

async fn accounts(test: &TestPlatform, org: &TestOrganization) -> Vec<String> {
    let listed = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "github_installation.list",
            json!({}),
        )
        .await
        .unwrap();
    listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["account_login"].as_str().unwrap().to_owned())
        .collect()
}

fn granted(answer: GitCredentialAnswer) -> (String, String) {
    match answer {
        GitCredentialAnswer::Granted {
            username, password, ..
        } => (username, password.expose().to_owned()),
        GitCredentialAnswer::Refused(reason) => panic!("refused: {reason}"),
    }
}

fn refused(answer: GitCredentialAnswer) -> String {
    match answer {
        GitCredentialAnswer::Refused(reason) => reason,
        GitCredentialAnswer::Granted { .. } => panic!("a credential was granted"),
    }
}

/// git with the token as its only credential, in a scratch home.
async fn git(dir: &std::path::Path, token: &str, args: &[&str]) -> std::process::Output {
    tokio::process::Command::new("git")
        .args([
            "-c",
            "credential.helper=",
            "-c",
            "credential.helper=!f() { echo username=x-access-token; echo \"password=$BROKER_TEST_TOKEN\"; }; f",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
        ])
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("BROKER_TEST_TOKEN", token)
        .output()
        .await
        .unwrap()
}

/// US-04.2: a token is minted for a run attempt once and handed out again to the same attempt,
/// for the run's repository alone with its team's write access; it clones and pushes. A stale
/// attempt, another worker, and a repository outside the project get none, and the attempt
/// that replaced the stale one gets its own token.
#[tokio::test(flavor = "multi_thread")]
async fn us_04_2_a_token_is_minted_per_attempt_and_refused_for_a_stale_one() {
    let Some(w) = world().await else {
        return;
    };
    let fake = w.test.fake_github();
    let run = w.run("Writers", "write").await;
    let (username, token) = granted(w.ask(&w.worker, run, 1, &w.url).await);
    assert_eq!(username, "x-access-token");
    let again = granted(w.ask(&w.worker, run, 1, &w.url).await).1;
    assert_eq!(again, token, "the same attempt gets the same token back");
    let minted = fake.minted();
    assert_eq!(minted.len(), 1, "one token per attempt");
    assert_eq!(minted[0].installation_id, 7);
    assert_eq!(minted[0].repositories, ["app"]);
    assert_eq!(minted[0].contents.as_deref(), Some("write"));
    assert_eq!(w.grants(&w.org).await, [(1, "write".to_owned())]);

    let scratch = tempfile::tempdir().unwrap();
    let cloned = git(scratch.path(), &token, &["clone", "--quiet", &w.url, "app"]).await;
    assert!(
        cloned.status.success(),
        "{}",
        String::from_utf8_lossy(&cloned.stderr)
    );
    let app = scratch.path().join("app");
    let committed = git(
        &app,
        &token,
        &["commit", "--quiet", "--allow-empty", "-m", "Hi"],
    )
    .await;
    assert!(committed.status.success());
    let pushed = git(
        &app,
        &token,
        &["push", "--quiet", "origin", "HEAD:refs/heads/work"],
    )
    .await;
    assert!(
        pushed.status.success(),
        "{}",
        String::from_utf8_lossy(&pushed.stderr)
    );

    let elsewhere = fake.clone_url("acme", "site");
    assert!(
        refused(w.ask(&w.worker, run, 1, &elsewhere).await)
            .contains("not a GitHub repository of this run's project")
    );
    assert!(
        refused(
            w.ask(&w.worker, run, 1, "https://github.com/acme/app.git")
                .await
        )
        .contains("not a repository on the instance's GitHub")
    );
    let stranger = w.test.online_worker(&w.org).await;
    assert!(refused(w.ask(&stranger, run, 1, &w.url).await).contains("not one of this worker's"));

    w.test
        .platform
        .report_run(
            w.org.id,
            run,
            1,
            RunReport::Refused {
                reason: RunBlockedReason::DiskPressure,
            },
        )
        .await
        .unwrap();
    w.orchestrate().await;
    let view = w.ok("run.get", json!({ "run_id": run })).await;
    assert_eq!(view["attempt"], 2, "{view}");
    let stale = refused(w.ask(&w.worker, run, 1, &w.url).await);
    assert!(
        stale.contains("ended") || stale.contains("replaced"),
        "{stale}"
    );
    let fresh = granted(w.ask(&w.worker, run, 2, &w.url).await).1;
    assert_ne!(fresh, token, "the new attempt gets its own token");
    assert_eq!(fake.minted().len(), 2);
    w.end(run, 2).await;
    assert!(refused(w.ask(&w.worker, run, 2, &w.url).await).contains("ended"));
    assert_eq!(
        w.grants(&w.org).await,
        [(1, "write".to_owned()), (2, "write".to_owned())]
    );
    w.test.drop().await;
}

/// GIT-1: a team that reads the project's repositories gets a token that reads and cannot
/// push, and a team without access gets none.
#[tokio::test(flavor = "multi_thread")]
async fn a_reading_team_cannot_push_and_a_team_without_access_gets_nothing() {
    let Some(w) = world().await else {
        return;
    };
    let fake = w.test.fake_github();
    let readers = w.run("Readers", "read").await;
    let message = refused(w.ask(&w.worker, readers, 1, &w.url).await);
    assert!(
        message.contains("may not push") && message.contains("read"),
        "a writing request is refused where the credential is minted: {message}"
    );
    assert!(fake.minted().is_empty());
    let token = granted(w.ask_with(&w.worker, readers, 1, &w.url, true).await).1;
    assert_eq!(fake.minted()[0].contents.as_deref(), Some("read"));
    let scratch = tempfile::tempdir().unwrap();
    let cloned = git(scratch.path(), &token, &["clone", "--quiet", &w.url, "app"]).await;
    assert!(
        cloned.status.success(),
        "{}",
        String::from_utf8_lossy(&cloned.stderr)
    );
    let app = scratch.path().join("app");
    git(
        &app,
        &token,
        &["commit", "--quiet", "--allow-empty", "-m", "Hi"],
    )
    .await;
    let pushed = git(
        &app,
        &token,
        &["push", "--quiet", "origin", "HEAD:refs/heads/work"],
    )
    .await;
    assert!(!pushed.status.success(), "a read token cannot push");
    assert!(fake.git_auth().iter().any(|outcome| outcome == "read only"));
    w.end(readers, 1).await;

    let outsiders = w.run("Outsiders", "none").await;
    let message = refused(w.ask(&w.worker, outsiders, 1, &w.url).await);
    assert!(message.contains("reaches no repository"), "{message}");
    assert_eq!(fake.minted().len(), 1);
    w.test.drop().await;
}

/// TEAM-20's broker: a run gets a push credential only where it may commit. A repository its team
/// writes everywhere but its own level holds at read gets a fetch credential and no push, and the
/// push is refused where the credential is minted, naming the level; a repository at none gets
/// nothing at all.
#[tokio::test(flavor = "multi_thread")]
async fn team_20_a_run_gets_a_push_credential_only_where_it_may_commit() {
    let Some(w) = world().await else {
        return;
    };
    let fake = w.test.fake_github();
    let repositories = w
        .ok(
            "project_repository.list",
            json!({ "project_id": w.project }),
        )
        .await;
    let app = repositories["items"]
        .as_array()
        .expect("repositories")
        .iter()
        .find(|repository| repository["remote_url"] == json!(w.url))
        .expect("the app repository")["id"]
        .as_str()
        .expect("an id")
        .to_owned();

    let reading = w
        .run_with(
            "Reading",
            "write",
            json!([{ "repository_id": app, "repo_access": "read" }]),
        )
        .await;
    let message = refused(w.ask(&w.worker, reading, 1, &w.url).await);
    assert!(
        message.contains("may not push") && message.contains("read"),
        "a push to the repository the run only reads is refused, naming its level: {message}"
    );
    assert!(fake.minted().is_empty(), "no push credential is minted");
    granted(w.ask_with(&w.worker, reading, 1, &w.url, true).await);
    assert_eq!(
        fake.minted()[0].contents.as_deref(),
        Some("read"),
        "the repository it only reads is still fetched"
    );

    let closing = w
        .run_with(
            "Closing",
            "write",
            json!([{ "repository_id": app, "repo_access": "none" }]),
        )
        .await;
    w.end(reading, 1).await;
    let message = refused(w.ask(&w.worker, closing, 1, &w.url).await);
    assert!(
        message.contains("reaches no repository") && message.contains("none"),
        "a repository at none is not reached at all: {message}"
    );
    let message = refused(w.ask_with(&w.worker, closing, 1, &w.url, true).await);
    assert!(
        message.contains("reaches no repository"),
        "not even a fetch is granted at none: {message}"
    );
    assert_eq!(fake.minted().len(), 1, "the read repository's fetch only");
    w.test.drop().await;
}

/// An organization's run gets no token through another organization's installation, and an
/// installation another organization connected cannot be claimed, even by a person who can
/// see it on GitHub; a link to connect one is used once.
#[tokio::test(flavor = "multi_thread")]
async fn another_organization_s_installation_is_neither_used_nor_claimed() {
    let Some(w) = world().await else {
        return;
    };
    let fake = w.test.fake_github();
    let theirs = fake.clone_url("bravo-gh", "app");
    w.ok(
        "project_repository.add",
        json!({ "project_id": w.project, "provider": "github", "remote_url": theirs,
            "default_branch": "main" }),
    )
    .await;
    let run = w.run("Writers", "write").await;
    assert!(
        refused(w.ask(&w.worker, run, 1, &theirs).await)
            .contains("has not connected the GitHub App on bravo-gh")
    );
    assert!(fake.minted().is_empty());

    let github = w.test.platform.github().unwrap();
    let link = w
        .test
        .platform
        .call(
            w.other.principal.clone(),
            Via::Api,
            "github_installation.connect",
            json!({}),
        )
        .await
        .unwrap();
    let state = url::Url::parse(link["install_url"].as_str().unwrap())
        .unwrap()
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1
        .into_owned();
    let started_by = Some(user_of(&w.other));
    fake.user_code("sees", "octo");
    let claimed = github
        .installed(&state, 7, "sees", started_by)
        .await
        .unwrap_err();
    assert_eq!(claimed.code, gremlet_core::ErrorCode::Conflict, "{claimed}");
    fake.user_code("again", "octo");
    let reused = github
        .installed(&state, 7, "again", started_by)
        .await
        .unwrap_err();
    assert_eq!(reused.code, gremlet_core::ErrorCode::Forbidden, "{reused}");
    let listed = w
        .test
        .platform
        .call(
            w.other.principal.clone(),
            Via::Api,
            "github_installation.list",
            json!({}),
        )
        .await
        .unwrap();
    let accounts: Vec<&str> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["account_login"].as_str().unwrap())
        .collect();
    assert_eq!(accounts, ["bravo-gh"]);
    w.test.drop().await;
}

/// No minted token is in any row of the database: not a grant, an audit event, a change, or an
/// event.
#[tokio::test(flavor = "multi_thread")]
async fn no_token_is_stored() {
    let Some(w) = world().await else {
        return;
    };
    let run = w.run("Writers", "write").await;
    let token = granted(w.ask(&w.worker, run, 1, &w.url).await).1;
    w.end(run, 1).await;
    let pool = w.test.database().pool();
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT tablename::text FROM pg_tables WHERE schemaname = 'public'")
            .fetch_all(pool)
            .await
            .unwrap();
    for table in tables {
        let found: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM {table} t WHERE t::text LIKE '%' || $1 || '%')"
        )))
        .bind(&token)
        .fetch_one(pool)
        .await
        .unwrap();
        assert!(!found, "{table} holds the token");
    }
    w.test.drop().await;
}

/// WP-19, platform side (section 20.8): a team without a checkout is sent no checkout and the
/// list of the repositories it may read, its project's repositories under its access and nothing
/// of another project; a team without access is sent none, and a team with a checkout reads
/// through its checkout instead. The worker's fetch for the repository tools asks for a
/// credential that may only fetch and gets a read token even for a team that may write, and a
/// repository outside the project gets none.
#[tokio::test(flavor = "multi_thread")]
async fn wp_19_a_team_without_a_checkout_is_sent_only_its_project_s_repositories_to_read() {
    let Some(w) = world().await else {
        return;
    };
    let fake = w.test.fake_github();
    fake.create_repository("acme", "secret");
    let secret = fake.clone_url("acme", "secret");
    w.ok(
        "project.create",
        json!({ "name": "Secret", "key": "SEC", "repository": {
            "provider": "github", "remote_url": secret, "default_branch": "main" } }),
    )
    .await;

    let managers = w.run_in("Managers", "write", json!(["management"])).await;
    let sent = w.assignment(managers).await;
    assert!(sent.workspace.repositories.is_empty(), "no checkout");
    let readable: Vec<(&str, &str, &str, bool)> = sent
        .readable_repositories
        .iter()
        .map(|r| {
            (
                r.name.as_str(),
                r.url.as_str(),
                r.base_ref.as_str(),
                r.brokered,
            )
        })
        .collect();
    assert_eq!(readable, [("acme/app", w.url.as_str(), "main", true)]);

    granted(w.ask_with(&w.worker, managers, 1, &w.url, true).await);
    assert_eq!(
        fake.minted().last().unwrap().contents.as_deref(),
        Some("read")
    );
    assert!(
        refused(w.ask_with(&w.worker, managers, 1, &secret, true).await)
            .contains("is not a GitHub repository of this run's project")
    );
    assert_eq!(w.grants(&w.org).await, [(1, "read".to_owned())]);
    w.end(managers, 1).await;

    let outsiders = w.run_in("Watchers", "none", json!(["management"])).await;
    assert!(
        w.assignment(outsiders)
            .await
            .readable_repositories
            .is_empty()
    );
    w.end(outsiders, 1).await;

    let builders = w.run_in("Builders", "write", json!(["engineering"])).await;
    let sent = w.assignment(builders).await;
    assert!(sent.readable_repositories.is_empty());
    assert_eq!(sent.workspace.repositories.len(), 1, "a checkout instead");
    w.test.drop().await;
}

/// An installation nobody connected yet goes to the organization whose owner started the flow
/// only when that browser comes back signed in as them and their GitHub authorization shows
/// them as the account or one of its owners. Another organization's owner who can see one of
/// its repositories cannot claim it first, and neither can a link carrying their state that
/// someone else follows.
#[tokio::test(flavor = "multi_thread")]
async fn only_an_owner_of_the_account_in_the_browser_that_started_it_connects_an_installation() {
    use gremlet_core::ErrorCode;
    use gremlet_integrations::testing::FakeInstallation;

    let Some(w) = world().await else {
        return;
    };
    let fake = w.test.fake_github();
    let github = w.test.platform.github().unwrap();
    for (id, account, account_type, users) in [
        (70, "charlie-gh", "Organization", vec!["octo", "carol"]),
        (71, "Dana", "User", vec!["octo", "dana"]),
    ] {
        fake.add_installation(FakeInstallation {
            id,
            account: account.to_owned(),
            account_type: account_type.to_owned(),
            repositories: vec!["app".to_owned()],
            users: users.into_iter().map(str::to_owned).collect(),
            suspended: false,
        });
    }
    fake.add_org_admin("charlie-gh", "carol");
    let (ours, theirs) = (Some(user_of(&w.org)), Some(user_of(&w.other)));

    let state = connect_state(&w.test, &w.other).await;
    fake.user_code("collaborator", "octo");
    let first = github
        .installed(&state, 70, "collaborator", theirs)
        .await
        .unwrap_err();
    assert_eq!(first.code, ErrorCode::Forbidden, "{first}");
    assert!(first.message.contains("owner of the charlie-gh"), "{first}");

    for browser in [ours, None] {
        let state = connect_state(&w.test, &w.other).await;
        fake.user_code("handed", "carol");
        let handed = github
            .installed(&state, 70, "handed", browser)
            .await
            .unwrap_err();
        assert_eq!(handed.code, ErrorCode::Forbidden, "{handed}");
        assert!(
            handed.message.contains("browser you started it from"),
            "{handed}"
        );
    }

    let state = connect_state(&w.test, &w.other).await;
    fake.user_code("not-dana", "octo");
    let user_account = github
        .installed(&state, 71, "not-dana", theirs)
        .await
        .unwrap_err();
    assert_eq!(user_account.code, ErrorCode::Forbidden, "{user_account}");
    assert_eq!(accounts(&w.test, &w.other).await, ["bravo-gh"]);

    let state = connect_state(&w.test, &w.org).await;
    fake.user_code("owner", "carol");
    github
        .installed(&state, 70, "owner", ours)
        .await
        .expect("the account's owner connects it from the browser that started the flow");
    let state = connect_state(&w.test, &w.other).await;
    fake.user_code("dana", "dana");
    github
        .installed(&state, 71, "dana", theirs)
        .await
        .expect("a person's own account is theirs to connect, whatever the case of its login");
    let mut acme = accounts(&w.test, &w.org).await;
    acme.sort();
    assert_eq!(acme, ["acme", "charlie-gh"]);
    let mut bravo = accounts(&w.test, &w.other).await;
    bravo.sort();
    assert_eq!(bravo, ["Dana", "bravo-gh"]);
    w.test.drop().await;
}

/// When GitHub refuses to say who owns an organization, the installation is not connected.
/// Only a refusal for the App's missing members permission names that permission; a rate limit
/// does not. An installation on an account that is neither a person nor an organization, such as
/// an enterprise or one GitHub names no type for, is refused even to an account of the same name.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_membership_check_names_the_permission_only_when_it_is_missing() {
    use gremlet_core::ErrorCode;

    let Some(w) = world().await else {
        return;
    };
    let fake = w.test.fake_github();
    let github = w.test.platform.github().unwrap();
    w.test
        .unclaimed_installation(72, "golf-gh", "Organization", &["carol"], "carol");
    w.test
        .unclaimed_installation(73, "hotel-ent", "Enterprise", &["hotel-ent"], "hotel-ent");
    w.test
        .unclaimed_installation(74, "india", "", &["india"], "india");
    let ours = Some(user_of(&w.org));

    fake.refuse_memberships(Some("Resource not accessible by integration"));
    let state = connect_state(&w.test, &w.org).await;
    fake.user_code("missing", "carol");
    let missing = github
        .installed(&state, 72, "missing", ours)
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::Forbidden, "{missing}");
    assert!(
        missing
            .message
            .contains("Organization permissions → Members to Read-only"),
        "{missing}"
    );

    fake.refuse_memberships(Some("API rate limit exceeded for user ID 1."));
    let state = connect_state(&w.test, &w.org).await;
    fake.user_code("limited", "carol");
    let limited = github
        .installed(&state, 72, "limited", ours)
        .await
        .unwrap_err();
    assert!(limited.message.contains("rate limit"), "{limited}");
    assert!(!limited.message.contains("Members"), "{limited}");

    fake.refuse_memberships(None);
    let state = connect_state(&w.test, &w.org).await;
    fake.user_code("enterprise", "hotel-ent");
    let enterprise = github
        .installed(&state, 73, "enterprise", ours)
        .await
        .unwrap_err();
    assert_eq!(enterprise.code, ErrorCode::Forbidden, "{enterprise}");
    let state = connect_state(&w.test, &w.org).await;
    fake.user_code("untyped", "india");
    let untyped = github
        .installed(&state, 74, "untyped", ours)
        .await
        .unwrap_err();
    assert_eq!(
        untyped.code,
        ErrorCode::Forbidden,
        "an account GitHub names no type for is not taken for a person's: {untyped}"
    );
    assert_eq!(accounts(&w.test, &w.org).await, ["acme"]);

    let state = connect_state(&w.test, &w.org).await;
    fake.user_code("answered", "carol");
    github
        .installed(&state, 72, "answered", ours)
        .await
        .expect("once GitHub answers, the owner connects it");
    w.test.drop().await;
}
