//! The GitHub client against the fake GitHub.

use gremlet_integrations::github::{AppKey, ContentsPermission, GitHub, GitHubError, Secret};
use gremlet_integrations::pulls::Conditional;
use gremlet_integrations::testing::{FakeGitHub, FakeInstallation, Seed};

fn installation(id: i64, account: &str, user: &str) -> FakeInstallation {
    FakeInstallation {
        id,
        account: account.into(),
        account_type: "Organization".into(),
        repositories: vec!["app".into(), "site".into()],
        users: vec![user.into()],
        suspended: false,
    }
}

#[tokio::test]
async fn the_manifest_conversion_returns_the_app_and_its_key_once() {
    let fake = FakeGitHub::start().await;
    fake.manifest_code("code123");
    let github = GitHub::new(fake.urls()).expect("a client");
    let app = github.convert_manifest("code123").await.expect("converted");
    assert_eq!(app.app_id, fake.app_id());
    assert_eq!(app.pem.expose(), fake.private_key());
    assert_eq!(format!("{:?}", app.pem), "Secret(..)");
    assert!(!format!("{app:?}").contains(&fake.client_secret()));
    let again = github
        .convert_manifest("code123")
        .await
        .expect_err("used once");
    assert!(
        matches!(again, GitHubError::Status { status: 404, .. }),
        "{again}"
    );
    AppKey::from_pem(app.app_id, app.pem.expose()).expect("GitHub's key reads");
}

#[tokio::test]
async fn an_installation_token_is_minted_for_the_named_repository_with_the_app_s_own_token() {
    let fake = FakeGitHub::start().await;
    fake.add_installation(installation(7, "acme", "octo"));
    let github = GitHub::new(fake.urls()).expect("a client");
    let app = AppKey::from_pem(fake.app_id(), &fake.private_key()).expect("a key");
    let found = github
        .installation(&app, 7)
        .await
        .expect("the installation");
    assert_eq!(found.account_login, "acme");
    let token = github
        .installation_token(&app, 7, &["app"], Some(ContentsPermission::Read))
        .await
        .expect("a token");
    let minted = fake.minted();
    assert_eq!(minted.len(), 1);
    assert_eq!(minted[0].repositories, vec!["app".to_owned()]);
    assert_eq!(minted[0].contents.as_deref(), Some("read"));
    assert_eq!(minted[0].token, token.token.expose());
    let refused = github
        .installation_token(&app, 7, &["elsewhere"], Some(ContentsPermission::Write))
        .await
        .expect_err("not installed there");
    assert!(
        matches!(refused, GitHubError::Status { status: 422, .. }),
        "{refused}"
    );

    let other = FakeGitHub::start().await;
    let stranger = AppKey::from_pem(fake.app_id(), &other.private_key()).expect("a key");
    let refused = github
        .installation(&stranger, 7)
        .await
        .expect_err("signed by another key");
    assert!(
        matches!(refused, GitHubError::Status { status: 401, .. }),
        "{refused}"
    );
    assert_eq!(fake.refused_jwts(), 1);

    let listed = github
        .installation_repositories(&app, 7)
        .await
        .expect("its repositories");
    let names: Vec<&str> = listed.iter().map(|r| r.full_name.as_str()).collect();
    assert_eq!(names, ["acme/app", "acme/site"]);
}

#[tokio::test]
async fn a_person_s_code_lists_only_the_installations_they_can_see() {
    let fake = FakeGitHub::start().await;
    fake.add_installation(installation(7, "acme", "octo"));
    fake.add_installation(installation(8, "other", "someone-else"));
    fake.user_code("usercode", "octo");
    let github = GitHub::new(fake.urls()).expect("a client");
    let secret = Secret::new(fake.client_secret());
    let user = github
        .user_token("Iv1.fakeclient", &secret, "usercode")
        .await
        .expect("a user token");
    assert_eq!(
        github.user_installation_ids(&user).await.expect("listed"),
        vec![7]
    );
    let reused = github
        .user_token("Iv1.fakeclient", &secret, "usercode")
        .await
        .expect_err("a code is used once");
    assert!(
        reused.to_string().contains("bad_verification_code"),
        "{reused}"
    );
}

/// A seed, as gremlet-fake-github reads it from a file, creates a repository with a branch
/// holding a change, and an open pull request from it with its draft and mergeable state,
/// labels, reviewers, checks with a job's log, and a review's decision, all served through the
/// API the platform calls.
#[tokio::test]
async fn a_seed_creates_repositories_branches_and_pull_requests_with_checks_and_reviews() {
    let fake = FakeGitHub::start().await;
    fake.add_installation(installation(7, "acme", "octo"));
    let seed: Seed = serde_json::from_value(serde_json::json!({
        "repositories": [{
            "owner": "acme",
            "name": "app",
            "branches": [{ "name": "fix-login", "files": { "src/login.ts": "export const next = '/';\n" } }],
            "pulls": [{
                "head": "fix-login",
                "title": "Fix the login redirect",
                "body": "Sends people back where they were.",
                "draft": true,
                "mergeable_state": "blocked",
                "labels": ["bug"],
                "reviewers": ["octo"],
                "checks": [
                    { "name": "build", "status": "completed", "conclusion": "failure", "job_id": 41,
                      "log": "error: the redirect is wrong" },
                    { "name": "lint", "status": "in_progress", "job_id": 42 }
                ],
                "reviews": [{ "author": "octo", "state": "changes_requested", "body": "Keep the query." }]
            }]
        }]
    }))
    .expect("a seed");
    let opened = fake.seed(&seed);
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].repository, "acme/app");

    let github = GitHub::new(fake.urls()).expect("a client");
    let app = AppKey::from_pem(fake.app_id(), &fake.private_key()).expect("a key");
    let token = github
        .installation_token(&app, 7, &["app"], Some(ContentsPermission::Read))
        .await
        .expect("a token")
        .token;
    let number = opened[0].number;
    let Conditional::Fresh { value: pull, .. } = github
        .pull(&token, "acme/app", number, None)
        .await
        .expect("the pull request")
    else {
        panic!("a fresh answer");
    };
    assert_eq!(pull.title, "Fix the login redirect");
    assert_eq!(pull.body, "Sends people back where they were.");
    assert!(pull.draft);
    assert_eq!(pull.mergeable_state, "blocked");
    assert_eq!(pull.labels, ["bug"]);
    assert_eq!(pull.requested_reviewers, ["octo"]);
    assert_eq!(pull.head_ref, "fix-login");
    assert_eq!(pull.head_sha, opened[0].head_sha);
    let remote = fake.clone_url("acme", "app").replacen(
        "http://",
        &format!("http://x-access-token:{}@", token.expose()),
        1,
    );
    let listing = tokio::task::spawn_blocking(move || {
        std::process::Command::new("git")
            .args(["ls-remote", &remote, "refs/heads/fix-login"])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .expect("git runs")
    })
    .await
    .expect("git ends");
    assert_eq!(
        String::from_utf8_lossy(&listing.stdout)
            .split_whitespace()
            .next(),
        Some(pull.head_sha.as_str()),
        "the pull request's head is the seeded branch's commit"
    );

    let Conditional::Fresh { value: checks, .. } = github
        .check_runs(&token, "acme/app", &pull.head_sha, None)
        .await
        .expect("the checks")
    else {
        panic!("a fresh answer");
    };
    let build = checks
        .iter()
        .find(|check| check.name == "build")
        .expect("build");
    assert_eq!(build.conclusion.as_deref(), Some("failure"));
    assert_eq!(build.job_id, Some(41));
    assert!(
        checks
            .iter()
            .any(|check| check.name == "lint" && check.status == "in_progress")
    );
    let log = github
        .job_log(&token, "acme/app", 41)
        .await
        .expect("the job's log");
    assert!(log.contains("the redirect is wrong"), "{log}");

    let comments = github
        .pull_comments(&token, "acme/app", number)
        .await
        .expect("the comments");
    let review = comments
        .iter()
        .find(|comment| comment.kind == "review")
        .expect("the review");
    assert_eq!(review.author, "octo");
    assert_eq!(review.review_state.as_deref(), Some("changes_requested"));
    assert_eq!(review.body, "Keep the query.");
}
