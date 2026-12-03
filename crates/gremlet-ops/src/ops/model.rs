//! The model catalogue (AGT-6): what a team's harness can be asked for, and which parts of a
//! model the platform checks before a run. The roster reads it so that it offers what is
//! checked and says plainly what is not, instead of promising a list of models no credential
//! publishes.

use gremlet_core::Result;
use gremlet_core::model::Harness;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::models::{Catalogue, catalogue, policy};
use crate::operation::{
    Capability, Cx, Decision, Effect, Exposure, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;

/// The harness to ask about.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelCatalogueInput {
    /// The harness, such as oh_my_pi.
    pub harness: Harness,
}

pub struct ModelCatalogue;

impl Operation for ModelCatalogue {
    type Input = ModelCatalogueInput;
    type Output = Catalogue;

    const DEF: OperationDef = OperationDef {
        name: "model.catalogue",
        summary: "What a harness can be asked for",
        description: "Reports how a model is written for the harness, the providers the \
            organization's key can serve for it, and which parts of a model Gremlet checks: the \
            provider, never the model or the effort, because a credential does not publish the \
            models it can run, and the organization's own allow and deny lists. Whatever a \
            model's name does not say is caught at launch, where a run whose harness reports \
            another model is stopped.",
        http: HttpBinding::get("/v1/harnesses/{harness}/models"),
        capability: Capability::Teams,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"harness": "oh_my_pi"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let models = policy(&cx.tenant().model_policy().await.map_err(internal)?)?;
        Ok(catalogue(input.harness, models))
    }
}
