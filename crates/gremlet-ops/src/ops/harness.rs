//! What each harness offers a screen (AGT-23, D69): the facts the platform decides per harness,
//! so a control can follow them instead of assuming them. A team may set the size at which its
//! harness compacts the conversation only where the harness takes one, and the settings screen
//! asks this read rather than carrying its own table.

use gremlet_core::Result;
use gremlet_core::model::Harness;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::{
    Capability, Cx, Decision, Effect, Exposure, HttpBinding, Operation, OperationDef,
};

/// One harness the platform drives, and what it offers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HarnessOffering {
    /// The harness.
    pub harness: Harness,
    /// Whether a team may set the size at which this harness compacts its conversation. Where it
    /// is false the harness keeps its own, and a screen offers no control.
    pub compaction_threshold: bool,
}

/// Every harness the platform drives.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HarnessOfferings {
    /// One entry per harness, in the order the platform lists them.
    pub items: Vec<HarnessOffering>,
}

/// The read takes no input: every harness the platform drives is listed.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HarnessListInput {}

pub struct HarnessList;

impl Operation for HarnessList {
    type Input = HarnessListInput;
    type Output = HarnessOfferings;

    const DEF: OperationDef = OperationDef {
        name: "harness.list",
        summary: "What each harness offers",
        description: "Reports, for every harness the platform drives, whether a team may set the \
            size at which it compacts its conversation: the fact the platform decides per harness \
            and a settings screen has to branch on. Where it is false the harness keeps its own \
            threshold and no control is offered. It reads no organization's data.",
        http: HttpBinding::get("/v1/harnesses"),
        capability: Capability::Teams,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(_: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        Ok(HarnessOfferings {
            items: Harness::ALL
                .iter()
                .map(|harness| HarnessOffering {
                    harness: *harness,
                    compaction_threshold: harness.compaction_threshold(),
                })
                .collect(),
        })
    }
}
