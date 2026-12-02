//! A repository's files through the instance's GitHub App (architecture section 20.3): its
//! default branch, the head of a branch, the entries of a folder, and a file's bytes at a commit, which is how the
//! platform reads a repository's rules from its default branch. Every call takes an
//! installation token that may read the repository's contents, which the caller minted and
//! never stores.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::{Method, StatusCode};
use serde_json::Value;

use crate::github::{GitHub, GitHubError, Secret, message_of};

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    /// `file`, `dir`, `symlink`, or `submodule`.
    pub kind: String,
    pub size: u64,
}

impl GitHub {
    /// A GET for `path`; none when GitHub has nothing there.
    async fn get_found(&self, token: &Secret, path: &str) -> Result<Option<Value>, GitHubError> {
        let response = self
            .api(Method::GET, path)?
            .bearer_auth(token.expose())
            .send()
            .await
            .map_err(|error| GitHubError::Transport(error.without_url().to_string()))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|error| GitHubError::Transport(error.without_url().to_string()))?;
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(GitHubError::Status {
                status: status.as_u16(),
                message: message_of(status, &bytes),
            });
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| GitHubError::Malformed("the response body"))
    }

    /// The branch GitHub names as the repository's default; none when it names none.
    pub async fn default_branch(
        &self,
        token: &Secret,
        repository: &str,
    ) -> Result<Option<String>, GitHubError> {
        let answer = self
            .get_found(token, &format!("repos/{repository}"))
            .await?;
        Ok(answer.and_then(|answer| answer["default_branch"].as_str().map(str::to_owned)))
    }

    /// The commit at the head of `branch`; none when the branch does not exist.
    pub async fn branch_head(
        &self,
        token: &Secret,
        repository: &str,
        branch: &str,
    ) -> Result<Option<String>, GitHubError> {
        let Some(answer) = self
            .get_found(token, &format!("repos/{repository}/branches/{branch}"))
            .await?
        else {
            return Ok(None);
        };
        answer["commit"]["sha"]
            .as_str()
            .map(|sha| Some(sha.to_owned()))
            .ok_or(GitHubError::Malformed("the branch"))
    }

    /// The entries of the folder `path` at `commit`; none when there is no such folder.
    pub async fn folder(
        &self,
        token: &Secret,
        repository: &str,
        path: &str,
        commit: &str,
    ) -> Result<Vec<Entry>, GitHubError> {
        let answer = self
            .get_found(
                token,
                &format!("repos/{repository}/contents/{path}?ref={commit}"),
            )
            .await?;
        let Some(Value::Array(entries)) = answer else {
            return Ok(Vec::new());
        };
        entries
            .iter()
            .map(|entry| {
                Some(Entry {
                    name: entry["name"].as_str()?.to_owned(),
                    path: entry["path"].as_str()?.to_owned(),
                    kind: entry["type"].as_str()?.to_owned(),
                    size: entry["size"].as_u64().unwrap_or_default(),
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(GitHubError::Malformed("the folder's entries"))
    }

    /// The bytes of the file `path` at `commit`; none when there is no such file.
    pub async fn file(
        &self,
        token: &Secret,
        repository: &str,
        path: &str,
        commit: &str,
    ) -> Result<Option<Vec<u8>>, GitHubError> {
        let Some(answer) = self
            .get_found(
                token,
                &format!("repos/{repository}/contents/{path}?ref={commit}"),
            )
            .await?
        else {
            return Ok(None);
        };
        if answer["type"] != "file" || answer["encoding"] != "base64" {
            return Err(GitHubError::Malformed("the file"));
        }
        let content: String = answer["content"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        STANDARD
            .decode(content)
            .map(Some)
            .map_err(|_| GitHubError::Malformed("the file's content"))
    }
}
