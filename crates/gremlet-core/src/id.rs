//! Typed identifiers (ADR-0024): UUIDv7 in storage, `<prefix>_<32 hex digits>` in the API.
//! Parsing checks the prefix, so a run id passed where an issue id is expected is rejected.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("expected an identifier of the form {prefix}_<32 lowercase hex digits>")]
pub struct ParseIdError {
    prefix: &'static str,
}

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident, $prefix:literal, $description:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Uuid);

        impl $name {
            pub const PREFIX: &'static str = $prefix;

            /// A new identifier, ordered by creation time.
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub const fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            pub const fn uuid(self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}_{}", $prefix, self.0.simple())
            }
        }

        impl FromStr for $name {
            type Err = ParseIdError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let error = ParseIdError { prefix: $prefix };
                let hex = text
                    .strip_prefix(concat!($prefix, "_"))
                    .filter(|hex| {
                        hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    })
                    .ok_or_else(|| error.clone())?;
                Uuid::try_parse(hex).map(Self).map_err(|_| error)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = Cow::<str>::deserialize(deserializer)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }

        impl schemars::JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed(stringify!($name))
            }

            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::json_schema!({
                    "description": $description,
                    "type": "string",
                    "pattern": concat!("^", $prefix, "_[0-9a-f]{32}$"),
                    "examples": [concat!($prefix, "_019ad6a0c3e47b2a9f1d5e8c4b7a6d30")],
                })
            }
        }
    };
}

id_type!(
    /// An organization: the tenant.
    OrganizationId,
    "org",
    "An organization's identifier."
);
id_type!(
    /// A person on the instance.
    UserId,
    "usr",
    "A person's identifier on the instance."
);
id_type!(
    /// A person's membership in one organization.
    MemberId,
    "mem",
    "A member's identifier: one person in one organization."
);
id_type!(
    /// A machine that runs agents for an organization (section 4.2).
    WorkerId,
    "wkr",
    "A worker's identifier."
);
id_type!(
    /// The settings of a named pool of workers (section 7.5).
    WorkerPoolId,
    "wpl",
    "A worker pool's identifier."
);
id_type!(
    /// A signed-in client session.
    SessionId,
    "ses",
    "A session's identifier."
);
id_type!(
    /// A token that registers machines as workers without a person (section 4.2).
    EnrollmentTokenId,
    "enr",
    "An enrollment token's identifier."
);
id_type!(
    /// A member's personal access token (section 10.1).
    ApiTokenId,
    "tok",
    "A personal access token's identifier. Not the token."
);
id_type!(
    /// A connected app or CLI sign-in: one family of OAuth tokens (section 10.1).
    OAuthAuthorizationId,
    "oau",
    "A connected app's or CLI sign-in's identifier. Not a token."
);
id_type!(
    /// An MCP client's request for access, waiting for a person's consent (section 9.4).
    AuthorizationRequestId,
    "oar",
    "An authorization request's identifier. Not a code."
);
id_type!(
    /// A named value given to runs as an environment variable (section 10.5).
    SecretId,
    "sec",
    "A secret's identifier. Not its value."
);
id_type!(
    /// An issue.
    IssueId,
    "iss",
    "An issue's identifier."
);
id_type!(
    /// A comment on an issue.
    CommentId,
    "cmt",
    "A comment's identifier."
);
id_type!(
    /// A team's session of an issue: the harness's memory of it (section 6.1).
    TeamSessionId,
    "tsn",
    "A team session's identifier."
);
id_type!(
    /// The lead or one subagent instance within a team session.
    SessionAgentId,
    "sga",
    "A session agent's identifier."
);
id_type!(
    /// A file attached to an issue or a comment.
    AttachmentId,
    "att",
    "An attachment's identifier."
);
id_type!(
    /// A project: the unit that holds repositories, teams, and issues (section 8.4).
    ProjectId,
    "prj",
    "A project's identifier."
);
id_type!(
    /// A repository attached to a project.
    ProjectRepositoryId,
    "rep",
    "A project repository's identifier."
);
id_type!(
    /// A pull request on GitHub that an issue owns (section 14.3).
    PullRequestId,
    "pr",
    "A pull request's identifier."
);
id_type!(
    /// A team: a lead and a roster on one harness, in one project.
    TeamId,
    "team",
    "A team's identifier."
);
id_type!(
    /// A lead or a subagent of a team.
    AgentId,
    "agt",
    "An agent's identifier."
);
id_type!(
    /// A worker's login for one harness (D67, section 10.4).
    AccountId,
    "acct",
    "A worker login's identifier."
);
id_type!(
    /// An installation of the instance's GitHub App that an organization connected (section 14.2).
    GitHubInstallationId,
    "ghin",
    "A GitHub installation's identifier."
);
id_type!(
    /// The organization's API key for one harness (D67, section 10.4).
    OrganizationKeyId,
    "okey",
    "An organization key's identifier."
);
id_type!(
    /// A terminal on a worker: one login's sign-in command (section 10.4), or a shell in an
    /// issue's workspace (section 7.8).
    TerminalId,
    "term",
    "A terminal's identifier."
);
id_type!(
    /// Something a team or a person submits on an issue for review (NCW-2).
    DeliverableId,
    "dlv",
    "A deliverable's identifier."
);
id_type!(
    /// A person's decision on a deliverable.
    DeliverableReviewId,
    "dlr",
    "A deliverable review's identifier."
);
id_type!(
    /// One card in a member's inbox (NTF-1).
    NotificationId,
    "ntf",
    "A notification's identifier."
);
id_type!(
    /// A browser or device a member receives web push on (section 12.3).
    PushSubscriptionId,
    "psub",
    "A push subscription's identifier."
);

id_type!(
    /// One execution of a team on an issue (section 5.1).
    RunId,
    "run",
    "A run's identifier."
);
id_type!(
    /// Something that happened which an issue's team should react to (section 5.2).
    TriggerId,
    "trg",
    "A trigger's identifier."
);
id_type!(
    /// What a waiting issue waits for (section 5.8).
    WaitId,
    "wait",
    "A wait's identifier."
);
id_type!(
    /// A stop or pause on an organization, a project, a team, or an issue (section 5.7).
    HoldId,
    "hold",
    "A hold's identifier."
);
id_type!(
    /// A move of a team or an issue to another worker (section 6.6).
    RelocationId,
    "rel",
    "A move's identifier."
);
id_type!(
    /// A stored copy of a workspace's uncommitted work (section 6.5).
    CheckpointId,
    "ckp",
    "A workspace checkpoint's identifier."
);

id_type!(
    /// A rule, skill, or memory entry: one addressed piece of context (section 20.1).
    RuleId,
    "rule",
    "A rule's identifier."
);

id_type!(
    /// A question, a secret, or a manual step a team asks a person (ISS-9).
    AskId,
    "ask",
    "An ask's identifier."
);

id_type!(
    /// A stored call that runs once a person approves it (GOV-3, section 9.12).
    ApprovalId,
    "apr",
    "An approval's identifier."
);

id_type!(
    /// A limit on what a scope may use in a period (GOV-1, section 13.2).
    BudgetId,
    "bud",
    "A budget's identifier."
);

id_type!(
    /// An organization's price for one model, for the estimated cost (section 13.1).
    ModelPriceId,
    "mprc",
    "A model price's identifier."
);

id_type!(
    /// The hiring limits of the organization, a project, or a team (ORG-13, section 9.11).
    HiringPolicyId,
    "hpol",
    "A hiring policy's identifier."
);

id_type!(
    /// A managing team's request to hire a child team from its template (ORG-15).
    HireRequestId,
    "hire",
    "A hire request's identifier."
);

id_type!(
    /// The Drive of the organization, a project, a team, or a member (DRV-1).
    DriveId,
    "drv",
    "A Drive's identifier."
);

id_type!(
    /// A file in a Drive, with every version it has had.
    DriveFileId,
    "dfl",
    "A Drive file's identifier."
);

id_type!(
    /// One version of a Drive file. It never changes.
    DriveFileVersionId,
    "dfv",
    "A Drive file version's identifier."
);

id_type!(
    /// A link that lets one person join an organization with a role (IAM-2).
    InvitationId,
    "inv",
    "An invitation's identifier."
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        let id = IssueId::new();
        let text = id.to_string();
        assert!(text.starts_with("iss_"));
        assert_eq!(text.len(), 36);
        assert_eq!(text.parse::<IssueId>(), Ok(id));
    }

    #[test]
    fn rejects_another_prefix() {
        let member = MemberId::new().to_string();
        assert!(member.parse::<IssueId>().is_err());
        assert!("iss_".parse::<IssueId>().is_err());
        assert!(
            "iss_019AD6A0C3E47B2A9F1D5E8C4B7A6D30"
                .parse::<IssueId>()
                .is_err()
        );
    }

    #[test]
    fn serializes_as_a_string() {
        let id = OrganizationId::new();
        let json = serde_json::to_string(&id).expect("serializes");
        assert_eq!(json, format!("\"{id}\""));
        assert_eq!(
            serde_json::from_str::<OrganizationId>(&json).expect("parses"),
            id
        );
        assert!(serde_json::from_str::<OrganizationId>("\"usr_0\"").is_err());
    }
}
