//! The GitHub client against the fake GitHub.

use gremlet_integrations::github::{AppKey, ContentsPermission, GitHub, GitHubError, Secret};
use gremlet_integrations::testing::{FakeGitHub, FakeInstallation};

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
