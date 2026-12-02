//! The instance's GitHub App on the platform's side (GIT-1; architecture sections 10.5 and
//! 14.2): the manifest flow that creates it, an organization connecting an installation, and
//! the installation tokens the git broker mints for run attempts.
//!
//! The App's private key, webhook secret, and OAuth client secret are instance secrets, sealed
//! under the master key and opened only here. A minted token lives in this process's memory
//! until shortly before it expires and is never stored, logged, or put in an error.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use gremlet_core::{Error, Result};
use gremlet_db::{
    Db, GitHubAppRow, InstallationClaim, NewGitHubApp, NewGitHubInstallation, SetupStateRow,
};
use gremlet_integrations::github::{
    AppKey, ContentsPermission, GitHub, GitHubError, GitHubUrls, InstallationToken, Secret,
};
use gremlet_integrations::pulls::PullAccess;
use time::{Duration, OffsetDateTime};
use url::Url;
use uuid::Uuid;

use crate::auth::{new_session_token, token_hash};
use crate::keys::Keyring;
use crate::platform::internal;

const PRIVATE_KEY: &str = "github_app.private_key";
const CLIENT_SECRET: &str = "github_app.client_secret";
const WEBHOOK_SECRET: &str = "github_app.webhook_secret";
/// How long a state of the manifest or installation flow is accepted.
const STATE_LIFETIME: Duration = Duration::minutes(10);
/// A cached token is handed out again only while it has at least this long to live.
const REUSE_MARGIN: Duration = Duration::minutes(5);
/// Where the browser lands after GitHub sends it back.
const SETTINGS_PATH: &str = "settings/github";

/// Where GitHub is and where this instance is reachable.
#[derive(Debug, Clone, Default)]
pub struct GitHubSettings {
    pub urls: GitHubUrls,
    /// The instance's public address, for the App's redirect URLs. Without it no App can be
    /// created, and an App created before keeps working.
    pub public_url: Option<Url>,
}

/// Which flow a state belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Manifest,
    Install,
}

impl Flow {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Manifest => "manifest",
            Self::Install => "install",
        }
    }
}

/// The App, opened.
pub(crate) struct App {
    pub row: GitHubAppRow,
    pub key: AppKey,
    client_secret: Secret,
}

type TokenKey = (Uuid, i32, Uuid, ContentsPermission);
type PullTokenKey = (i64, String, PullAccess);

/// The platform's GitHub App.
#[derive(Clone)]
pub struct GitHubService {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for GitHubService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubService").finish_non_exhaustive()
    }
}

struct Inner {
    client: GitHub,
    db: Db,
    keys: Keyring,
    public_url: Option<Url>,
    app: tokio::sync::Mutex<Option<Arc<App>>>,
    tokens: Mutex<HashMap<TokenKey, (Secret, OffsetDateTime)>>,
    pull_tokens: Mutex<HashMap<PullTokenKey, (Secret, OffsetDateTime)>>,
}

pub(crate) fn github_error(error: GitHubError) -> Error {
    match error {
        GitHubError::Status { status, message } if status < 500 => {
            Error::invalid_input(format!("GitHub refused: {message}"))
        }
        other => internal(other),
    }
}

impl GitHubService {
    pub fn new(settings: GitHubSettings, db: Db, keys: Keyring) -> Result<Self> {
        let client = GitHub::new(settings.urls).map_err(internal)?;
        Ok(Self {
            inner: Arc::new(Inner {
                client,
                db,
                keys,
                public_url: settings.public_url,
                app: tokio::sync::Mutex::new(None),
                tokens: Mutex::new(HashMap::new()),
                pull_tokens: Mutex::new(HashMap::new()),
            }),
        })
    }

    pub fn urls(&self) -> &GitHubUrls {
        self.inner.client.urls()
    }

    pub(crate) fn client(&self) -> &GitHub {
        &self.inner.client
    }

    pub(crate) fn public_url(&self) -> Option<&Url> {
        self.inner.public_url.as_ref()
    }

    /// The instance's App with its key opened, or None before it is created.
    pub(crate) async fn app(&self) -> Result<Option<Arc<App>>> {
        let mut cached = self.inner.app.lock().await;
        if let Some(app) = cached.as_ref() {
            return Ok(Some(app.clone()));
        }
        let Some(row) = self
            .inner
            .db
            .system()
            .github_app()
            .await
            .map_err(internal)?
        else {
            return Ok(None);
        };
        let pem = self.instance_secret(PRIVATE_KEY).await?;
        let client_secret = self.instance_secret(CLIENT_SECRET).await?;
        let key = AppKey::from_pem(row.app_id, pem.expose()).map_err(internal)?;
        let app = Arc::new(App {
            row,
            key,
            client_secret,
        });
        *cached = Some(app.clone());
        Ok(Some(app))
    }

    async fn instance_secret(&self, name: &str) -> Result<Secret> {
        let sealed = self
            .inner
            .db
            .system()
            .instance_secret(name)
            .await
            .map_err(internal)?
            .ok_or_else(|| internal(format!("the instance secret {name} is missing")))?;
        let plain = self
            .inner
            .keys
            .open_instance(name, &sealed)
            .map_err(internal)?;
        String::from_utf8(plain.to_vec())
            .map(Secret::new)
            .map_err(|_| internal(format!("the instance secret {name} is not text")))
    }

    /// Issues a single-use state for a flow the member starts, valid for ten minutes.
    pub(crate) async fn issue_state(
        &self,
        flow: Flow,
        org_id: Uuid,
        member_id: Uuid,
        user_id: Uuid,
    ) -> Result<String> {
        let state = new_session_token();
        self.inner
            .db
            .system()
            .insert_github_setup_state(
                &state.hash,
                &SetupStateRow {
                    purpose: flow.as_str().to_owned(),
                    org_id,
                    member_id,
                    user_id,
                    expires_at: OffsetDateTime::now_utc() + STATE_LIFETIME,
                },
            )
            .await
            .map_err(internal)?;
        Ok(state.token)
    }

    async fn take_state(&self, flow: Flow, state: &str) -> Result<SetupStateRow> {
        self.inner
            .db
            .system()
            .take_github_setup_state(&token_hash(state), flow.as_str())
            .await
            .map_err(internal)?
            .ok_or_else(|| {
                Error::forbidden(
                    "this link was used before, has expired, or was not issued by this \
                     instance; start again from Gremlet's settings",
                )
            })
    }

    /// Where the browser goes when a flow ends: the settings page, with the outcome.
    pub fn settings_url(&self, outcome: &str) -> String {
        let base = self
            .inner
            .public_url
            .as_ref()
            .and_then(|url| url.join(SETTINGS_PATH).ok())
            .map_or_else(|| format!("/{SETTINGS_PATH}"), String::from);
        format!("{base}?github={outcome}")
    }

    /// GitHub sent the browser back from creating the App: exchanges the code for the App and
    /// its secrets, and stores them sealed. Returns where the browser goes next.
    pub async fn app_created(&self, state: &str, code: &str) -> Result<String> {
        let state = self.take_state(Flow::Manifest, state).await?;
        let conversion = self
            .inner
            .client
            .convert_manifest(code)
            .await
            .map_err(github_error)?;
        AppKey::from_pem(conversion.app_id, conversion.pem.expose()).map_err(internal)?;
        let keys = &self.inner.keys;
        let mut secrets = vec![
            (
                PRIVATE_KEY,
                keys.seal_instance(PRIVATE_KEY, conversion.pem.expose().as_bytes())
                    .map_err(internal)?,
            ),
            (
                CLIENT_SECRET,
                keys.seal_instance(CLIENT_SECRET, conversion.client_secret.expose().as_bytes())
                    .map_err(internal)?,
            ),
        ];
        if let Some(webhook) = &conversion.webhook_secret {
            secrets.push((
                WEBHOOK_SECRET,
                keys.seal_instance(WEBHOOK_SECRET, webhook.expose().as_bytes())
                    .map_err(internal)?,
            ));
        }
        let created = self
            .inner
            .db
            .system()
            .create_github_app(&NewGitHubApp {
                app_id: conversion.app_id,
                slug: &conversion.slug,
                name: &conversion.name,
                client_id: &conversion.client_id,
                html_url: &conversion.html_url,
                owner_login: &conversion.owner_login,
                created_by_user_id: state.user_id,
                secrets,
            })
            .await
            .map_err(internal)?;
        if !created {
            return Err(Error::conflict(
                "this instance already has a GitHub App; delete the new one on GitHub",
            ));
        }
        *self.inner.app.lock().await = None;
        tracing::info!(
            app_id = conversion.app_id,
            "created the instance's GitHub App"
        );
        Ok(self.settings_url("created"))
    }

    /// GitHub sent the browser back from installing the App: connects the installation to the
    /// organization that started the flow. The browser must be signed in to Gremlet as the
    /// person who started it (`signed_in`, the user of its session), so a link carrying one
    /// organization's state does nothing in anyone else's browser; and the person's own GitHub
    /// authorization must show them as the installation's account or one of its owners, so seeing
    /// one of its repositories is not enough. Returns where the browser goes next.
    pub async fn installed(
        &self,
        state: &str,
        installation_id: i64,
        code: &str,
        signed_in: Option<Uuid>,
    ) -> Result<String> {
        let state = self.take_state(Flow::Install, state).await?;
        if signed_in != Some(state.user_id) {
            return Err(Error::forbidden(
                "finish connecting the installation in the browser you started it from, signed \
                 in to Gremlet as the person who started it",
            ));
        }
        let app = self
            .app()
            .await?
            .ok_or_else(|| Error::invalid_input("this instance has no GitHub App"))?;
        let client = &self.inner.client;
        let user = client
            .user_token(&app.row.client_id, &app.client_secret, code)
            .await
            .map_err(github_error)?;
        let visible = client
            .user_installation_ids(&user)
            .await
            .map_err(github_error)?;
        if !visible.contains(&installation_id) {
            return Err(Error::forbidden(
                "you cannot see this installation of the GitHub App on GitHub",
            ));
        }
        let installation = client
            .installation(&app.key, installation_id)
            .await
            .map_err(github_error)?;
        let account = &installation.account_login;
        let administers = client
            .administers(&user, &installation)
            .await
            .map_err(|error| match error {
                GitHubError::Status {
                    status: 403,
                    message,
                } if message.contains("not accessible by integration") => {
                    Error::forbidden(format!(
                        "the GitHub App cannot read who owns {account}. In the App's settings on \
                     GitHub, open Permissions & events, set Organization permissions → Members \
                     to Read-only and save; then accept the new permission on {account}'s \
                     installation (the organization's Settings → GitHub Apps) and connect again"
                    ))
                }
                other => github_error(other),
            })?;
        if !administers {
            return Err(Error::forbidden(format!(
                "only {account} itself, or an owner of the {account} organization, can connect \
                 its installation of the GitHub App"
            )));
        }
        let mut tenant = self
            .inner
            .db
            .begin_tenant(state.org_id)
            .await
            .map_err(internal)?;
        let claim = tenant
            .claim_github_installation(&NewGitHubInstallation {
                id: Uuid::now_v7(),
                installation_id,
                account_login: &installation.account_login,
                account_type: &installation.account_type,
                repository_selection: &installation.repository_selection,
                connected_by_member_id: state.member_id,
                suspended: installation.suspended,
            })
            .await
            .map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        match claim {
            InstallationClaim::Connected(_) => Ok(self.settings_url("installed")),
            InstallationClaim::OtherOrganization => Err(Error::conflict(
                "another organization of this instance connected this installation",
            )),
        }
    }

    /// An installation token for one repository of an installation, for one attempt. The same
    /// attempt gets the same token back while it has five minutes left. The bool is true when
    /// the token was minted now.
    pub(crate) async fn token_for_attempt(
        &self,
        key: (Uuid, i32, Uuid, ContentsPermission),
        installation_id: i64,
        repository: &str,
    ) -> Result<(Secret, OffsetDateTime, bool)> {
        let now = OffsetDateTime::now_utc();
        if let Some((token, expires_at)) = self.cached(&key, now) {
            return Ok((token, expires_at, false));
        }
        let app = self
            .app()
            .await?
            .ok_or_else(|| Error::invalid_input("this instance has no GitHub App"))?;
        let InstallationToken { token, expires_at } = self
            .inner
            .client
            .installation_token(&app.key, installation_id, &[repository], Some(key.3))
            .await
            .map_err(github_error)?;
        let mut tokens = self.tokens();
        tokens.retain(|_, (_, at)| *at - REUSE_MARGIN > now);
        tokens.insert(key, (token.clone(), expires_at));
        Ok((token, expires_at, true))
    }

    /// An installation token for pull request work on one repository of an installation, reused
    /// while it has five minutes left. It never leaves this process.
    pub(crate) async fn pull_token(
        &self,
        installation_id: i64,
        repository: &str,
        access: PullAccess,
    ) -> Result<Secret> {
        let now = OffsetDateTime::now_utc();
        let key = (installation_id, repository.to_ascii_lowercase(), access);
        let cached = self
            .pull_tokens()
            .get(&key)
            .filter(|(_, expires_at)| *expires_at - REUSE_MARGIN > now)
            .map(|(token, _)| token.clone());
        if let Some(token) = cached {
            return Ok(token);
        }
        let app = self
            .app()
            .await?
            .ok_or_else(|| Error::invalid_input("this instance has no GitHub App"))?;
        let InstallationToken { token, expires_at } = self
            .inner
            .client
            .scoped_installation_token(
                &app.key,
                installation_id,
                &[repository],
                access.permissions(),
            )
            .await
            .map_err(github_error)?;
        let mut tokens = self.pull_tokens();
        tokens.retain(|_, (_, at)| *at - REUSE_MARGIN > now);
        tokens.insert(key, (token.clone(), expires_at));
        Ok(token)
    }

    fn pull_tokens(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<PullTokenKey, (Secret, OffsetDateTime)>> {
        self.inner
            .pull_tokens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a webhook delivery carries the App's signature (`X-Hub-Signature-256`). False
    /// before an App exists.
    pub async fn webhook_signed(&self, body: &[u8], signature: &str) -> Result<bool> {
        if self.app().await?.is_none() {
            return Ok(false);
        }
        let secret = self.instance_secret(WEBHOOK_SECRET).await?;
        Ok(gremlet_integrations::github::signature_matches(
            secret.expose().as_bytes(),
            body,
            signature,
        ))
    }

    fn cached(&self, key: &TokenKey, now: OffsetDateTime) -> Option<(Secret, OffsetDateTime)> {
        self.tokens()
            .get(key)
            .filter(|(_, expires_at)| *expires_at - REUSE_MARGIN > now)
            .cloned()
    }

    fn tokens(&self) -> std::sync::MutexGuard<'_, HashMap<TokenKey, (Secret, OffsetDateTime)>> {
        self.inner
            .tokens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The owner and name of a GitHub repository from its URL on `web`: `https://host/owner/name`
/// with or without `.git`, or `git@host:owner/name.git`. None for another host or form.
pub(crate) fn repository_of(url: &str, web: &Url) -> Option<(String, String)> {
    let host = web.host_str()?;
    let path = if let Some(rest) = url.strip_prefix("git@") {
        let (at, path) = rest.split_once(':')?;
        (at.eq_ignore_ascii_case(host)).then_some(path.to_owned())?
    } else {
        let parsed = Url::parse(url).ok()?;
        let same = parsed.scheme() == web.scheme()
            && parsed.host_str()?.eq_ignore_ascii_case(host)
            && parsed.port_or_known_default() == web.port_or_known_default();
        same.then(|| parsed.path().to_owned())?
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let valid = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (valid(owner) && valid(name)).then(|| (owner.to_owned(), name.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::repository_of;
    use url::Url;

    #[test]
    fn a_repository_is_named_by_its_url_on_the_configured_github_only() {
        let web = Url::parse("https://github.com/").expect("a URL");
        let named = |url: &str| repository_of(url, &web);
        let acme = Some(("acme".to_owned(), "app".to_owned()));
        assert_eq!(named("https://github.com/acme/app.git"), acme);
        assert_eq!(named("https://github.com/acme/app"), acme);
        assert_eq!(named("https://GitHub.com/acme/app/"), acme);
        assert_eq!(named("git@github.com:acme/app.git"), acme);
        assert_eq!(named("https://github.example.com/acme/app.git"), None);
        assert_eq!(named("http://github.com/acme/app.git"), None);
        assert_eq!(named("https://github.com:8443/acme/app.git"), None);
        assert_eq!(named("https://github.com/acme/app/tree/main"), None);
        assert_eq!(named("https://github.com/acme"), None);
        assert_eq!(named("git@elsewhere.com:acme/app.git"), None);
    }
}
