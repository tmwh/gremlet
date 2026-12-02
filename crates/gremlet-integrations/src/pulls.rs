//! Pull requests through the instance's GitHub App (GIT-3, MCP-9; architecture sections 14.3
//! and 14.4): opening and editing one, its state with conditional requests, its checks and
//! commit statuses, a failed job's log, its comments and review threads, and merging. Every call
//! takes an installation token for the repository, which the caller minted and never stores.

use reqwest::{Method, RequestBuilder, StatusCode, header};
use serde::Serialize;
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::github::{GitHub, GitHubError, Secret, message_of};

/// The most of a job's log read from GitHub; the tail is kept.
const LOG_MAX_BYTES: usize = 8 * 1024 * 1024;

/// What an installation token for pull request work may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PullAccess {
    /// Read pull requests, checks, statuses, job logs, and comments.
    Read,
    /// Also open, edit, and comment on pull requests.
    Write,
    /// Also merge, which writes the repository's contents.
    Merge,
    /// Read the repository's files, for its rules (section 20.3).
    ReadContents,
}

impl PullAccess {
    /// The permissions to ask GitHub for.
    pub fn permissions(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Read => &[
                ("pull_requests", "read"),
                ("checks", "read"),
                ("statuses", "read"),
                ("actions", "read"),
                ("issues", "read"),
            ],
            Self::Write => &[
                ("pull_requests", "write"),
                ("checks", "read"),
                ("statuses", "read"),
                ("actions", "read"),
                ("issues", "read"),
            ],
            Self::Merge => &[("pull_requests", "write"), ("contents", "write")],
            Self::ReadContents => &[("contents", "read")],
        }
    }
}

/// An answer to a conditional request: unchanged since the ETag, or the value and its ETag.
#[derive(Debug, Clone, PartialEq)]
pub enum Conditional<T> {
    NotModified,
    Fresh { value: T, etag: Option<String> },
}

/// A pull request as GitHub has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pull {
    pub number: i64,
    pub node_id: String,
    pub url: String,
    pub title: String,
    pub body: String,
    pub head_ref: String,
    pub head_sha: String,
    pub base_ref: String,
    /// open, closed, or merged.
    pub state: String,
    pub draft: bool,
    /// GitHub's mergeable state, such as clean, dirty, or blocked; unknown while it computes.
    pub mergeable_state: String,
    pub merged_at: Option<String>,
    pub labels: Vec<String>,
    pub requested_reviewers: Vec<String>,
    pub author: String,
}

/// What to open.
#[derive(Debug, Clone)]
pub struct NewPull<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub head: &'a str,
    pub base: &'a str,
    pub draft: bool,
}

/// What to change; None leaves a field.
#[derive(Debug, Clone, Default)]
pub struct PullChanges<'a> {
    pub title: Option<&'a str>,
    pub body: Option<&'a str>,
    pub base: Option<&'a str>,
    /// open or closed.
    pub state: Option<&'a str>,
}

/// One check of a commit: a check run, or a commit status by its context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: String,
    /// queued, in_progress, or completed.
    pub status: String,
    /// success, failure, neutral, cancelled, skipped, timed_out, action_required, or stale,
    /// once completed.
    pub conclusion: Option<String>,
    /// The check run's id, which is the job's id for GitHub Actions. None for a commit status.
    pub job_id: Option<i64>,
    pub url: String,
}

/// A comment on a pull request: in its conversation, or on a line of its diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PullComment {
    pub id: i64,
    /// conversation, review_comment, or review.
    pub kind: String,
    pub author: String,
    /// How GitHub relates the author to the repository: OWNER, MEMBER, COLLABORATOR,
    /// CONTRIBUTOR, FIRST_TIME_CONTRIBUTOR, FIRST_TIMER, MANNEQUIN, or NONE.
    pub author_association: String,
    pub body: String,
    pub created_at: String,
    pub path: Option<String>,
    pub line: Option<i64>,
    pub in_reply_to: Option<i64>,
    /// For a review: approved, changes_requested, commented, or dismissed.
    pub review_state: Option<String>,
}

/// A review thread on the diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewThread {
    pub id: String,
    pub resolved: bool,
    pub comment_ids: Vec<i64>,
}

fn repo_path(repository: &str, rest: &str) -> String {
    format!("repos/{repository}/{rest}")
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// A pull request from GitHub's JSON.
pub fn pull_of(body: &Value) -> Option<Pull> {
    let merged = !body["merged_at"].is_null() || body["merged"].as_bool() == Some(true);
    let state = match body["state"].as_str()? {
        _ if merged => "merged",
        "open" => "open",
        _ => "closed",
    };
    Some(Pull {
        number: body["number"].as_i64()?,
        node_id: string(&body["node_id"]),
        url: body["html_url"].as_str()?.to_owned(),
        title: string(&body["title"]),
        body: string(&body["body"]),
        head_ref: string(&body["head"]["ref"]),
        head_sha: body["head"]["sha"].as_str()?.to_owned(),
        base_ref: string(&body["base"]["ref"]),
        state: state.to_owned(),
        draft: body["draft"].as_bool().unwrap_or(false),
        mergeable_state: body["mergeable_state"]
            .as_str()
            .unwrap_or("unknown")
            .to_owned(),
        merged_at: body["merged_at"].as_str().map(str::to_owned),
        labels: body["labels"]
            .as_array()
            .map(|labels| labels.iter().map(|l| string(&l["name"])).collect())
            .unwrap_or_default(),
        requested_reviewers: body["requested_reviewers"]
            .as_array()
            .map(|users| users.iter().map(|u| string(&u["login"])).collect())
            .unwrap_or_default(),
        author: string(&body["user"]["login"]),
    })
}

impl GitHub {
    fn authed(
        &self,
        method: Method,
        path: &str,
        token: &Secret,
    ) -> Result<RequestBuilder, GitHubError> {
        Ok(self.api(method, path)?.bearer_auth(token.expose()))
    }

    fn json(request: RequestBuilder, body: &Value) -> RequestBuilder {
        request
            .header("Content-Type", "application/json")
            .body(body.to_string())
    }

    /// A GET with If-None-Match.
    async fn conditional(
        &self,
        request: RequestBuilder,
        etag: Option<&str>,
    ) -> Result<Conditional<Value>, GitHubError> {
        let request = match etag {
            Some(etag) => request.header(header::IF_NONE_MATCH, etag),
            None => request,
        };
        let response = request
            .send()
            .await
            .map_err(|error| GitHubError::Transport(error.without_url().to_string()))?;
        let status = response.status();
        if status == StatusCode::NOT_MODIFIED {
            return Ok(Conditional::NotModified);
        }
        let etag = response
            .headers()
            .get(header::ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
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
        let value = serde_json::from_slice(&bytes)
            .map_err(|_| GitHubError::Malformed("the response body"))?;
        Ok(Conditional::Fresh { value, etag })
    }

    pub async fn create_pull(
        &self,
        token: &Secret,
        repository: &str,
        new: &NewPull<'_>,
    ) -> Result<Pull, GitHubError> {
        let request = self.authed(Method::POST, &repo_path(repository, "pulls"), token)?;
        let body = json!({
            "title": new.title, "body": new.body, "head": new.head, "base": new.base,
            "draft": new.draft,
        });
        let answer: Value = self.send(Self::json(request, &body)).await?;
        pull_of(&answer).ok_or(GitHubError::Malformed("the pull request"))
    }

    pub async fn pull(
        &self,
        token: &Secret,
        repository: &str,
        number: i64,
        etag: Option<&str>,
    ) -> Result<Conditional<Pull>, GitHubError> {
        let request = self.authed(
            Method::GET,
            &repo_path(repository, &format!("pulls/{number}")),
            token,
        )?;
        Ok(match self.conditional(request, etag).await? {
            Conditional::NotModified => Conditional::NotModified,
            Conditional::Fresh { value, etag } => Conditional::Fresh {
                value: pull_of(&value).ok_or(GitHubError::Malformed("the pull request"))?,
                etag,
            },
        })
    }

    pub async fn update_pull(
        &self,
        token: &Secret,
        repository: &str,
        number: i64,
        changes: &PullChanges<'_>,
    ) -> Result<Pull, GitHubError> {
        let mut body = json!({});
        for (key, value) in [
            ("title", changes.title),
            ("body", changes.body),
            ("base", changes.base),
            ("state", changes.state),
        ] {
            if let Some(value) = value {
                body[key] = json!(value);
            }
        }
        let request = self.authed(
            Method::PATCH,
            &repo_path(repository, &format!("pulls/{number}")),
            token,
        )?;
        let answer: Value = self.send(Self::json(request, &body)).await?;
        pull_of(&answer).ok_or(GitHubError::Malformed("the pull request"))
    }

    /// Replaces the pull request's labels.
    pub async fn set_labels(
        &self,
        token: &Secret,
        repository: &str,
        number: i64,
        labels: &[String],
    ) -> Result<(), GitHubError> {
        let request = self.authed(
            Method::PUT,
            &repo_path(repository, &format!("issues/{number}/labels")),
            token,
        )?;
        let _: Value = self
            .send(Self::json(request, &json!({ "labels": labels })))
            .await?;
        Ok(())
    }

    pub async fn request_reviewers(
        &self,
        token: &Secret,
        repository: &str,
        number: i64,
        reviewers: &[String],
    ) -> Result<(), GitHubError> {
        let request = self.authed(
            Method::POST,
            &repo_path(repository, &format!("pulls/{number}/requested_reviewers")),
            token,
        )?;
        let _: Value = self
            .send(Self::json(request, &json!({ "reviewers": reviewers })))
            .await?;
        Ok(())
    }

    /// The check runs of a commit, at most a hundred.
    pub async fn check_runs(
        &self,
        token: &Secret,
        repository: &str,
        sha: &str,
        etag: Option<&str>,
    ) -> Result<Conditional<Vec<Check>>, GitHubError> {
        let request = self.authed(
            Method::GET,
            &repo_path(
                repository,
                &format!("commits/{sha}/check-runs?per_page=100"),
            ),
            token,
        )?;
        Ok(match self.conditional(request, etag).await? {
            Conditional::NotModified => Conditional::NotModified,
            Conditional::Fresh { value, etag } => Conditional::Fresh {
                value: value["check_runs"]
                    .as_array()
                    .ok_or(GitHubError::Malformed("the check runs"))?
                    .iter()
                    .map(|run| Check {
                        name: string(&run["name"]),
                        status: string(&run["status"]),
                        conclusion: run["conclusion"].as_str().map(str::to_owned),
                        job_id: run["id"].as_i64(),
                        url: string(&run["html_url"]),
                    })
                    .collect(),
                etag,
            },
        })
    }

    /// The commit statuses of a commit, the latest per context.
    pub async fn statuses(
        &self,
        token: &Secret,
        repository: &str,
        sha: &str,
        etag: Option<&str>,
    ) -> Result<Conditional<Vec<Check>>, GitHubError> {
        let request = self.authed(
            Method::GET,
            &repo_path(repository, &format!("commits/{sha}/status?per_page=100")),
            token,
        )?;
        Ok(match self.conditional(request, etag).await? {
            Conditional::NotModified => Conditional::NotModified,
            Conditional::Fresh { value, etag } => Conditional::Fresh {
                value: value["statuses"]
                    .as_array()
                    .ok_or(GitHubError::Malformed("the commit statuses"))?
                    .iter()
                    .map(|status| {
                        let state = status["state"].as_str().unwrap_or("pending");
                        Check {
                            name: string(&status["context"]),
                            status: if state == "pending" {
                                "in_progress"
                            } else {
                                "completed"
                            }
                            .to_owned(),
                            conclusion: match state {
                                "pending" => None,
                                "success" => Some("success".to_owned()),
                                _ => Some("failure".to_owned()),
                            },
                            job_id: None,
                            url: string(&status["target_url"]),
                        }
                    })
                    .collect(),
                etag,
            },
        })
    }

    /// The log of a GitHub Actions job as text, its last bytes when it is long.
    pub async fn job_log(
        &self,
        token: &Secret,
        repository: &str,
        job_id: i64,
    ) -> Result<String, GitHubError> {
        let transport =
            |error: reqwest::Error| GitHubError::Transport(error.without_url().to_string());
        let response = self
            .authed(
                Method::GET,
                &repo_path(repository, &format!("actions/jobs/{job_id}/logs")),
                token,
            )?
            .send()
            .await
            .map_err(transport)?;
        let status = response.status();
        let response = if status.is_redirection() {
            let location = response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or(GitHubError::Malformed("the log's location"))?
                .to_owned();
            self.plain_get(&location).await?
        } else {
            response
        };
        let status = response.status();
        let bytes = response.bytes().await.map_err(transport)?;
        if !status.is_success() {
            return Err(GitHubError::Status {
                status: status.as_u16(),
                message: message_of(status, &bytes),
            });
        }
        let start = bytes.len().saturating_sub(LOG_MAX_BYTES);
        Ok(String::from_utf8_lossy(&bytes[start..]).into_owned())
    }

    /// The conversation, the review comments, and the reviews of a pull request, oldest first.
    pub async fn pull_comments(
        &self,
        token: &Secret,
        repository: &str,
        number: i64,
    ) -> Result<Vec<PullComment>, GitHubError> {
        let mut comments = Vec::new();
        let conversation: Value = self
            .send(self.authed(
                Method::GET,
                &repo_path(
                    repository,
                    &format!("issues/{number}/comments?per_page=100"),
                ),
                token,
            )?)
            .await?;
        for comment in conversation.as_array().into_iter().flatten() {
            comments.push(PullComment {
                id: comment["id"].as_i64().unwrap_or_default(),
                kind: "conversation".to_owned(),
                author: string(&comment["user"]["login"]),
                author_association: string(&comment["author_association"]),
                body: string(&comment["body"]),
                created_at: string(&comment["created_at"]),
                path: None,
                line: None,
                in_reply_to: None,
                review_state: None,
            });
        }
        let on_diff: Value = self
            .send(self.authed(
                Method::GET,
                &repo_path(repository, &format!("pulls/{number}/comments?per_page=100")),
                token,
            )?)
            .await?;
        for comment in on_diff.as_array().into_iter().flatten() {
            comments.push(PullComment {
                id: comment["id"].as_i64().unwrap_or_default(),
                kind: "review_comment".to_owned(),
                author: string(&comment["user"]["login"]),
                author_association: string(&comment["author_association"]),
                body: string(&comment["body"]),
                created_at: string(&comment["created_at"]),
                path: comment["path"].as_str().map(str::to_owned),
                line: comment["line"].as_i64(),
                in_reply_to: comment["in_reply_to_id"].as_i64(),
                review_state: None,
            });
        }
        let reviews: Value = self
            .send(self.authed(
                Method::GET,
                &repo_path(repository, &format!("pulls/{number}/reviews?per_page=100")),
                token,
            )?)
            .await?;
        for review in reviews.as_array().into_iter().flatten() {
            comments.push(PullComment {
                id: review["id"].as_i64().unwrap_or_default(),
                kind: "review".to_owned(),
                author: string(&review["user"]["login"]),
                author_association: string(&review["author_association"]),
                body: string(&review["body"]),
                created_at: string(&review["submitted_at"]),
                path: None,
                line: None,
                in_reply_to: None,
                review_state: review["state"].as_str().map(str::to_lowercase),
            });
        }
        comments.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        Ok(comments)
    }

    /// Comments in the conversation, or replies in the review thread of `reply_to`.
    pub async fn comment(
        &self,
        token: &Secret,
        repository: &str,
        number: i64,
        body: &str,
        reply_to: Option<i64>,
    ) -> Result<i64, GitHubError> {
        let path = match reply_to {
            Some(id) => format!("pulls/{number}/comments/{id}/replies"),
            None => format!("issues/{number}/comments"),
        };
        let request = self.authed(Method::POST, &repo_path(repository, &path), token)?;
        let answer: Value = self
            .send(Self::json(request, &json!({ "body": body })))
            .await?;
        answer["id"]
            .as_i64()
            .ok_or(GitHubError::Malformed("the comment"))
    }

    /// The review threads of a pull request, at most a hundred.
    pub async fn review_threads(
        &self,
        token: &Secret,
        repository: &str,
        number: i64,
    ) -> Result<Vec<ReviewThread>, GitHubError> {
        let (owner, name) = repository
            .split_once('/')
            .ok_or(GitHubError::Malformed("the repository"))?;
        let query = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads(first:100){nodes{id isResolved comments(first:100){nodes{databaseId}}}}}}}";
        let answer = self
            .graphql(
                token,
                query,
                json!({"owner": owner, "name": name, "number": number}),
            )
            .await?;
        let nodes = answer["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]
            .as_array()
            .ok_or(GitHubError::Malformed("the review threads"))?;
        Ok(nodes
            .iter()
            .map(|thread| ReviewThread {
                id: string(&thread["id"]),
                resolved: thread["isResolved"].as_bool().unwrap_or(false),
                comment_ids: thread["comments"]["nodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|comment| comment["databaseId"].as_i64())
                    .collect(),
            })
            .collect())
    }

    /// Resolves or reopens a review thread.
    pub async fn resolve_thread(
        &self,
        token: &Secret,
        thread_id: &str,
        resolved: bool,
    ) -> Result<(), GitHubError> {
        let query = if resolved {
            "mutation($id:ID!){resolveReviewThread(input:{threadId:$id}){thread{id}}}"
        } else {
            "mutation($id:ID!){unresolveReviewThread(input:{threadId:$id}){thread{id}}}"
        };
        self.graphql(token, query, json!({ "id": thread_id }))
            .await?;
        Ok(())
    }

    /// Marks a pull request as a draft, or as ready for review, by its node id.
    pub async fn set_draft(
        &self,
        token: &Secret,
        node_id: &str,
        draft: bool,
    ) -> Result<(), GitHubError> {
        let query = if draft {
            "mutation($id:ID!){convertPullRequestToDraft(input:{pullRequestId:$id}){pullRequest{id}}}"
        } else {
            "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){pullRequest{id}}}"
        };
        self.graphql(token, query, json!({ "id": node_id })).await?;
        Ok(())
    }

    /// Merges the pull request if its head is still `sha`.
    pub async fn merge_pull(
        &self,
        token: &Secret,
        repository: &str,
        number: i64,
        method: &str,
        sha: &str,
    ) -> Result<String, GitHubError> {
        let request = self.authed(
            Method::PUT,
            &repo_path(repository, &format!("pulls/{number}/merge")),
            token,
        )?;
        let answer: Value = self
            .send(Self::json(
                request,
                &json!({ "merge_method": method, "sha": sha }),
            ))
            .await?;
        answer["sha"]
            .as_str()
            .map(str::to_owned)
            .ok_or(GitHubError::Malformed("the merge"))
    }

    async fn graphql(
        &self,
        token: &Secret,
        query: &str,
        variables: Value,
    ) -> Result<Value, GitHubError> {
        let request = self
            .http()
            .post(self.graphql_url()?)
            .header("Accept", "application/vnd.github+json")
            .bearer_auth(token.expose());
        let answer: Value = self
            .send(Self::json(
                request,
                &json!({ "query": query, "variables": variables }),
            ))
            .await?;
        if let Some(error) = answer["errors"]
            .as_array()
            .and_then(|errors| errors.first())
        {
            return Err(GitHubError::Status {
                status: 422,
                message: error["message"]
                    .as_str()
                    .unwrap_or("the GraphQL request failed")
                    .chars()
                    .take(200)
                    .collect(),
            });
        }
        Ok(answer)
    }
}

/// When a pull request was merged, from GitHub's timestamp.
pub fn parse_time(at: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339).ok()
}
