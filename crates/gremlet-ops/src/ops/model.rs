//! The model catalogue (AGT-6): what a team's harness can be asked for, and which parts of a
//! model the platform checks before a run. The roster reads it so that it offers what is
//! checked and says plainly what is not, instead of promising a list of models no credential
//! publishes.

use gremlet_core::Result;
use gremlet_core::model::Harness;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::models::{Catalogue, catalogue};
use crate::operation::{
    Capability, Cx, Decision, Effect, Exposure, HttpBinding, Operation, OperationDef,
};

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
            models it can run. Whatever a model's name does not say is caught at launch, where a \
            run whose harness reports another model is stopped.",
        http: HttpBinding::get("/v1/harnesses/{harness}/models"),
        capability: Capability::Teams,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"harness": "oh_my_pi"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(_: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        Ok(catalogue(input.harness))
    }
}
