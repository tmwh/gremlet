//! GitHub operations (GIT-1; architecture section 14.2): the instance's App, created through
//! GitHub's manifest flow, and the installations an organization connects. Each flow is
//! started here with a single-use state, and GitHub sends the browser back to the platform's
//! own routes, which finish it. No operation returns a secret.

use gremlet_core::id::GitHubInstallationId;
use gremlet_core::principal::Principal;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{GitHubAppRow, GitHubInstallationRow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::structure::managers_only;
use super::worker::MEMBERS_ONLY;
use crate::github::Flow;
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;
use uuid::Uuid;

/// The name GitHub shows for an App created from Gremlet, before the owner renames it.
const APP_NAME: &str = "Gremlet";

/// The instance's GitHub App. Nothing in it is secret.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GitHubApp {
    /// GitHub's id of the App.
    pub app_id: i64,
    /// The App's name in GitHub's URLs.
    pub slug: String,
    /// The App's name.
    pub name: String,
    /// The App's page on GitHub.
    pub html_url: String,
    /// The account that owns the App.
    pub owner_login: String,
    /// When it was created.
    pub created_at: Timestamp,
}

impl GitHubApp {
    fn from_row(row: GitHubAppRow) -> Self {
        Self {
            app_id: row.app_id,
            slug: row.slug,
            name: row.name,
            html_url: row.html_url,
            owner_login: row.owner_login,
            created_at: row.created_at.into(),
        }
    }
}

/// No input.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitHubAppGetInput {}

/// Whether the instance has its GitHub App.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GitHubAppState {
    /// Whether the platform serves a GitHub App at all: false when it is not configured for
    /// GitHub.
    pub served: bool,
    /// Whether an App can be created from here: the platform knows its public address.
    pub can_create: bool,
    /// The App, once created.
    pub app: Option<GitHubApp>,
}

pub struct GitHubAppGet;

impl Operation for GitHubAppGet {
    type Input = GitHubAppGetInput;
    type Output = GitHubAppState;

    const DEF: OperationDef = OperationDef {
        name: "github_app.get",
        summary: "Show the instance's GitHub App",
        description: "Shows whether the instance has its GitHub App, which every organization \
            on the instance installs to reach GitHub repositories, and the App's name and page. \
            No secret of the App is ever returned.",
        http: HttpBinding::get("/v1/github/app"),
        capability: Capability::Projects,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let app = cx.tenant().github_app().await.map_err(internal)?;
        Ok(GitHubAppState {
            served: cx.github.is_some(),
            can_create: cx
                .github
                .as_ref()
                .is_some_and(|github| github.public_url().is_some()),
            app: app.map(GitHubApp::from_row),
        })
    }
}

/// Where the App will be created.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitHubAppCreateInput {
    /// The GitHub organization that will own the App. Leave it out to create it on your own
    /// GitHub account.
    pub organization: Option<String>,
}

/// What the browser posts to GitHub to create the App.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GitHubAppManifestForm {
    /// Where to post the form.
    pub action_url: String,
    /// The value of the form's `manifest` field: the App's settings as JSON.
    pub manifest: String,
}

pub struct GitHubAppCreate;

impl Operation for GitHubAppCreate {
    type Input = GitHubAppCreateInput;
    type Output = GitHubAppManifestForm;

    const DEF: OperationDef = OperationDef {
        name: "github_app.create",
        summary: "Start creating the instance's GitHub App",
        description: "Starts GitHub's manifest flow for the instance's GitHub App: returns the \
            form the browser posts to GitHub, which creates the App with the permissions \
            Gremlet needs (contents and pull requests read and write; checks, commit statuses, \
            and issues read) and sends the browser back to the instance, which stores the App's \
            key encrypted. The form is valid for ten minutes and once. Only an owner or admin \
            who administers the instance can start it. An instance has one App: when it \
            already has one, the instance refuses the new App when GitHub sends the browser \
            back, and the new App is to be deleted on GitHub.",
        http: HttpBinding::post("/v1/github/app"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"organization": "acme"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        let decision = managers_only(cx, Self::DEF.capability, "create the instance's GitHub App");
        if decision != Decision::Allow {
            return Ok(decision);
        }
        let Principal::Member { user_id, .. } = cx.principal().clone() else {
            return Ok(Decision::Deny(
                "only a person creates the GitHub App".into(),
            ));
        };
        Ok(
            if cx
                .tenant()
                .is_instance_admin(user_id.uuid())
                .await
                .map_err(internal)?
            {
                Decision::Allow
            } else {
                Decision::Deny(
                    "only an administrator of the instance creates its GitHub App".into(),
                )
            },
        )
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let github = cx.github()?.clone();
        let public_url = github.public_url().cloned().ok_or_else(|| {
            Error::invalid_input(
                "the instance does not know its public address; set GREMLET_PUBLIC_URL",
            )
        })?;
        let path = match input.organization.as_deref() {
            Some(org) if valid_login(org) => format!("organizations/{org}/settings/apps/new"),
            Some(_) => {
                return Err(Error::invalid_input(
                    "organization must be a GitHub login: letters, digits, and hyphens",
                ));
            }
            None => "settings/apps/new".to_owned(),
        };
        let state = issue(cx, &github, Flow::Manifest).await?;
        let mut action = github.urls().web.join(&path).map_err(internal)?;
        action.query_pairs_mut().append_pair("state", &state);
        Ok(GitHubAppManifestForm {
            action_url: action.into(),
            manifest: gremlet_integrations::github::manifest(APP_NAME, &public_url).to_string(),
        })
    }
}

fn valid_login(login: &str) -> bool {
    (1..=39).contains(&login.len())
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

async fn issue(cx: &mut Cx, github: &crate::github::GitHubService, flow: Flow) -> Result<String> {
    let Principal::Member {
        org_id,
        member_id,
        user_id,
        ..
    } = cx.principal().clone()
    else {
        return Err(Error::forbidden("only a person starts a GitHub flow"));
    };
    let state = github
        .issue_state(flow, org_id.uuid(), member_id.uuid(), user_id.uuid())
        .await?;
    cx.changed(
        Change::new(
            "github_setup",
            Uuid::now_v7(),
            ChangeKind::Created,
            format!("started GitHub's {} flow", flow.as_str()),
            &serde_json::json!({ "flow": flow.as_str() }),
        )?
        .for_member(member_id),
    );
    Ok(state)
}

/// An installation of the App that this organization connected.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GitHubInstallation {
    /// The installation's identifier in Gremlet.
    pub id: GitHubInstallationId,
    /// GitHub's id of the installation.
    pub installation_id: i64,
    /// The GitHub account it is installed on.
    pub account_login: String,
    /// User or Organization.
    pub account_type: String,
    /// all, or selected repositories only.
    pub repository_selection: String,
    /// Whether GitHub suspended it: nothing is minted for a suspended installation.
    pub suspended: bool,
    /// When it was connected.
    pub created_at: Timestamp,
}

impl GitHubInstallation {
    fn from_row(row: GitHubInstallationRow) -> Self {
        Self {
            id: GitHubInstallationId::from_uuid(row.id),
            installation_id: row.installation_id,
            account_login: row.account_login,
            account_type: row.account_type,
            repository_selection: row.repository_selection,
            suspended: row.suspended_at.is_some(),
            created_at: row.created_at.into(),
        }
    }
}

/// No input.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitHubInstallationConnectInput {}

/// Where the browser goes to install the App.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GitHubInstallationLink {
    /// GitHub's page that installs the App; valid for ten minutes and once.
    pub install_url: String,
}

pub struct GitHubInstallationConnect;

impl Operation for GitHubInstallationConnect {
    type Input = GitHubInstallationConnectInput;
    type Output = GitHubInstallationLink;

    const DEF: OperationDef = OperationDef {
        name: "github_installation.connect",
        summary: "Start installing the GitHub App for the organization",
        description: "Returns the link to GitHub's page that installs the instance's GitHub \
            App on a GitHub account and the repositories chosen there. GitHub sends the browser \
            back to the instance, which connects the installation to this organization when \
            the browser is still signed in as the member who asked for the link and GitHub \
            shows that person as the account itself or an owner of its organization. An \
            installation another organization connected stays theirs. Only owners and admins \
            can connect one.",
        http: HttpBinding::post("/v1/github/installations/connect"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "connect the GitHub App",
        ))
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let github = cx.github()?.clone();
        let app = cx
            .tenant()
            .github_app()
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::invalid_input("the instance has no GitHub App yet"))?;
        let state = issue(cx, &github, Flow::Install).await?;
        let mut url = url::Url::parse(&format!(
            "{}/installations/new",
            app.html_url.trim_end_matches('/')
        ))
        .map_err(internal)?;
        url.query_pairs_mut().append_pair("state", &state);
        Ok(GitHubInstallationLink {
            install_url: url.into(),
        })
    }
}

/// No input: every installation of the organization.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitHubInstallationListInput {}

/// The organization's installations.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GitHubInstallationListing {
    /// Oldest first.
    pub items: Vec<GitHubInstallation>,
}

pub struct GitHubInstallationList;

impl Operation for GitHubInstallationList {
    type Input = GitHubInstallationListInput;
    type Output = GitHubInstallationListing;

    const DEF: OperationDef = OperationDef {
        name: "github_installation.list",
        summary: "List the organization's GitHub installations",
        description: "Lists the installations of the instance's GitHub App that this \
            organization connected: the GitHub account each is on, whether it covers all of \
            the account's repositories or selected ones, and whether GitHub suspended it.",
        http: HttpBinding::get("/v1/github/installations"),
        capability: Capability::Projects,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let rows = cx.tenant().github_installations().await.map_err(internal)?;
        Ok(GitHubInstallationListing {
            items: rows.into_iter().map(GitHubInstallation::from_row).collect(),
        })
    }
}

/// The installation whose repositories to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitHubInstallationRepositoriesInput {
    /// The installation's identifier in Gremlet.
    pub installation_id: GitHubInstallationId,
}

/// A repository an installation reaches.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GitHubRepository {
    /// GitHub's id of the repository.
    pub github_repository_id: i64,
    /// owner/name.
    pub full_name: String,
    /// The URL to attach it to a project with.
    pub remote_url: String,
    /// Its default branch.
    pub default_branch: String,
    /// Whether it is private.
    pub private: bool,
}

/// The repositories an installation reaches.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GitHubRepositoryListing {
    /// As GitHub lists them, at most a thousand.
    pub items: Vec<GitHubRepository>,
}

pub struct GitHubInstallationRepositories;

impl Operation for GitHubInstallationRepositories {
    type Input = GitHubInstallationRepositoriesInput;
    type Output = GitHubRepositoryListing;

    const DEF: OperationDef = OperationDef {
        name: "github_installation.repositories",
        summary: "List the repositories a GitHub installation reaches",
        description: "Lists the repositories one of the organization's installations of the \
            GitHub App reaches, with the URL to attach each to a project. Asks GitHub each \
            time.",
        http: HttpBinding::get("/v1/github/installations/repositories"),
        capability: Capability::Projects,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"installation_id": "ghin_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let installation = cx
            .tenant()
            .github_installation(input.installation_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no such GitHub installation"))?;
        let github = cx.github()?.clone();
        let app = github
            .app()
            .await?
            .ok_or_else(|| Error::invalid_input("the instance has no GitHub App yet"))?;
        let repositories = github
            .client()
            .installation_repositories(&app.key, installation.installation_id)
            .await
            .map_err(|error| Error::invalid_input(format!("GitHub refused: {error}")))?;
        let web = github.urls().web.clone();
        Ok(GitHubRepositoryListing {
            items: repositories
                .into_iter()
                .map(|repository| GitHubRepository {
                    github_repository_id: repository.id,
                    remote_url: web
                        .join(&format!("{}.git", repository.full_name))
                        .map_or(repository.clone_url, String::from),
                    full_name: repository.full_name,
                    default_branch: repository.default_branch,
                    private: repository.private,
                })
                .collect(),
        })
    }
}
