use gremlet_core::Result;
use gremlet_core::id::OrganizationId;
use gremlet_core::timestamp::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::{
    Capability, Cx, Decision, Effect, Exposure, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;

/// An organization: the tenant that owns teams, projects, issues, and workers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Organization {
    /// The organization's identifier.
    pub id: OrganizationId,
    /// A URL-safe name, unique on the instance.
    pub slug: String,
    /// The display name.
    pub name: String,
    /// The prefix of the organization's issue keys, as in `GRM-12`.
    pub issue_prefix: String,
    /// When the organization was created.
    pub created_at: Timestamp,
}

/// No input: the organization is the one the call is made in.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrganizationGetInput {}

pub struct OrganizationGet;

impl Operation for OrganizationGet {
    type Input = OrganizationGetInput;
    type Output = Organization;

    const DEF: OperationDef = OperationDef {
        name: "organization.get",
        summary: "Get the current organization",
        description: "Returns the organization this call is made in: its name, its slug, and the prefix of its issue keys.",
        http: HttpBinding::get("/v1/organization"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let row = cx
            .tenant()
            .organization()
            .await
            .map_err(internal)?
            .ok_or_else(|| internal("the tenant's organization row is not visible"))?;
        Ok(Organization {
            id: OrganizationId::from_uuid(row.id),
            slug: row.slug,
            name: row.name,
            issue_prefix: row.issue_prefix,
            created_at: row.created_at.into(),
        })
    }
}
