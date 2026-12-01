//! Who is calling (architecture section 9.2).

use crate::id::{AgentId, IssueId, MemberId, OrganizationId, RunId, TeamId, UserId};
use crate::model::Role;

/// The principal of a call. The system joins with reconcilers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    /// A person, acting through a session or a token, in one organization.
    Member {
        org_id: OrganizationId,
        member_id: MemberId,
        user_id: UserId,
        role: Role,
    },
    /// An agent of a team in one run, acting for the run's responsible member. What it may do
    /// is the team's grants intersected with that member's permission, and only while the
    /// attempt it called from is the run's live one.
    Team(Box<TeamCaller>),
}

/// The agent behind a toolset call, the run it came from, and the member the team acts for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamCaller {
    pub org_id: OrganizationId,
    pub team_id: TeamId,
    /// The agent of the roster that made the call: the lead, or a subagent where the harness
    /// attributes the call to one (section 9.3).
    pub agent_id: AgentId,
    /// The agent's handle, as the audit row names it.
    pub agent: String,
    pub lead: bool,
    /// Toolset tools the roster grants this agent beyond its default audience (TEAM-3).
    pub extra_tools: Vec<String>,
    pub run_id: RunId,
    pub attempt: u32,
    pub issue_id: IssueId,
    /// The run's responsible member, whose permission bounds the team.
    pub member_id: MemberId,
    /// That member's role.
    pub role: Role,
}

impl Principal {
    /// The organization every call of this principal is confined to.
    pub fn org_id(&self) -> OrganizationId {
        match self {
            Self::Member { org_id, .. } => *org_id,
            Self::Team(caller) => caller.org_id,
        }
    }

    /// The member who calls, or the member a team acts for.
    pub fn member_id(&self) -> MemberId {
        match self {
            Self::Member { member_id, .. } => *member_id,
            Self::Team(caller) => caller.member_id,
        }
    }

    /// The role that bounds the call: the member's own, or that of the member a team acts for.
    pub fn role(&self) -> Role {
        match self {
            Self::Member { role, .. } => *role,
            Self::Team(caller) => caller.role,
        }
    }

    /// The team agent behind the call, when a team calls.
    pub fn team(&self) -> Option<&TeamCaller> {
        match self {
            Self::Member { .. } => None,
            Self::Team(caller) => Some(caller),
        }
    }
}
