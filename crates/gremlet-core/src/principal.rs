//! Who is calling (architecture section 9.2).

use crate::id::{AgentId, IssueId, MemberId, OrganizationId, ProjectId, RunId, TeamId, UserId};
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
    /// comes from the team's own grants, never from that member's role, and only while the
    /// attempt it called from is the run's live one; what it reads is the team's own sight,
    /// never the member's private reach.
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
    /// The run's responsible member, whom the team acts for and whose rules, secrets, and
    /// workers the run still uses. Their role and private reach do not bound the team.
    pub member_id: MemberId,
    /// The capability groups the team holds: the defaults, its repository access, and its grants.
    pub groups: Vec<String>,
    /// The private projects the team reads, beside organization-visible ones: its own and those
    /// of the teams above it.
    pub projects: Vec<ProjectId>,
    /// The private teams it reads: itself and the teams above it.
    pub teams: Vec<TeamId>,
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

    /// The role that bounds the call: the member's own, and a member's for a team, which holds
    /// no person's role and manages only through its own grants.
    pub fn role(&self) -> Role {
        match self {
            Self::Member { role, .. } => *role,
            Self::Team(_) => Role::Member,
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
