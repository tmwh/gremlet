//! Who is calling (architecture section 9.2).

use crate::id::{MemberId, OrganizationId, UserId};
use crate::model::Role;

/// The principal of a call. Teams and the system join with runs and reconcilers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    /// A person, acting through a session or a token, in one organization.
    Member {
        org_id: OrganizationId,
        member_id: MemberId,
        user_id: UserId,
        role: Role,
    },
}

impl Principal {
    /// The organization every call of this principal is confined to.
    pub fn org_id(&self) -> OrganizationId {
        match self {
            Self::Member { org_id, .. } => *org_id,
        }
    }
}
