//! What Gremlet can judge about a model and an effort before a run (AGT-6).
//!
//! A credential does not publish the models it can run: a subscription's plan changes without
//! the platform knowing, and every adapter hands the name it is given to its harness. So a name
//! is judged by the one fact it carries — the provider it belongs to — and a run whose harness
//! reports a model other than the team's is stopped instead of continuing on the harness's own
//! choice. The catalogue says which of those two the roster can promise, so an interface offers
//! what is checked and states plainly what it is not.

use gremlet_core::model::Harness;
use gremlet_core::{Error, Result};
use schemars::JsonSchema;
use serde::Serialize;

use crate::accounts::{model_provider, provider_name};

/// The provider `model` names for `harness`, after refusing a name the harness cannot take.
///
/// Claude Code and Codex CLI run only their own provider's models, so a name that carries
/// another provider is refused. An oh-my-pi model is written `provider/model`, and a name with
/// no provider, an empty model, or a provider that is not a provider's name is refused: without
/// it the platform cannot tell which credential the name is for.
pub fn judge(harness: Harness, model: &str) -> Result<String> {
    let Some(own) = harness.login_provider() else {
        let Some((provider, name)) = model.split_once('/') else {
            return Err(Error::invalid_input(format!(
                "{harness} takes a model written provider/model, such as \
                 openai-codex/gpt-6-luna; {model} names no provider"
            )));
        };
        if !provider_name(provider) {
            return Err(Error::invalid_input(format!(
                "{model}: {provider} is not a provider's name, which is lowercase letters, \
                 digits, and hyphens, starting with a letter"
            )));
        }
        if name.trim().is_empty() {
            return Err(Error::invalid_input(format!(
                "{model} names no model after its provider"
            )));
        }
        return Ok(provider.to_owned());
    };
    match model_provider(model) {
        Some(named) if named != own => Err(Error::invalid_input(format!(
            "{harness} runs only {own} models; {model} names {named}"
        ))),
        _ => Ok(own.to_owned()),
    }
}

/// What Gremlet judges of a model and an effort before a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Judges {
    /// The provider a name belongs to, which decides which credential can pay for the run.
    pub provider: bool,
    /// The model itself. Never: a credential does not list its models.
    pub model: bool,
    /// The effort. Never: it reaches the harness as given.
    pub effort: bool,
}

/// What a team's harness can be asked for, and what the roster can promise about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Catalogue {
    /// The harness.
    pub harness: Harness,
    /// How a model is written for it.
    pub shape: String,
    /// The one provider its login is for; absent for oh-my-pi, whose names carry it.
    pub provider: Option<String>,
    /// The providers the organization's key can serve for this harness. A provider no key
    /// serves, such as openai-codex, takes a worker's login.
    pub key_providers: Vec<String>,
    /// What is checked when a model is chosen.
    pub judges: Judges,
    /// What the roster can and cannot promise, for an interface to show as it is.
    pub note: String,
}

/// The catalogue of `harness`, which is the same for every team that runs on it.
pub fn catalogue(harness: Harness) -> Catalogue {
    let (shape, note) = match harness {
        Harness::ClaudeCode => (
            "an Anthropic model name or one of Claude Code's own, such as haiku",
            "Gremlet checks that a model is Anthropic's and cannot list the models a login \
             offers: one it accepts may still be refused by Claude Code. A run that reports \
             another model is stopped, so nothing falls back to one.",
        ),
        Harness::Codex => (
            "an OpenAI model name, such as gpt-6-luna",
            "Gremlet checks that a model is OpenAI's and cannot list the models a login offers: \
             one it accepts may still be refused by Codex CLI. A run that reports another model \
             is stopped, so nothing falls back to one.",
        ),
        Harness::OhMyPi => (
            "provider/model, such as openai-codex/gpt-6-luna",
            "Gremlet checks that a model names a provider and cannot list the models a \
             provider's login offers: one it accepts may still be refused by oh-my-pi. A run \
             that reports another model is stopped, so nothing falls back to one.",
        ),
    };
    Catalogue {
        harness,
        shape: shape.to_owned(),
        provider: harness.login_provider().map(str::to_owned),
        key_providers: harness
            .key_providers()
            .iter()
            .map(|provider| (*provider).to_owned())
            .collect(),
        judges: Judges {
            provider: true,
            model: false,
            effort: false,
        },
        note: note.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_oh_my_pi_model_must_name_its_provider() {
        assert_eq!(
            judge(Harness::OhMyPi, "openai-codex/gpt-6-luna").unwrap(),
            "openai-codex"
        );
        let error = judge(Harness::OhMyPi, "gpt-6-luna").unwrap_err();
        assert!(
            error.message.contains("provider/model"),
            "{}",
            error.message
        );
        let error = judge(Harness::OhMyPi, "OpenAI Codex/gpt-6-luna").unwrap_err();
        assert!(
            error.message.contains("not a provider's name"),
            "{}",
            error.message
        );
        let error = judge(Harness::OhMyPi, "anthropic/").unwrap_err();
        assert!(
            error.message.contains("names no model after its provider"),
            "{}",
            error.message
        );
    }

    #[test]
    fn a_harness_with_one_provider_refuses_another_provider_s_model() {
        assert_eq!(judge(Harness::ClaudeCode, "haiku").unwrap(), "anthropic");
        assert_eq!(judge(Harness::Codex, "gpt-6-luna").unwrap(), "openai");
        let error = judge(Harness::Codex, "anthropic/claude-sonnet-5-5").unwrap_err();
        assert!(
            error.message.contains("runs only openai"),
            "{}",
            error.message
        );
        let error = judge(Harness::ClaudeCode, "openai/gpt-6-luna").unwrap_err();
        assert!(
            error.message.contains("runs only anthropic"),
            "{}",
            error.message
        );
    }

    #[test]
    fn the_catalogue_promises_only_the_provider() {
        let oh_my_pi = catalogue(Harness::OhMyPi);
        assert_eq!(
            oh_my_pi.shape,
            "provider/model, such as openai-codex/gpt-6-luna"
        );
        assert_eq!(oh_my_pi.provider, None);
        assert_eq!(oh_my_pi.key_providers, ["anthropic", "google", "openai"]);
        assert!(oh_my_pi.judges.provider);
        assert!(!oh_my_pi.judges.model);
        assert!(!oh_my_pi.judges.effort);
        assert!(oh_my_pi.note.contains("cannot list the models"));

        let codex = catalogue(Harness::Codex);
        assert_eq!(codex.provider.as_deref(), Some("openai"));
        assert_eq!(codex.key_providers, ["openai"]);
    }
}
