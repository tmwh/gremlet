//! Domain vocabularies shared by the database, the operations, and the API.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} {value:?}")]
pub struct UnknownValue {
    kind: &'static str,
    value: String,
}

macro_rules! vocabulary {
    ($(#[$doc:meta])* $name:ident, $kind:literal { $($(#[$vdoc:meta])* $variant:ident => $text:literal,)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vdoc])* $variant,)+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = UnknownValue;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                match text {
                    $($text => Ok(Self::$variant),)+
                    _ => Err(UnknownValue { kind: $kind, value: text.to_owned() }),
                }
            }
        }
    };
}

vocabulary!(
    /// A member's role in an organization.
    Role, "role" {
        /// Owns the organization: everything an admin can do, and transferring ownership.
        Owner => "owner",
        /// Administers the organization: members, settings, and every project and team.
        Admin => "admin",
        /// Works in the organization within the projects and teams they can see.
        Member => "member",
    }
);

vocabulary!(
    /// The kind of client a session belongs to (section 10.1).
    ClientKind, "client kind" {
        /// The web app: the session lives in the `__Host-gremlet_session` cookie.
        Web => "web",
        /// The command-line client: a bearer token.
        Cli => "cli",
        /// The desktop and mobile apps: a bearer token kept in the system keychain.
        Native => "native",
    }
);

vocabulary!(
    /// Where an issue is in its life (ISS-8).
    IssueStatus, "issue status" {
        /// Worth keeping, not planned.
        Backlog => "backlog",
        /// Planned, not started.
        Todo => "todo",
        /// Being worked on.
        InProgress => "in_progress",
        /// A deliverable waits for review.
        InReview => "in_review",
        /// Waits on a person's decision, answer, or action.
        NeedsYou => "needs_you",
        /// Cannot move until something else happens.
        Blocked => "blocked",
        /// Finished.
        Done => "done",
        /// Dropped.
        Canceled => "canceled",
    }
);

vocabulary!(
    /// How urgent an issue is. A team's queue is ordered by it (TEAM-7).
    IssuePriority, "issue priority" {
        /// No priority set.
        None => "none",
        /// Can wait.
        Low => "low",
        /// Normal.
        Medium => "medium",
        /// Next up.
        High => "high",
        /// Blocks people now.
        Urgent => "urgent",
    }
);

vocabulary!(
    /// Whether a worker can take work (architecture section 4.6).
    WorkerStatus, "worker status" {
        /// Connected to the platform.
        Online => "online",
        /// Not connected: never connected, disconnected, or silent for too long.
        Offline => "offline",
        /// Revoked: never accepted again.
        Revoked => "revoked",
    }
);

vocabulary!(
    /// Whether a worker takes new runs, as its host set it (section 12.5).
    WorkerAvailability, "worker availability" {
        /// Takes new runs.
        Accepting => "accepting",
        /// Paused by its host: no new runs; the current ones continue.
        Paused => "paused",
        /// Draining: no new runs, and the worker stops once the current ones end.
        Draining => "draining",
    }
);

vocabulary!(
    /// The surface a call arrived through, recorded in the audit log.
    Via, "surface" {
        /// The web app or another first-party client.
        Ui => "ui",
        /// The REST API.
        Api => "api",
        /// The remote MCP server.
        McpRemote => "mcp_remote",
        /// The toolset injected into a harness session.
        McpInjected => "mcp_injected",
        /// A routine.
        Routine => "routine",
        /// The platform itself.
        System => "system",
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_matches_serde() {
        for status in IssueStatus::ALL {
            let json = serde_json::to_value(status).expect("serializes");
            assert_eq!(json, serde_json::Value::from(status.as_str()));
            assert_eq!(status.as_str().parse::<IssueStatus>(), Ok(*status));
        }
        for via in Via::ALL {
            let json = serde_json::to_value(via).expect("serializes");
            assert_eq!(json, serde_json::Value::from(via.as_str()));
        }
        assert!("open".parse::<IssueStatus>().is_err());
    }
}
