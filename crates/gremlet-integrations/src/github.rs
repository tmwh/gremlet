//! A client of the GitHub API for the instance's GitHub App (GIT-1; architecture section 14.2):
//! the manifest conversion, the person's installations, installation details and repositories,
//! and installation tokens. Tokens and keys are held as [`Secret`], which never prints, and no
//! error carries a token, a key, or a response body.

use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use reqwest::{Method, RequestBuilder, StatusCode};
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde::Deserialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use url::Url;
use zeroize::Zeroizing;

/// How long GitHub may take to answer one request.
const TIMEOUT: Duration = Duration::from_secs(15);
/// The longest an App's token may live, by GitHub's rule.
const JWT_LIFETIME_SECONDS: i64 = 540;

/// Why a call to GitHub failed. Carries no token, key, or response body.
#[derive(Debug, thiserror::Error)]
pub enum GitHubError {
    #[error("GitHub could not be reached: {0}")]
    Transport(String),
    #[error("GitHub answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("GitHub's answer was not in the expected form: {0}")]
    Malformed(&'static str),
    #[error("the GitHub App's private key is not an RSA key in PEM form")]
    Key,
}

/// A credential: printed as `Secret(..)`, zeroized when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// Where GitHub is: its web address (for people and git) and its API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubUrls {
    pub web: Url,
    pub api: Url,
}

impl Default for GitHubUrls {
    fn default() -> Self {
        Self {
            web: Url::parse("https://github.com/").unwrap_or_else(|_| unreachable!("valid")),
            api: Url::parse("https://api.github.com/").unwrap_or_else(|_| unreachable!("valid")),
        }
    }
}

/// The App's id and private key, which signs the App's own short-lived tokens.
pub struct AppKey {
    app_id: i64,
    key: RsaKeyPair,
}

impl fmt::Debug for AppKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppKey")
            .field("app_id", &self.app_id)
            .finish_non_exhaustive()
    }
}

impl AppKey {
    /// Reads the key GitHub gives an App: PEM, PKCS#1 (`RSA PRIVATE KEY`) or PKCS#8
    /// (`PRIVATE KEY`).
    pub fn from_pem(app_id: i64, pem: &str) -> Result<Self, GitHubError> {
        let (label, der) = pem_body(pem).ok_or(GitHubError::Key)?;
        let key = match label.as_str() {
            "RSA PRIVATE KEY" => RsaKeyPair::from_der(&der),
            "PRIVATE KEY" => RsaKeyPair::from_pkcs8(&der),
            _ => return Err(GitHubError::Key),
        }
        .map_err(|_| GitHubError::Key)?;
        Ok(Self { app_id, key })
    }

    pub fn app_id(&self) -> i64 {
        self.app_id
    }

    /// The App's own token (a JWT signed with RS256), valid for nine minutes from a minute ago.
    pub fn jwt(&self, now: OffsetDateTime) -> Result<Secret, GitHubError> {
        let issued = now.unix_timestamp() - 60;
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = URL_SAFE_NO_PAD.encode(
            json!({"iat": issued, "exp": issued + JWT_LIFETIME_SECONDS, "iss": self.app_id})
                .to_string(),
        );
        let message = format!("{header}.{claims}");
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                message.as_bytes(),
                &mut signature,
            )
            .map_err(|_| GitHubError::Key)?;
        Ok(Secret::new(format!(
            "{message}.{}",
            URL_SAFE_NO_PAD.encode(signature)
        )))
    }
}

/// The label and the decoded body of the first PEM block.
pub(crate) fn pem_body(pem: &str) -> Option<(String, Zeroizing<Vec<u8>>)> {
    let start = pem.find("-----BEGIN ")?;
    let rest = &pem[start + "-----BEGIN ".len()..];
    let label_end = rest.find("-----")?;
    let label = rest[..label_end].to_owned();
    let body_start = label_end + 5;
    let end = rest.find(&format!("-----END {label}-----"))?;
    let body: String = rest[body_start..end]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let der = Zeroizing::new(STANDARD.decode(body).ok()?);
    Some((label, der))
}

/// What GitHub returns once for an App created from a manifest.
#[derive(Debug)]
pub struct ManifestConversion {
    pub app_id: i64,
    pub slug: String,
    pub name: String,
    pub client_id: String,
    pub html_url: String,
    pub owner_login: String,
    pub client_secret: Secret,
    pub webhook_secret: Option<Secret>,
    pub pem: Secret,
}

/// An installation of the App on an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub id: i64,
    pub account_login: String,
    pub account_type: String,
    /// `all` or `selected`.
    pub repository_selection: String,
    pub suspended: bool,
}

/// A repository an installation can reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub id: i64,
    /// `owner/name`.
    pub full_name: String,
    pub clone_url: String,
    pub default_branch: String,
    pub private: bool,
}

/// What a minted installation token may do to repository contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentsPermission {
    Read,
    Write,
}

impl ContentsPermission {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

/// An installation token: scoped to the repositories it was minted for.
#[derive(Debug)]
pub struct InstallationToken {
    pub token: Secret,
    pub expires_at: OffsetDateTime,
}

/// Whether `signature`, a webhook's `X-Hub-Signature-256` header (`sha256=<hex>`), is the
/// HMAC-SHA256 of `body` under the webhook secret. Compared in constant time.
pub fn signature_matches(secret: &[u8], body: &[u8], signature: &str) -> bool {
    let Some(hex) = signature.strip_prefix("sha256=") else {
        return false;
    };
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let tag: Vec<u8> = (0..32)
        .filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok())
        .collect();
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret);
    ring::hmac::verify(&key, body, &tag).is_ok()
}

/// The manifest GitHub creates the App from (architecture section 14.2).
pub fn manifest(name: &str, public_url: &Url) -> Value {
    let at = |path: &str| {
        public_url
            .join(path)
            .map(String::from)
            .unwrap_or_else(|_| public_url.to_string())
    };
    json!({
        "name": name,
        "url": public_url.as_str(),
        "hook_attributes": {"url": at("v1/github/webhook"), "active": true},
        "redirect_url": at("v1/github/app/created"),
        "callback_urls": [at("v1/github/app/installed")],
        "setup_url": at("v1/github/app/installed"),
        "setup_on_update": true,
        "request_oauth_on_install": true,
        "public": false,
        "default_permissions": {
            "contents": "write",
            "pull_requests": "write",
            "checks": "read",
            "statuses": "read",
            "issues": "read",
            "actions": "read",
            "metadata": "read",
            "members": "read",
        },
        "default_events": [
            "pull_request", "pull_request_review", "pull_request_review_comment",
            "issue_comment", "check_suite", "check_run", "status", "push",
        ],
    })
}

/// A client of one GitHub.
#[derive(Debug, Clone)]
pub struct GitHub {
    http: reqwest::Client,
    urls: GitHubUrls,
}

impl GitHub {
    pub fn new(urls: GitHubUrls) -> Result<Self, GitHubError> {
        use rustls_platform_verifier::BuilderVerifierExt as _;
        let failed = |error: rustls::Error| GitHubError::Transport(error.to_string());
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(failed)?
            .with_platform_verifier()
            .map_err(failed)?
            .with_no_client_auth();
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .user_agent(concat!("gremlet/", env!("CARGO_PKG_VERSION")))
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| GitHubError::Transport(error.to_string()))?;
        Ok(Self { http, urls })
    }

    pub fn urls(&self) -> &GitHubUrls {
        &self.urls
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Exchanges the code GitHub gave the manifest flow for the new App and its secrets.
    pub async fn convert_manifest(&self, code: &str) -> Result<ManifestConversion, GitHubError> {
        if code.is_empty() || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(GitHubError::Malformed("the manifest code"));
        }
        let path = format!("app-manifests/{code}/conversions");
        let body: Conversion = self.send(self.api(Method::POST, &path)?).await?;
        Ok(ManifestConversion {
            app_id: body.id,
            slug: body.slug,
            name: body.name,
            client_id: body.client_id,
            html_url: body.html_url,
            owner_login: body.owner.login,
            client_secret: Secret::new(body.client_secret),
            webhook_secret: body.webhook_secret.map(Secret::new),
            pem: Secret::new(body.pem),
        })
    }

    /// Exchanges the code of the person's authorization during an installation for a token
    /// that acts as them.
    pub async fn user_token(
        &self,
        client_id: &str,
        client_secret: &Secret,
        code: &str,
    ) -> Result<Secret, GitHubError> {
        let url = self
            .urls
            .web
            .join("login/oauth/access_token")
            .map_err(|_| GitHubError::Malformed("the GitHub URL"))?;
        let request = self
            .http
            .post(url)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .body(
                json!({
                    "client_id": client_id,
                    "client_secret": client_secret.expose(),
                    "code": code,
                })
                .to_string(),
            );
        let body: Value = self.send(request).await?;
        match body["access_token"].as_str() {
            Some(token) if !token.is_empty() => Ok(Secret::new(token)),
            _ => Err(GitHubError::Status {
                status: 401,
                message: body["error_description"]
                    .as_str()
                    .or(body["error"].as_str())
                    .unwrap_or("the authorization code was not accepted")
                    .chars()
                    .take(200)
                    .collect(),
            }),
        }
    }

    /// The ids of the App's installations the person can see, from their own token.
    pub async fn user_installation_ids(&self, user: &Secret) -> Result<Vec<i64>, GitHubError> {
        let mut ids = Vec::new();
        for page in 1..=10 {
            let request = self
                .api(
                    Method::GET,
                    &format!("user/installations?per_page=100&page={page}"),
                )?
                .bearer_auth(user.expose());
            let body: Value = self.send(request).await?;
            let listed = body["installations"]
                .as_array()
                .ok_or(GitHubError::Malformed("the person's installations"))?;
            ids.extend(listed.iter().filter_map(|i| i["id"].as_i64()));
            if listed.len() < 100 {
                break;
            }
        }
        Ok(ids)
    }

    /// Whether the person behind `user` administers the account `installation` is on: is that
    /// account, for a User, or one of its owners, for an Organization. No other kind of account,
    /// such as an enterprise or one GitHub names no type for, is administered this way. Reading a person's role in an
    /// organization needs the App's `members: read` permission; without it GitHub answers 403.
    pub async fn administers(
        &self,
        user: &Secret,
        installation: &Installation,
    ) -> Result<bool, GitHubError> {
        let account = &installation.account_login;
        if account.is_empty()
            || !account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(GitHubError::Malformed("the installation's account"));
        }
        match installation.account_type.as_str() {
            "Organization" => {}
            "User" => {
                let request = self.api(Method::GET, "user")?.bearer_auth(user.expose());
                let body: Value = self.send(request).await?;
                let login = body["login"]
                    .as_str()
                    .ok_or(GitHubError::Malformed("the person's login"))?;
                return Ok(login.eq_ignore_ascii_case(account));
            }
            _ => return Ok(false),
        }
        let request = self
            .api(Method::GET, &format!("user/memberships/orgs/{account}"))?
            .bearer_auth(user.expose());
        match self.send::<Value>(request).await {
            Ok(membership) => Ok(membership["state"] == "active" && membership["role"] == "admin"),
            Err(GitHubError::Status { status: 404, .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// One installation of the App.
    pub async fn installation(&self, app: &AppKey, id: i64) -> Result<Installation, GitHubError> {
        let jwt = app.jwt(OffsetDateTime::now_utc())?;
        let request = self
            .api(Method::GET, &format!("app/installations/{id}"))?
            .bearer_auth(jwt.expose());
        let body: Value = self.send(request).await?;
        installation_of(&body).ok_or(GitHubError::Malformed("the installation"))
    }

    /// Mints an installation token for the named repositories of the installation only, with
    /// read access to metadata and the given access to contents.
    pub async fn installation_token(
        &self,
        app: &AppKey,
        installation_id: i64,
        repositories: &[&str],
        contents: Option<ContentsPermission>,
    ) -> Result<InstallationToken, GitHubError> {
        let contents = contents.map(|contents| ("contents", contents.as_str()));
        self.scoped_installation_token(app, installation_id, repositories, contents.as_slice())
            .await
    }

    /// An installation token for `repositories` with `metadata: read` and the given permissions.
    pub async fn scoped_installation_token(
        &self,
        app: &AppKey,
        installation_id: i64,
        repositories: &[&str],
        permissions: &[(&str, &str)],
    ) -> Result<InstallationToken, GitHubError> {
        let jwt = app.jwt(OffsetDateTime::now_utc())?;
        let mut scope = json!({"metadata": "read"});
        for (name, level) in permissions {
            scope[*name] = json!(level);
        }
        let permissions = scope;
        let mut body = json!({"permissions": permissions});
        if !repositories.is_empty() {
            body["repositories"] = json!(repositories);
        }
        let request = self
            .api(
                Method::POST,
                &format!("app/installations/{installation_id}/access_tokens"),
            )?
            .bearer_auth(jwt.expose())
            .header("Content-Type", "application/json")
            .body(body.to_string());
        let body: Value = self.send(request).await?;
        let token = body["token"]
            .as_str()
            .filter(|t| !t.is_empty())
            .ok_or(GitHubError::Malformed("the installation token"))?;
        let expires_at = body["expires_at"]
            .as_str()
            .and_then(|at| {
                OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339).ok()
            })
            .ok_or(GitHubError::Malformed("the installation token's expiry"))?;
        Ok(InstallationToken {
            token: Secret::new(token),
            expires_at,
        })
    }

    /// The repositories an installation can reach, at most a thousand.
    pub async fn installation_repositories(
        &self,
        app: &AppKey,
        installation_id: i64,
    ) -> Result<Vec<Repository>, GitHubError> {
        let token = self
            .installation_token(app, installation_id, &[], None)
            .await?;
        let mut repositories = Vec::new();
        for page in 1..=10 {
            let request = self
                .api(
                    Method::GET,
                    &format!("installation/repositories?per_page=100&page={page}"),
                )?
                .bearer_auth(token.token.expose());
            let body: Value = self.send(request).await?;
            let listed = body["repositories"]
                .as_array()
                .ok_or(GitHubError::Malformed("the installation's repositories"))?;
            for repository in listed {
                repositories.push(Repository {
                    id: repository["id"]
                        .as_i64()
                        .ok_or(GitHubError::Malformed("a repository"))?,
                    full_name: repository["full_name"]
                        .as_str()
                        .ok_or(GitHubError::Malformed("a repository"))?
                        .to_owned(),
                    clone_url: repository["clone_url"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    default_branch: repository["default_branch"]
                        .as_str()
                        .unwrap_or("main")
                        .to_owned(),
                    private: repository["private"].as_bool().unwrap_or(true),
                });
            }
            if listed.len() < 100 {
                break;
            }
        }
        Ok(repositories)
    }

    pub(crate) fn api(&self, method: Method, path: &str) -> Result<RequestBuilder, GitHubError> {
        let url = self
            .urls
            .api
            .join(path)
            .map_err(|_| GitHubError::Malformed("the GitHub API URL"))?;
        Ok(self
            .http
            .request(method, url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28"))
    }

    /// A GET of an absolute URL GitHub sent us to, such as a log's signed address, without
    /// the token.
    pub(crate) async fn plain_get(&self, url: &str) -> Result<reqwest::Response, GitHubError> {
        let url = Url::parse(url).map_err(|_| GitHubError::Malformed("a URL GitHub sent"))?;
        self.http
            .get(url)
            .send()
            .await
            .map_err(|error| GitHubError::Transport(error.without_url().to_string()))
    }

    /// GitHub's GraphQL endpoint: beside the REST API on github.com, and at `/api/graphql`
    /// on GitHub Enterprise Server, whose REST API is at `/api/v3`.
    pub(crate) fn graphql_url(&self) -> Result<Url, GitHubError> {
        let api = &self.urls.api;
        let path = if api.path().trim_end_matches('/').ends_with("/api/v3") {
            "../graphql"
        } else {
            "graphql"
        };
        api.join(path)
            .map_err(|_| GitHubError::Malformed("the GitHub API URL"))
    }

    pub(crate) async fn send<T: for<'de> Deserialize<'de>>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, GitHubError> {
        let response = request
            .send()
            .await
            .map_err(|error| GitHubError::Transport(error.without_url().to_string()))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|error| GitHubError::Transport(error.without_url().to_string()))?;
        if !status.is_success() {
            return Err(GitHubError::Status {
                status: status.as_u16(),
                message: message_of(status, &bytes),
            });
        }
        serde_json::from_slice(&bytes).map_err(|_| GitHubError::Malformed("the response body"))
    }
}

/// GitHub's own explanation of an error, without the rest of the body.
pub(crate) fn message_of(status: StatusCode, body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v["message"].as_str().map(|m| m.chars().take(200).collect()))
        .unwrap_or_else(|| status.canonical_reason().unwrap_or("error").to_owned())
}

pub(crate) fn installation_of(body: &Value) -> Option<Installation> {
    Some(Installation {
        id: body["id"].as_i64()?,
        account_login: body["account"]["login"].as_str()?.to_owned(),
        account_type: body["account"]["type"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        repository_selection: body["repository_selection"]
            .as_str()
            .unwrap_or("selected")
            .to_owned(),
        suspended: !body["suspended_at"].is_null(),
    })
}

#[derive(Deserialize)]
struct Conversion {
    id: i64,
    slug: String,
    name: String,
    client_id: String,
    client_secret: String,
    webhook_secret: Option<String>,
    pem: String,
    html_url: String,
    owner: Owner,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}
