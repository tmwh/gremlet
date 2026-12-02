#![allow(clippy::unwrap_used)]

use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpListener;

use super::*;

#[derive(Clone)]
struct Replies {
    device: Value,
    tokens: Arc<Mutex<VecDeque<(StatusCode, Value)>>>,
    posted: Arc<Mutex<Vec<HashMap<String, String>>>>,
}

async fn record(State(state): State<Replies>, body: Bytes) -> axum::Json<Value> {
    state.posted.lock().unwrap().push(form(&body));
    axum::Json(state.device)
}

async fn respond(State(state): State<Replies>, body: Bytes) -> Response {
    state.posted.lock().unwrap().push(form(&body));
    let (status, value) = state.tokens.lock().unwrap().pop_front().unwrap();
    (status, [(header::RETRY_AFTER, "1")], axum::Json(value)).into_response()
}

fn form(data: &[u8]) -> HashMap<String, String> {
    url::form_urlencoded::parse(data).into_owned().collect()
}

async fn server(
    verification: Option<&str>,
    responses: Vec<(StatusCode, Value)>,
) -> (OAuth, Replies, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = instance_origin(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let device = json!({
        "device_code": "a-fake-device-credential",
        "user_code": "ABCD-EFGH",
        "verification_uri": verification.map_or_else(|| url.join("/device").unwrap().to_string(), str::to_owned),
        "verification_uri_complete": "https://not-the-instance.example/device?code=ABCD-EFGH",
        "expires_in": 30,
        "interval": 1,
    });
    let replies = Replies {
        device,
        tokens: Arc::new(Mutex::new(responses.into())),
        posted: Arc::default(),
    };
    let app = Router::new()
        .route("/oauth/device_authorization", post(record))
        .route("/oauth/token", post(respond))
        .route("/oauth/revoke", post(respond))
        .with_state(replies.clone());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (OAuth::new(url).unwrap(), replies, task)
}

fn token(prefix: &str, org: OrganizationId, tag: &str) -> String {
    format!("{prefix}{}_{tag}", org.uuid().simple())
}

fn grant(org: OrganizationId) -> Value {
    json!({
        "access_token": token(ACCESS_PREFIX, org, "fake-new-access"),
        "refresh_token": token(REFRESH_PREFIX, org, "fake-new-refresh"),
        "token_type": "Bearer",
        "expires_in": 3600,
        "organization": { "id": org },
        "authorization_id": "test-authorization",
    })
}

#[test]
fn requests_only_read_and_issues_unless_the_person_names_scopes() {
    let cli = commands(Command::new("gremlet"));
    for (options, expected) in [
        (&[][..], DEFAULT_SCOPES),
        (
            &["--scope", "read", "--scope", "teams.manage"][..],
            "read teams.manage",
        ),
        (&["--scope", "read"][..], "read"),
    ] {
        let matches = cli
            .clone()
            .try_get_matches_from(
                ["gremlet", "login", "https://example.test"]
                    .into_iter()
                    .chain(options.iter().copied()),
            )
            .unwrap();
        assert_eq!(
            scopes(matches.subcommand_matches("login").unwrap()).unwrap(),
            expected
        );
    }
    let matches = cli
        .try_get_matches_from([
            "gremlet",
            "login",
            "https://example.test",
            "--scope",
            "read workers",
        ])
        .unwrap();
    assert!(scopes(matches.subcommand_matches("login").unwrap()).is_err());
}

#[tokio::test]
async fn us_27_2_device_polling_shows_only_the_user_code_and_accepts_approval() {
    let org = OrganizationId::new();
    let (oauth, replies, task) = server(
        None,
        vec![
            (
                StatusCode::BAD_REQUEST,
                json!({"error": "authorization_pending"}),
            ),
            (StatusCode::OK, grant(org)),
        ],
    )
    .await;
    let mut instructions = Vec::new();
    let granted = oauth
        .device_login(
            DEFAULT_SCOPES,
            true,
            &mut instructions,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(granted.organization.id, org);
    let instructions = String::from_utf8(instructions).unwrap();
    assert!(instructions.contains(oauth.origin.join("/device").unwrap().as_str()));
    assert!(instructions.contains("ABCD-EFGH"));
    assert!(!instructions.contains("a-fake-device-credential"));
    assert!(!instructions.contains("not-the-instance"));
    let posted = replies.posted.lock().unwrap();
    assert_eq!(posted[0]["scope"], "read issues");
    assert_eq!(posted[0]["client_id"], CLIENT);
    assert_eq!(posted[1]["grant_type"], DEVICE_GRANT);
    assert_eq!(posted.len(), 3);
    task.abort();
}

#[tokio::test]
async fn verification_must_stay_on_the_instance_and_leave_the_code_out_of_the_url() {
    for url in ["http://localhost:9/device", "https://other.example/device"] {
        let (oauth, replies, task) = server(Some(url), vec![]).await;
        let mut instructions = Vec::new();
        let Err(error) = oauth
            .device_login(
                DEFAULT_SCOPES,
                true,
                &mut instructions,
                &CancellationToken::new(),
            )
            .await
        else {
            panic!("an unsafe verification URL was accepted")
        };
        assert!(instructions.is_empty());
        assert_eq!(error.exit, 1);
        assert_eq!(replies.posted.lock().unwrap().len(), 1);
        task.abort();
    }
}

#[tokio::test]
async fn repeated_rate_limits_and_expired_codes_end_with_one_fresh_sign_in_instruction() {
    let errors = vec![(StatusCode::TOO_MANY_REQUESTS, json!({"error": "slow_down"})); 3];
    let stop = CancellationToken::new();
    let (oauth, replies, task) = server(None, errors.clone()).await;
    let mut progress = vec![];
    let Err(error) = oauth
        .device_login(DEFAULT_SCOPES, true, &mut progress, &stop)
        .await
    else {
        panic!("a fourth poll was attempted")
    };
    assert_eq!(error.exit, 3);
    assert!(error.detail.ends_with(RELOGIN));
    assert_eq!(replies.posted.lock().unwrap().len(), 4);
    task.abort();
    let (oauth, replies, task) = server(None, errors).await;
    let Err(error) = oauth.refresh("fake-refresh", &stop).await else {
        panic!("a fourth refresh was attempted")
    };
    assert_eq!(error.exit, 3);
    assert!(error.detail.ends_with(RELOGIN));
    assert_eq!(replies.posted.lock().unwrap().len(), 3);
    task.abort();
    for name in ["expired_token", "invalid_grant", "access_denied"] {
        let (oauth, replies, task) = server(
            None,
            vec![(
                StatusCode::BAD_REQUEST,
                json!({"error": name, "error_description": "must never be printed"}),
            )],
        )
        .await;
        let Err(error) = oauth
            .device_login(DEFAULT_SCOPES, true, &mut progress, &stop)
            .await
        else {
            panic!("a dead device code was accepted")
        };
        assert_eq!(error.exit, 3);
        assert_eq!(error.detail.matches(RELOGIN).count(), 1);
        assert!(!error.detail.contains("must never be printed"));
        assert_eq!(replies.posted.lock().unwrap().len(), 2);
        task.abort();
    }
}

struct TestKeychain(std::cell::RefCell<Zeroizing<Vec<u8>>>);

impl TestKeychain {
    fn from(sign_in: SignIn) -> Self {
        Self(std::cell::RefCell::new(Zeroizing::new(
            serde_json::to_vec(&sign_in).unwrap(),
        )))
    }
}

impl SecretStore for TestKeychain {
    fn get(&self, _: &Context) -> Result<Option<SignIn>, ClientError> {
        let bytes = self.0.borrow();
        Ok((!bytes.is_empty()).then(|| serde_json::from_slice(&bytes).unwrap()))
    }

    fn set(&self, _: &Context, value: &SignIn) -> Result<(), ClientError> {
        self.0
            .replace(Zeroizing::new(serde_json::to_vec(value).unwrap()));
        Ok(())
    }

    fn remove(&self, _: &Context) -> Result<(), ClientError> {
        self.0.replace(Zeroizing::new(Vec::new()));
        Ok(())
    }
}

fn saved_oauth(org: OrganizationId) -> TestKeychain {
    TestKeychain::from(SignIn::OAuth {
        access: Zeroizing::new(token(ACCESS_PREFIX, org, "fake-old-access")),
        refresh: Zeroizing::new(token(REFRESH_PREFIX, org, "fake-old-refresh")),
        expires_at: 0,
        authorization_id: "test-authorization".to_owned(),
    })
}

#[tokio::test]
async fn a_refresh_rotates_both_credentials_before_the_next_command_can_use_them() {
    let org = OrganizationId::new();
    let (oauth, replies, task) = server(None, vec![(StatusCode::OK, grant(org))]).await;
    let keys = saved_oauth(org);
    let context = oauth.context(org);
    let dir = TempDir::new().unwrap();
    store::set_context(dir.path(), &context).unwrap();
    let stop = CancellationToken::new();
    for _ in 0..2 {
        let credential = stored_credential(&keys, dir.path(), &context, &stop)
            .await
            .unwrap();
        assert!(credential.token.ends_with("fake-new-access"));
    }
    let SignIn::OAuth { refresh, .. } = keys.get(&context).unwrap().unwrap() else {
        panic!("OAuth")
    };
    assert!(refresh.ends_with("fake-new-refresh"));
    assert_eq!(replies.posted.lock().unwrap().len(), 1);
    let metadata = std::fs::read_to_string(dir.path().join("context.json")).unwrap();
    assert!(!metadata.contains("fake-"));
    task.abort();
}

#[tokio::test]
async fn logout_tries_to_revoke_oauth_before_removing_local_state_even_on_server_failure() {
    let stop = CancellationToken::new();
    let args = commands(Command::new("gremlet"))
        .try_get_matches_from(["gremlet", "logout"])
        .unwrap();
    let args = args.subcommand_matches("logout").unwrap();
    for status in [StatusCode::OK, StatusCode::SERVICE_UNAVAILABLE] {
        let org = OrganizationId::new();
        let (oauth, replies, task) = server(None, vec![(status, json!({}))]).await;
        let context = oauth.context(org);
        let dir = TempDir::new().unwrap();
        store::set_context(dir.path(), &context).unwrap();
        let keys = saved_oauth(org);
        let result = logout(&keys, dir.path(), args, &stop).await.unwrap();
        assert_eq!(result.contains("Could not confirm"), !status.is_success());
        assert!(keys.get(&context).unwrap().is_none());
        assert!(store::context(dir.path()).unwrap().is_none());
        assert_eq!(
            *replies.posted.lock().unwrap(),
            [HashMap::from([(
                "token".to_owned(),
                token(REFRESH_PREFIX, org, "fake-old-refresh")
            )])]
        );
        task.abort();
    }
}

#[tokio::test]
async fn concurrent_commands_wait_for_the_lock_and_can_both_use_an_existing_credential() {
    let org = OrganizationId::new();
    let context = Context {
        instance: "https://example.test/".to_owned(),
        organization: org,
    };
    let keys = TestKeychain::from(SignIn::Pat {
        token: Zeroizing::new(token(PAT_PREFIX, org, "fake-existing")),
    });
    let dir = TempDir::new().unwrap();
    let stop = CancellationToken::new();
    let held = store::lock(dir.path(), &stop).await.unwrap();
    let release = async {
        sleep(Duration::from_millis(75)).await;
        drop(held);
    };
    let (first, second, ()) = tokio::join!(
        stored_credential(&keys, dir.path(), &context, &stop),
        stored_credential(&keys, dir.path(), &context, &stop),
        release,
    );
    for credential in [first.unwrap(), second.unwrap()] {
        assert!(credential.token.ends_with("fake-existing"));
    }
}

#[tokio::test]
async fn a_definitively_refused_refresh_clears_the_key_without_retrying_it_on_later_commands() {
    let org = OrganizationId::new();
    let (oauth, replies, task) = server(
        None,
        vec![
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"error": "invalid_grant"}),
            ),
            (StatusCode::BAD_REQUEST, json!({"error": "invalid_grant"})),
        ],
    )
    .await;
    let context = oauth.context(org);
    let keys = saved_oauth(org);
    let dir = TempDir::new().unwrap();
    let stop = CancellationToken::new();
    let Err(error) = stored_credential(&keys, dir.path(), &context, &stop).await else {
        panic!("a transient failure was accepted as a grant")
    };
    assert_eq!(error.exit, 1);
    assert!(keys.get(&context).unwrap().is_some());

    for _ in 0..2 {
        let Err(error) = stored_credential(&keys, dir.path(), &context, &stop).await else {
            panic!("a refused credential was accepted")
        };
        assert_eq!(error.exit, 3);
        assert!(error.detail.ends_with(RELOGIN));
        assert!(keys.get(&context).unwrap().is_none());
    }
    assert_eq!(replies.posted.lock().unwrap().len(), 2);
    task.abort();
}

#[cfg(unix)]
#[test]
fn token_files_must_be_private_regular_files_and_match_the_selected_organization() {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("credential");
    let org = OrganizationId::new();
    let value = token(PAT_PREFIX, org, "fake-private-credential");
    writeln!(
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap(),
        "{value}"
    )
    .unwrap();
    let loaded = store::private_file(&path).unwrap();
    assert!(validate_token(&loaded, PAT_PREFIX, org).is_ok());
    assert!(validate_token(&loaded, PAT_PREFIX, OrganizationId::new()).is_err());
    let link = dir.path().join("link");
    symlink(&path, &link).unwrap();
    assert!(store::private_file(&link).is_err());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(store::private_file(&path).is_err());
    assert!(store::private_file(dir.path()).is_err());
}
