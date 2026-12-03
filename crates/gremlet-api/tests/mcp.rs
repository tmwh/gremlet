//! The remote MCP server and the authorization server in front of it, over HTTP (architecture
//! section 9.4, ADR-0041): metadata, dynamic registration and Client ID Metadata Documents,
//! authorization with PKCE and a person's consent, the code's one exchange, and /mcp serving the
//! tools a member's token may call.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use gremlet_ops::Platform;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const HOST: &str = "gremlet.test";
const BASE: &str = "http://gremlet.test";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const REDIRECT: &str = "http://127.0.0.1:9999/callback";

struct Client {
    app: Router,
    address: &'static str,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Client {
    fn new(platform: std::sync::Arc<Platform>, address: &'static str) -> Self {
        Self {
            app: gremlet_api::router(platform),
            address,
        }
    }

    async fn send(&self, request: axum::http::request::Builder, body: Body) -> Answer {
        let request = request
            .header(header::HOST, HOST)
            .header("x-forwarded-for", self.address)
            .body(body)
            .expect("request");
        let response = self.app.clone().oneshot(request).await.expect("response");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let data = text
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .find(|line| !line.is_empty());
        let body = match data {
            Some(data) => serde_json::from_str(data).unwrap_or(Value::String(text.clone())),
            None if text.is_empty() => Value::Null,
            None => serde_json::from_str(&text).unwrap_or(Value::String(text)),
        };
        Answer {
            status,
            headers,
            body,
        }
    }

    async fn get(&self, uri: &str) -> Answer {
        self.send(Request::builder().uri(uri), Body::empty()).await
    }

    /// Where a redirect sends the person.
    async fn location(&self, uri: &str) -> String {
        let answer = self.get(uri).await;
        assert!(answer.status.is_redirection(), "{uri}: {}", answer.status);
        answer.headers[header::LOCATION]
            .to_str()
            .expect("a location")
            .to_owned()
    }

    async fn session(
        &self,
        method: Method,
        uri: &str,
        org: &TestOrganization,
        body: Option<Value>,
    ) -> Answer {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", org.token))
            .header("Gremlet-Organization", org.id.to_string())
            .header(header::CONTENT_TYPE, "application/json");
        self.send(
            request,
            body.map_or_else(Body::empty, |body| Body::from(body.to_string())),
        )
        .await
    }

    async fn form(&self, uri: &str, fields: &[(&str, &str)]) -> Answer {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let request = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        self.send(request, Body::from(body)).await
    }

    async fn register(&self, body: Value) -> Answer {
        let request = Request::builder()
            .method(Method::POST)
            .uri("/oauth/register")
            .header(header::CONTENT_TYPE, "application/json");
        self.send(request, Body::from(body.to_string())).await
    }

    /// One JSON-RPC request to /mcp with this bearer token, if any.
    async fn mcp(&self, token: Option<&str>, method: &str, params: Value) -> Answer {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-06-18");
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        self.send(request, Body::from(body.to_string())).await
    }

    /// The query parameters of an address.
    fn query(location: &str) -> std::collections::HashMap<String, String> {
        url::Url::parse(location)
            .expect("an absolute address")
            .query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect()
    }

    /// Registers a client that returns to [REDIRECT] and returns its id.
    async fn registered_client(&self) -> String {
        let registered = self
            .register(json!({ "client_name": "Test client", "redirect_uris": [REDIRECT] }))
            .await;
        assert_eq!(
            registered.status,
            StatusCode::CREATED,
            "{}",
            registered.body
        );
        registered.body["client_id"]
            .as_str()
            .expect("a client id")
            .to_owned()
    }

    /// Starts an authorization and returns the id of the request the consent page shows.
    async fn authorize(&self, client_id: &str, scope: &str) -> String {
        let location = self
            .location(&authorize_uri(client_id, REDIRECT, scope, Some(CHALLENGE)))
            .await;
        assert!(
            location.starts_with(&format!("{BASE}/oauth/consent?request=oar_")),
            "{location}"
        );
        Self::query(&location)["request"].clone()
    }

    async fn exchange(&self, client_id: &str, code: &str, verifier: &str) -> Answer {
        self.form(
            "/oauth/token",
            &[
                ("grant_type", "authorization_code"),
                ("client_id", client_id),
                ("code", code),
                ("code_verifier", verifier),
                ("redirect_uri", REDIRECT),
                ("resource", &format!("{BASE}/mcp")),
            ],
        )
        .await
    }
}

fn authorize_uri(client_id: &str, redirect: &str, scope: &str, challenge: Option<&str>) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("scope", scope)
        .append_pair("state", "xyz")
        .append_pair("resource", &format!("{BASE}/mcp"));
    if let Some(challenge) = challenge {
        query
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
    }
    format!("/oauth/authorize?{}", query.finish())
}

fn tool_names(answer: &Answer) -> Vec<String> {
    answer.body["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("a tool list: {}", answer.body))
        .iter()
        .map(|tool| tool["name"].as_str().expect("a name").to_owned())
        .collect()
}

#[tokio::test]
async fn an_mcp_client_signs_in_with_consent_and_calls_only_what_it_was_granted() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.60");

    let refused = client.mcp(None, "tools/list", json!({})).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    let challenge = refused.headers[header::WWW_AUTHENTICATE]
        .to_str()
        .expect("a challenge");
    assert!(
        challenge.contains(&format!(
            "resource_metadata=\"{BASE}/.well-known/oauth-protected-resource/mcp\""
        )),
        "{challenge}"
    );
    let resource = client
        .get("/.well-known/oauth-protected-resource/mcp")
        .await;
    assert_eq!(resource.body["resource"], format!("{BASE}/mcp"));
    assert_eq!(resource.body["authorization_servers"][0], BASE);
    let server = client.get("/.well-known/oauth-authorization-server").await;
    assert_eq!(server.body["issuer"], BASE);
    assert_eq!(
        server.body["authorization_endpoint"],
        format!("{BASE}/oauth/authorize")
    );
    assert_eq!(server.body["client_id_metadata_document_supported"], true);

    let client_id = client.registered_client().await;
    let request = client.authorize(&client_id, "read issues").await;
    let shown = client
        .session(
            Method::GET,
            &format!("/v1/oauth-requests/{request}"),
            &alpha,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert_eq!(shown.body["client"]["name"], "Test client");
    assert_eq!(shown.body["client"]["kind"], "registered");
    assert_eq!(shown.body["client"]["host"], "127.0.0.1");
    assert_eq!(shown.body["redirect_uri"], REDIRECT);
    let requested: Vec<&str> = shown.body["scopes"]
        .as_array()
        .expect("scopes")
        .iter()
        .filter(|scope| scope["requested"] == true)
        .map(|scope| scope["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(requested, ["read", "issues"]);

    let unasked = client
        .session(
            Method::POST,
            "/v1/oauth-requests/approve",
            &alpha,
            Some(json!({ "id": request, "organization_id": org, "scopes": ["read", "workers"] })),
        )
        .await;
    assert_eq!(
        unasked.status,
        StatusCode::BAD_REQUEST,
        "the owner holds workers, but the client did not ask for it: {}",
        unasked.body
    );
    let approved = client
        .session(
            Method::POST,
            "/v1/oauth-requests/approve",
            &alpha,
            Some(json!({ "id": request, "organization_id": org, "scopes": ["read"] })),
        )
        .await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.body);
    let back = approved.body["redirect_to"].as_str().expect("redirect_to");
    assert!(back.starts_with(REDIRECT), "{back}");
    let back = Client::query(back);
    assert_eq!(back["state"], "xyz");
    assert_eq!(back["iss"], BASE);
    let code = back["code"].clone();
    assert!(code.starts_with("gremlet_oac_"));

    let wrong = client.exchange(&client_id, &code, &"x".repeat(43)).await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    assert_eq!(wrong.body["error"], "invalid_grant", "{}", wrong.body);
    let granted = client.exchange(&client_id, &code, VERIFIER).await;
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.body);
    assert_eq!(granted.body["scope"], "read");
    let access = granted.body["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned();

    let initialized = client
        .mcp(
            Some(&access),
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": { "name": "test", "version": "1" } }),
        )
        .await;
    assert_eq!(initialized.status, StatusCode::OK, "{}", initialized.body);
    assert_eq!(initialized.body["result"]["serverInfo"]["name"], "gremlet");
    let listed = client.mcp(Some(&access), "tools/list", json!({})).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let names = tool_names(&listed);
    assert!(names.contains(&"issue_list".to_owned()), "{names:?}");
    assert!(
        !names.contains(&"issue_create".to_owned()),
        "a read token sees no writing tool: {names:?}"
    );
    assert!(
        !names.iter().any(|name| name.starts_with("api_token_")),
        "no operation only a member's session calls is a tool: {names:?}"
    );
    let called = client
        .mcp(
            Some(&access),
            "tools/call",
            json!({ "name": "issue_list", "arguments": {} }),
        )
        .await;
    assert_eq!(called.body["result"]["isError"], false, "{}", called.body);
    let write = client
        .mcp(
            Some(&access),
            "tools/call",
            json!({ "name": "issue_create", "arguments": { "title": "x" } }),
        )
        .await;
    assert_eq!(write.body["result"]["isError"], true, "{}", write.body);
    let rest = client
        .send(
            Request::builder()
                .uri("/v1/session")
                .header(header::AUTHORIZATION, format!("Bearer {access}")),
            Body::empty(),
        )
        .await;
    assert_eq!(
        rest.status,
        StatusCode::UNAUTHORIZED,
        "a token for MCP is not one for the REST API"
    );

    let other_client = client.registered_client().await;
    for (replay, by) in [
        (
            client.exchange(&client_id, &code, &"y".repeat(43)).await,
            "another verifier",
        ),
        (
            client.exchange(&other_client, &code, VERIFIER).await,
            "another client",
        ),
    ] {
        assert_eq!(
            replay.body["error"], "invalid_grant",
            "{by}: {}",
            replay.body
        );
        let alive = client.mcp(Some(&access), "tools/list", json!({})).await;
        assert_eq!(
            alive.status,
            StatusCode::OK,
            "a code presented again with {by} leaves the sign-in alive"
        );
    }
    let again = client.exchange(&client_id, &code, VERIFIER).await;
    assert_eq!(again.body["error"], "invalid_grant", "{}", again.body);
    let ended = client.mcp(Some(&access), "tools/list", json!({})).await;
    assert_eq!(
        ended.status,
        StatusCode::UNAUTHORIZED,
        "a code exchanged twice ends the sign-in it started"
    );
    test.drop().await;
}

#[tokio::test]
async fn a_personal_access_token_reaches_mcp_only_with_the_mcp_audience() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let client = Client::new(test.platform.clone(), "198.51.100.61");
    let mut tokens = Vec::new();
    for audience in ["api", "mcp"] {
        let created = client
            .session(
                Method::POST,
                "/v1/api-tokens",
                &alpha,
                Some(json!({ "name": audience, "audiences": [audience], "scopes": ["read", "issues"] })),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
        tokens.push(created.body["token"].as_str().expect("a token").to_owned());
    }
    let refused = client.mcp(Some(&tokens[0]), "tools/list", json!({})).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert!(
        refused.headers[header::WWW_AUTHENTICATE]
            .to_str()
            .expect("a challenge")
            .contains("error=\"invalid_token\"")
    );
    let session = client
        .mcp(Some(&alpha.token), "tools/list", json!({}))
        .await;
    assert_eq!(
        session.status,
        StatusCode::UNAUTHORIZED,
        "a web or CLI session is not a credential for MCP clients"
    );
    let listed = client.mcp(Some(&tokens[1]), "tools/list", json!({})).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert!(tool_names(&listed).contains(&"issue_create".to_owned()));
    test.drop().await;
}

#[tokio::test]
async fn an_authorization_it_cannot_trust_never_sends_the_person_to_the_client() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let client = Client::new(test.platform.clone(), "198.51.100.62");

    let unknown = client
        .location(&authorize_uri(
            "mcp_nobody",
            REDIRECT,
            "read",
            Some(CHALLENGE),
        ))
        .await;
    assert!(
        unknown.starts_with(&format!("{BASE}/oauth/consent?error=unknown_client")),
        "{unknown}"
    );
    let client_id = client.registered_client().await;
    let elsewhere = client
        .location(&authorize_uri(
            &client_id,
            "https://attacker.example/cb",
            "read",
            Some(CHALLENGE),
        ))
        .await;
    assert!(
        elsewhere.starts_with(&format!("{BASE}/oauth/consent?error=redirect_mismatch")),
        "{elsewhere}"
    );
    assert_eq!(
        Client::query(&elsewhere)["redirect_host"],
        "attacker.example"
    );

    let no_pkce = client
        .location(&authorize_uri(&client_id, REDIRECT, "read", None))
        .await;
    assert!(no_pkce.starts_with(REDIRECT), "{no_pkce}");
    let no_pkce = Client::query(&no_pkce);
    assert_eq!(no_pkce["error"], "invalid_request");
    assert_eq!(no_pkce["state"], "xyz");
    assert_eq!(no_pkce["iss"], BASE);
    let bad_scope = Client::query(
        &client
            .location(&authorize_uri(
                &client_id,
                REDIRECT,
                "read secrets.manage",
                Some(CHALLENGE),
            ))
            .await,
    );
    assert_eq!(bad_scope["error"], "invalid_scope");

    let request = client.authorize(&client_id, "read").await;
    let denied = client
        .session(
            Method::POST,
            "/v1/oauth-requests/deny",
            &alpha,
            Some(json!({ "id": request })),
        )
        .await;
    assert_eq!(denied.status, StatusCode::OK, "{}", denied.body);
    let back = Client::query(denied.body["redirect_to"].as_str().expect("redirect_to"));
    assert_eq!(back["error"], "access_denied");
    assert_eq!(back["state"], "xyz");
    let gone = client
        .session(
            Method::GET,
            &format!("/v1/oauth-requests/{request}"),
            &alpha,
            None,
        )
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);

    for (body, error) in [
        (
            json!({ "redirect_uris": ["http://client.example/cb"] }),
            "invalid_redirect_uri",
        ),
        (
            json!({ "redirect_uris": [REDIRECT], "token_endpoint_auth_method": "client_secret_basic" }),
            "invalid_client_metadata",
        ),
    ] {
        let refused = client.register(body).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
        assert_eq!(refused.body["error"], error, "{}", refused.body);
    }
    test.drop().await;
}

#[tokio::test]
async fn a_client_named_by_its_metadata_document_is_read_from_that_address() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let address = format!("http://{}", listener.local_addr().expect("an address"));
    let own = format!("{address}/client.json");
    let documents = Router::new()
        .route(
            "/client.json",
            axum::routing::get({
                let own = own.clone();
                move || async move {
                    axum::Json(json!({ "client_id": own, "client_name": "Documented",
                        "redirect_uris": [REDIRECT] }))
                }
            }),
        )
        .route(
            "/other.json",
            axum::routing::get(|| async {
                axum::Json(json!({ "client_id": "https://someone.example/client.json",
                    "redirect_uris": [REDIRECT] }))
            }),
        );
    tokio::spawn(async move { axum::serve(listener, documents).await });
    let client = Client::new(test.platform.clone(), "198.51.100.63");

    let request = client.authorize(&own, "read").await;
    let shown = client
        .session(
            Method::GET,
            &format!("/v1/oauth-requests/{request}"),
            &alpha,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert_eq!(shown.body["client"]["kind"], "metadata_document");
    assert_eq!(shown.body["client"]["name"], "Documented");
    assert_eq!(shown.body["client"]["host"], "127.0.0.1");

    let other = client
        .location(&authorize_uri(
            &format!("{address}/other.json"),
            REDIRECT,
            "read",
            Some(CHALLENGE),
        ))
        .await;
    assert!(
        other.starts_with(&format!("{BASE}/oauth/consent?error=unknown_client")),
        "a document that names another client id is refused: {other}"
    );
    test.drop().await;
}

/// The one sentence a person is shown for every client metadata document that could not be
/// read or used.
const UNREADABLE: &str =
    "the platform could not read a client metadata document it accepts at this client's address";

#[tokio::test]
async fn a_document_that_cannot_be_read_gets_one_answer_whatever_went_wrong() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let unreachable = format!(
        "http://{}/client.json",
        closed.local_addr().expect("an address")
    );
    drop(closed);
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let silent_address = format!(
        "http://{}/client.json",
        silent.local_addr().expect("an address")
    );
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = silent.accept().await {
            held.push(socket);
        }
    });
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let documents_address = format!("http://{}", listener.local_addr().expect("an address"));
    let own = format!("{documents_address}/client.json");
    let documents = Router::new()
        .route(
            "/client.json",
            axum::routing::get({
                let own = own.clone();
                move || async move {
                    axum::Json(json!({ "client_id": own, "redirect_uris": [REDIRECT] }))
                }
            }),
        )
        .fallback({
            let reads = reads.clone();
            move || async move {
                reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                (StatusCode::INTERNAL_SERVER_ERROR, "broken")
            }
        });
    tokio::spawn(async move { axum::serve(listener, documents).await });
    let client = Client::new(test.platform.clone(), "198.51.100.64");
    let refusal = async |client: &Client, client_id: &str| {
        let location = client
            .location(&authorize_uri(client_id, REDIRECT, "read", Some(CHALLENGE)))
            .await;
        let query = Client::query(&location);
        assert_eq!(query["error"], "unknown_client", "{client_id}: {location}");
        query["error_description"].clone()
    };

    for client_id in [
        "https://10.0.0.5:6379/",
        "http://169.254.169.254/latest/meta-data/",
        "http://[fe80::1]/client.json",
        unreachable.as_str(),
        silent_address.as_str(),
    ] {
        assert_eq!(
            refusal(&client, client_id).await,
            UNREADABLE,
            "refused, unreachable, and timed out read the same: {client_id}"
        );
    }

    let broken = format!("{documents_address}/broken.json");
    assert_eq!(refusal(&client, &broken).await, UNREADABLE);
    assert_eq!(refusal(&client, &broken).await, UNREADABLE);
    assert_eq!(
        reads.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "a document that could not be used is not read again at once"
    );

    let busy = Client::new(test.platform.clone(), "198.51.100.65");
    for n in 0..10 {
        let address = format!("{documents_address}/n{n}.json");
        assert_eq!(refusal(&busy, &address).await, UNREADABLE);
    }
    assert_eq!(
        refusal(&busy, &own).await,
        UNREADABLE,
        "an address that had ten documents read this minute gets no more"
    );
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 11);
    let request = client.authorize(&own, "read").await;
    assert!(request.starts_with("oar_"), "{request}");
    test.drop().await;
}

/// The JSON a tool call answered with, when it answered with one.
fn tool_json(answer: &Answer) -> Value {
    assert_eq!(
        answer.body["result"]["isError"], false,
        "the call failed: {}",
        answer.body
    );
    let text = answer.body["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("a text result: {}", answer.body));
    serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()))
}

/// US-27.1: an MCP client signs in with OAuth and, separately, with a personal access token, sees
/// the tools the member's role allows, adds a project, and hires a team into it.
#[tokio::test]
async fn us_27_1_an_mcp_client_adds_a_project_and_hires_a_team_with_consent_and_with_a_token() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.62");

    let client_id = client.registered_client().await;
    let request = client
        .authorize(&client_id, "read projects.manage teams.manage")
        .await;
    let approved = client
        .session(
            Method::POST,
            "/v1/oauth-requests/approve",
            &alpha,
            Some(json!({ "id": request, "organization_id": org, "scopes": ["read", "projects.manage", "teams.manage"] })),
        )
        .await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.body);
    let back = Client::query(
        approved.body["redirect_to"]
            .as_str()
            .expect("a redirect_to"),
    );
    let granted = client.exchange(&client_id, &back["code"], VERIFIER).await;
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.body);
    let access = granted.body["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned();

    let client_id_two = client.registered_client().await;
    let request_two = client
        .authorize(&client_id_two, "read projects.manage teams.manage")
        .await;
    assert_eq!(
        client
            .session(
                Method::GET,
                &format!("/v1/oauth-requests/{request_two}"),
                &alpha,
                None
            )
            .await
            .status,
        StatusCode::OK
    );
    let token = client
        .session(
            Method::POST,
            "/v1/api-tokens",
            &alpha,
            Some(json!({ "name": "laptop", "audiences": ["mcp"], "scopes": ["read", "projects.manage", "teams.manage"] })),
        )
        .await;
    assert_eq!(token.status, StatusCode::CREATED, "{}", token.body);
    let token = token.body["token"].as_str().expect("a token").to_owned();

    for (label, key, credential) in [("consent", "CON", &access), ("token", "TOK", &token)] {
        let listed = client.mcp(Some(credential), "tools/list", json!({})).await;
        assert_eq!(listed.status, StatusCode::OK, "{label}: {}", listed.body);
        let names = tool_names(&listed);
        assert!(
            names.contains(&"project_create".to_owned())
                && names.contains(&"team_create".to_owned()),
            "{label}: an owner hires and adds through the client: {names:?}"
        );

        let project = client
            .mcp(
                Some(credential),
                "tools/call",
                json!({ "name": "project_create", "arguments": { "name": "From the client", "key": key } }),
            )
            .await;
        let project = tool_json(&project);
        assert_eq!(project["name"], "From the client", "{label}: {project}");

        let hired = client
            .mcp(
                Some(credential),
                "tools/call",
                json!({ "name": "team_create", "arguments": {
                    "project_id": project["id"],
                    "name": "Development",
                    "harness": "claude_code",
                    "lead": { "name": "Pip", "role_description": "Leads the team." }
                } }),
            )
            .await;
        let hired = tool_json(&hired);
        assert_eq!(hired["name"], "Development", "{label}: {hired}");
        assert_eq!(hired["project_id"], project["id"], "{label}: {hired}");

        let teams = client
            .session(
                Method::GET,
                &format!(
                    "/v1/teams?project_id={}",
                    project["id"].as_str().expect("an id")
                ),
                &alpha,
                None,
            )
            .await;
        assert_eq!(teams.status, StatusCode::OK, "{label}: {}", teams.body);
        let names: Vec<&str> = teams.body["items"]
            .as_array()
            .expect("teams")
            .iter()
            .filter_map(|team| team["name"].as_str())
            .collect();
        assert!(names.contains(&"Development"), "{label}: {names:?}");
    }
}
